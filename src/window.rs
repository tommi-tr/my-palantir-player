//! Finestra di Windows: barra del titolo propria, tasti, mouse, schermo intero.
use crate::app::*;
use crate::gfx::*;
use crate::loader::Loader;
use crate::preview::Host;
use crate::settings::Settings;
use crate::util::*;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Instant;
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Controls::{EM_LIMITTEXT, EM_SCROLLCARET, EM_SETSEL, MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
    static EDIT: RefCell<Option<Field>> = const { RefCell::new(None) };
    static PLACEMENT: RefCell<Option<WINDOWPLACEMENT>> = const { RefCell::new(None) };
}

/// Dal campo del percorso alla finestra: 1 = Invio, 0 = annulla.
const WM_FIELD: u32 = WM_APP + 3;

/// Il campo in cui si riscrive il percorso: quello di Windows, con selezione, appunti e tastiere di ogni lingua.
struct Field {
    wnd: HWND,
    font: HFONT,
    back: HBRUSH,
    old: WNDPROC,
    last: std::cell::Cell<(i32, i32, i32, i32)>,
}

fn colorref(c: Color) -> COLORREF {
    let b = |v: f32| (v * 255.0).round() as u32;
    COLORREF(b(c.0) | b(c.1) << 8 | b(c.2) << 16)
}

/// Dove va il campo dentro la cornice disegnata, in pixel.
fn field_rect(a: &App) -> (i32, i32, i32, i32) {
    let (r, k) = (a.path_rect.inset(7.0, 0.0), a.g.scale);
    let h = (17.0 * k).round();
    ((r.x * k).round() as i32, (r.cy() * k - h / 2.0).round() as i32, (r.w * k) as i32, h as i32)
}

impl Field {
    unsafe fn open(parent: HWND, text: &str, at: (i32, i32, i32, i32), scale: f32) -> Result<Field> {
        let t = wide(text);
        let wnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            PCWSTR(t.as_ptr()),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            at.0,
            at.1,
            at.2,
            at.3,
            Some(parent),
            None,
            None,
            None,
        )?;
        let font = CreateFontW(
            -(12.0 * scale).round() as i32, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, w!("Segoe UI"),
        );
        SendMessageW(wnd, WM_SETFONT, Some(WPARAM(font.0 as usize)), Some(LPARAM(0)));
        SendMessageW(wnd, EM_LIMITTEXT, Some(WPARAM(32000)), None);
        // Pronto per rinominare: selezionato il nome, non la cartella né l'estensione.
        let n = |s: &str| s.encode_utf16().count();
        let from = text.rfind('\\').map_or(0, |i| i + 1);
        let to = text[from..].rfind('.').filter(|i| *i > 0).map_or(text.len(), |i| from + i);
        SendMessageW(wnd, EM_SETSEL, Some(WPARAM(n(&text[..from]))), Some(LPARAM(n(&text[..to]) as isize)));
        SendMessageW(wnd, EM_SCROLLCARET, None, None);
        // Da ultimo: finché il campo non è in EDIT, field_proc non saprebbe a chi passare i messaggi.
        let old = std::mem::transmute::<isize, WNDPROC>(SetWindowLongPtrW(wnd, GWLP_WNDPROC, field_proc as *const () as isize));
        Ok(Field { wnd, font, back: CreateSolidBrush(colorref(crate::theme::NIGHT)), old, last: std::cell::Cell::new(at) })
    }
}

impl Drop for Field {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.wnd);
            let _ = DeleteObject(self.font.into());
            let _ = DeleteObject(self.back.into());
        }
    }
}

unsafe extern "system" fn field_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let parent = GetParent(h).unwrap_or_default();
    let tell = |v: usize| {
        let _ = PostMessageW(Some(parent), WM_FIELD, WPARAM(v), LPARAM(0));
    };
    match m {
        WM_KEYDOWN if w.0 as u16 == VK_RETURN.0 => tell(1),
        WM_KEYDOWN if w.0 as u16 == VK_ESCAPE.0 => tell(0),
        WM_KEYDOWN if w.0 as u16 == b'A' as u16 && mods().0 => {
            SendMessageW(h, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
        // I caratteri di quei tasti farebbero solo un suono di errore.
        WM_CHAR if matches!(w.0, 1 | 13 | 27) => {}
        // La rotella cambierebbe file mentre si scrive.
        WM_MOUSEWHEEL => {}
        _ => {
            if m == WM_KILLFOCUS && w.0 as isize == parent.0 as isize {
                // Clic altrove nel programma. Passando a un'altra finestra invece il campo resta.
                tell(0);
            }
            let old = EDIT.with(|e| e.try_borrow().ok().and_then(|e| e.as_ref().map(|f| f.old))).flatten();
            return if old.is_some() { CallWindowProcW(old, h, m, w, l) } else { DefWindowProcW(h, m, w, l) };
        }
    }
    LRESULT(0)
}

/// Allinea il campo allo stato: lo chiude se non si sta più scrivendo, altrimenti lo tiene al suo posto.
fn sync_field(at: Option<(i32, i32, i32, i32)>) {
    let gone = EDIT.with(|e| {
        let mut e = e.borrow_mut();
        match (at, e.as_ref()) {
            (Some(r), Some(f)) => {
                if f.last.replace(r) != r {
                    unsafe {
                        let _ = SetWindowPos(f.wnd, None, r.0, r.1, r.2, r.3, SWP_NOZORDER | SWP_NOACTIVATE);
                    }
                }
                None
            }
            _ => e.take(),
        }
    });
    // Fuori dal prestito: distruggere una finestra manda altri messaggi.
    drop(gone);
}

fn focus_field() -> bool {
    let w = EDIT.with(|e| e.borrow().as_ref().map(|f| f.wnd));
    w.is_some_and(|w| unsafe { SetFocus(Some(w)) }.is_ok())
}

/// Esegue `f` sullo stato, se in quel momento non è già in uso (messaggi annidati).
fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

/// Colore principale scelto dall'utente in Windows, nella tinta per il tema scuro.
fn accent() -> Color {
    let mut b = [0u8; 32];
    let mut n = 32u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent"),
            w!("AccentPalette"),
            RRF_RT_REG_BINARY,
            None,
            Some(b.as_mut_ptr() as _),
            Some(&mut n),
        )
    };
    if r.is_ok() && n >= 8 {
        Color(b[4] as f32 / 255.0, b[5] as f32 / 255.0, b[6] as f32 / 255.0, 1.0)
    } else {
        rgb(0x60cdff)
    }
}

pub fn screen() -> (u32, u32) {
    // Lo schermo più grande fra quelli collegati.
    unsafe extern "system" fn each(_: HMONITOR, _: HDC, r: *mut RECT, p: LPARAM) -> windows::core::BOOL {
        let (m, r) = (&mut *(p.0 as *mut (u32, u32)), &*r);
        let (w, h) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
        if w * h > m.0 * m.1 {
            *m = (w, h);
        }
        true.into()
    }
    let mut m = (0u32, 0u32);
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut m as *mut _ as isize));
    }
    if m.0 == 0 { (1920, 1080) } else { m }
}

pub fn run(set: Settings, file: Option<PathBuf>, loader: Loader, loaded: std::sync::mpsc::Receiver<crate::loader::Loaded>, scr: (u32, u32)) -> Result<()> {
    unsafe {
        let inst: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = w!("PalantirWindow");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(proc),
            hInstance: inst,
            hIcon: LoadIconW(Some(inst), PCWSTR(1 as _)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: CreateSolidBrush(COLORREF(0x14100f)),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let k = GetDpiForSystem() as f32 / 96.0;
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let (dw, dh) = (((1280.0 * k) as i32).min(sw * 9 / 10), ((820.0 * k) as i32).min(sh * 9 / 10));
        let mut pos = ((sw - dw) / 2, (sh - dh) / 2, dw, dh);
        let mut maxed = false;
        if let Some((x, y, w, h, m)) = set.window {
            maxed = m;
            // Solo se quel punto esiste ancora: il monitor può essere stato scollegato.
            let r = RECT { left: x + 40, top: y + 5, right: x + w - 40, bottom: y + 40 };
            if w > 300 && h > 200 && !MonitorFromRect(&r, MONITOR_DEFAULTTONULL).is_invalid() {
                pos = (x, y, w, h);
            }
        }
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW | WS_EX_ACCEPTFILES,
            class,
            w!("Palantir"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            pos.0,
            pos.1,
            pos.2,
            pos.3,
            None,
            None,
            Some(inst),
            None,
        )?;
        let dark = 1i32;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
        let round = DWMWCP_ROUND.0;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as _, 4);
        let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 1, cyBottomHeight: 0 });
        // Ricalcola l'area utile senza la barra del titolo standard.
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        let g = Gfx::new(hwnd, GetDpiForWindow(hwnd) as f32 / 96.0, client(hwnd))?;
        set_main(hwnd);
        let updates = set.check_updates;
        let mut app = App::new(hwnd, g, set, accent(), loader, loaded, scr);
        if let Some(f) = &file {
            app.open(f);
            // Un attimo di pazienza: la finestra nasce già con l'immagine dentro.
            let t = Instant::now();
            while app.slot().is_none() && t.elapsed().as_millis() < 120 {
                std::thread::sleep(std::time::Duration::from_millis(2));
                app.pump();
            }
        }
        if updates && !cfg!(feature = "testkit") {
            app.check_updates(true);
        }
        APP.with(|a| *a.borrow_mut() = Some(app));
        redraw(hwnd);
        let _ = ShowWindow(hwnd, if maxed { SW_SHOWMAXIMIZED } else { SW_SHOW });
        let _ = SetForegroundWindow(hwnd);
        redraw(hwnd);
        #[cfg(feature = "testkit")]
        crate::testkit::start(hwnd);

        let mut msg = MSG::default();
        loop {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return Ok(());
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            #[cfg(feature = "testkit")]
            crate::testkit::tick(hwnd);
            let (dirty, wait) = with(|a| {
                let d = a.pump() | a.ui.animating | a.playing();
                (d, a.next_wake())
            })
            .unwrap_or((false, None));
            if dirty {
                // Present attende il monitor: il ritmo è quello giusto da sé.
                redraw(hwnd);
                if IsIconic(hwnd).as_bool() || with(|a| a.g.hidden.get()).unwrap_or(false) {
                    // Nessuno guarda: niente corse a vuoto.
                    MsgWaitForMultipleObjectsEx(None, 100, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                }
                continue;
            }
            let ms = wait.map(|d| d.as_millis() as u32 + 1).unwrap_or(u32::MAX);
            let ms = if cfg!(feature = "testkit") { ms.min(15) } else { ms };
            let r = MsgWaitForMultipleObjectsEx(None, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            if r == WAIT_TIMEOUT && wait.is_some() && ms > 20 {
                redraw(hwnd);
            }
        }
    }
}

fn client(h: HWND) -> (u32, u32) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(h, &mut r);
    }
    (r.right.max(0) as u32, r.bottom.max(0) as u32)
}

pub fn redraw(hwnd: HWND) {
    if unsafe { IsIconic(hwnd).as_bool() } {
        return;
    }
    let host = with(|a| {
        if a.frame().is_err() {
            let (s, z) = (a.g.scale, a.g.size);
            match Gfx::new(hwnd, s, z) {
                Ok(g) => {
                    a.rebuild(g);
                    let _ = a.frame();
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(200)),
            }
        }
        a.handler_on.then(|| (host_rect(a), a.menu.is_none() && a.modal == Modal::None))
    })
    .flatten();
    if let Some(at) = with(|a| a.editing.as_ref().map(|_| field_rect(a))) {
        if EDIT.with(|e| e.borrow().is_some()) {
            sync_field(at);
        }
    }
    if let Some((r, on)) = host {
        HOST.with(|h| {
            if let Ok(h) = h.try_borrow() {
                if let Some(h) = h.as_ref() {
                    h.sync(r, on);
                }
            }
        });
    }
}

fn host_rect(a: &App) -> RECT {
    let (r, k) = (a.area(), a.g.scale);
    // Ai lati resta spazio per i triangolini.
    let r = r.inset(64.0, 0.0);
    RECT { left: (r.x * k) as i32, top: (r.y * k) as i32, right: (r.r() * k) as i32, bottom: (r.b() * k) as i32 }
}

fn mods() -> (bool, bool) {
    unsafe { (GetKeyState(VK_CONTROL.0 as i32) < 0, GetKeyState(VK_SHIFT.0 as i32) < 0) }
}

fn lo(l: isize) -> i32 {
    l as u16 as i16 as i32
}
fn hi(l: isize) -> i32 {
    (l >> 16) as u16 as i16 as i32
}

fn mouse(hwnd: HWND, x: i32, y: i32, moved: bool) {
    with(|a| {
        let s = a.g.scale;
        let p = (x as f32 / s, y as f32 / s);
        if moved && (p.0, p.1) != (a.ui.mx, a.ui.my) {
            a.last_move = Instant::now();
        }
        (a.ui.mx, a.ui.my) = p;
    });
    redraw(hwnd);
}

fn button(hwnd: HWND, down: bool) {
    with(|a| {
        a.ui.down = down;
        if down { a.ui.pressed = true } else { a.ui.released = true }
        a.last_move = Instant::now();
    });
    redraw(hwnd);
}

fn screen_pt(hwnd: HWND, l: LPARAM) -> (i32, i32) {
    let mut p = POINT { x: lo(l.0), y: hi(l.0) };
    unsafe {
        let _ = ScreenToClient(hwnd, &mut p);
    }
    (p.x, p.y)
}

fn track(hwnd: HWND, nc: bool) {
    let mut t = TRACKMOUSEEVENT {
        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: if nc { TME_LEAVE | TME_NONCLIENT } else { TME_LEAVE },
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    unsafe {
        let _ = TrackMouseEvent(&mut t);
    }
}

unsafe extern "system" fn proc(hwnd: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let zero = LRESULT(0);
    match m {
        WM_NCCALCSIZE if w.0 != 0 => {
            if with(|a| a.full).unwrap_or(false) {
                return zero;
            }
            let p = &mut *(l.0 as *mut NCCALCSIZE_PARAMS);
            let top = p.rgrc[0].top;
            let r = DefWindowProcW(hwnd, m, w, l);
            p.rgrc[0].top = top;
            if IsZoomed(hwnd).as_bool() {
                let d = GetDpiForWindow(hwnd);
                p.rgrc[0].top += GetSystemMetricsForDpi(SM_CYSIZEFRAME, d) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, d);
            }
            return r;
        }
        WM_NCHITTEST => {
            let d = DefWindowProcW(hwnd, m, w, l);
            if d.0 != HTCLIENT as isize && d.0 != HTCAPTION as isize {
                return d;
            }
            let (x, y) = screen_pt(hwnd, l);
            return LRESULT(
                with(|a| {
                    if a.full {
                        return HTCLIENT;
                    }
                    let s = a.g.scale;
                    let (x, y) = (x as f32 / s, y as f32 / s);
                    if y < 0.0 || (y < 6.0 && !a.max) && x < a.min_buttons[0].x {
                        return HTTOP;
                    }
                    if y >= TOP {
                        return HTCLIENT;
                    }
                    // Con HTMAXBUTTON Windows 11 mostra i layout affiancati.
                    for (r, c) in a.min_buttons.iter().zip([HTMINBUTTON, HTMAXBUTTON, HTCLOSE]) {
                        if r.has(x, y) {
                            return c;
                        }
                    }
                    if a.caption_free.iter().any(|r| r.has(x, y)) { HTCLIENT } else { HTCAPTION }
                })
                .unwrap_or(HTCLIENT) as isize,
            );
        }
        WM_NCMOUSEMOVE => {
            let (x, y) = screen_pt(hwnd, l);
            track(hwnd, true);
            mouse(hwnd, x, y, true);
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if matches!(w.0 as u32, HTMINBUTTON | HTMAXBUTTON | HTCLOSE) => {
            button(hwnd, true);
            return zero;
        }
        WM_NCLBUTTONUP if matches!(w.0 as u32, HTMINBUTTON | HTMAXBUTTON | HTCLOSE) => {
            button(hwnd, false);
            return zero;
        }
        WM_NCMOUSELEAVE | WM_MOUSELEAVE => {
            // Uscire dalla barra può voler dire entrare nel contenuto: conta la posizione vera.
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            if m == WM_MOUSELEAVE || WindowFromPoint(p) != hwnd {
                with(|a| {
                    if !a.ui.down {
                        (a.ui.mx, a.ui.my) = (-1e4, -1e4);
                    }
                });
                redraw(hwnd);
            }
        }
        WM_MOUSEMOVE => {
            track(hwnd, false);
            mouse(hwnd, lo(l.0), hi(l.0), true);
            return zero;
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            SetCapture(hwnd);
            let _ = SetFocus(Some(hwnd));
            mouse(hwnd, lo(l.0), hi(l.0), false);
            if m == WM_LBUTTONDBLCLK {
                with(|a| a.double_click());
            }
            button(hwnd, true);
            return zero;
        }
        WM_LBUTTONUP => {
            mouse(hwnd, lo(l.0), hi(l.0), false);
            button(hwnd, false);
            let _ = ReleaseCapture();
            return zero;
        }
        WM_CAPTURECHANGED => {
            with(|a| {
                if a.ui.down {
                    a.ui.down = false;
                    a.ui.active = 0;
                }
            });
        }
        // Tasti laterali del mouse: indietro e avanti.
        WM_XBUTTONUP => {
            with(|a| a.step(if w.0 >> 16 & 1 != 0 { -1 } else { 1 }));
            redraw(hwnd);
            return LRESULT(1);
        }
        WM_MOUSEWHEEL => {
            let (x, y) = screen_pt(hwnd, l);
            let (c, s) = mods();
            let c = c || w.0 & 0x8 != 0;
            with(|a| {
                (a.ui.mx, a.ui.my) = (x as f32 / a.g.scale, y as f32 / a.g.scale);
                a.wheel(hi(w.0 as isize), c, s || w.0 & 0x4 != 0);
            });
            redraw(hwnd);
            return zero;
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            // Alt+Invio resta uno schermo intero; le altre combinazioni con Alt sono di Windows.
            let alt = m == WM_SYSKEYDOWN;
            if alt && w.0 as u16 != VK_RETURN.0 {
                return DefWindowProcW(hwnd, m, w, l);
            }
            let (c, s) = mods();
            let repeat = l.0 & 0x4000_0000 != 0;
            let k = if alt { VK_F11.0 } else { w.0 as u16 };
            // Tenere premuto ha senso per scorrere, non per gli interruttori.
            let ok = !repeat || matches!(k, 0x21..=0x28 | 0xbb | 0xbd | 0x6b | 0x6d);
            if ok && with(|a| a.key_down(k, c, s)).unwrap_or(false) {
                redraw(hwnd);
                return zero;
            }
        }
        WM_KEYUP if w.0 as u16 == VK_RETURN.0 => {
            with(|a| a.enter_up());
            return zero;
        }
        // Il rilascio andrà a un'altra finestra.
        WM_KILLFOCUS => {
            with(|a| a.enter = false);
        }
        WM_SYSCHAR if w.0 == 13 => return zero,
        WM_SETCURSOR if (l.0 & 0xffff) as u32 == HTCLIENT => {
            let hide = with(|a| a.full && a.last_move.elapsed().as_millis() > 2500 && a.modal == Modal::None).unwrap_or(false);
            if hide {
                SetCursor(None);
                return LRESULT(1);
            }
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            redraw(hwnd);
            let _ = ValidateRect(Some(hwnd), None);
            return zero;
        }
        WM_SIZE => {
            if w.0 as u32 != SIZE_MINIMIZED {
                let (sz, k) = (client(hwnd), GetDpiForWindow(hwnd) as f32 / 96.0);
                with(|a| {
                    a.max = w.0 as u32 == SIZE_MAXIMIZED;
                    let _ = a.g.resize(sz, k);
                });
                redraw(hwnd);
            } else {
                // Ridotto a icona: un video non deve continuare a consumare.
                with(|a| {
                    if a.playing() && a.entry().is_some_and(|e| e.kind == crate::formats::Kind::Video) {
                        a.toggle_play();
                    }
                });
            }
            return zero;
        }
        WM_DPICHANGED => {
            let r = &*(l.0 as *const RECT);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            let (sz, k) = (client(hwnd), GetDpiForWindow(hwnd) as f32 / 96.0);
            with(|a| {
                let _ = a.g.resize(sz, k);
            });
            redraw(hwnd);
            return zero;
        }
        WM_GETMINMAXINFO => {
            let p = &mut *(l.0 as *mut MINMAXINFO);
            let k = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
            p.ptMinTrackSize = POINT { x: (560.0 * k) as i32, y: (380.0 * k) as i32 };
            return zero;
        }
        WM_DROPFILES => {
            let d = HDROP(w.0 as _);
            let mut b = vec![0u16; 32768];
            let n = DragQueryFileW(d, 0, Some(&mut b)) as usize;
            DragFinish(d);
            let p = PathBuf::from(String::from_utf16_lossy(&b[..n]));
            with(|a| a.open(&p));
            let _ = SetForegroundWindow(hwnd);
            redraw(hwnd);
            return zero;
        }
        WM_WAKE => return zero,
        WM_FIELD => {
            if w.0 == 1 {
                let t = EDIT.with(|e| e.borrow().as_ref().map(|f| f.wnd)).map(|h| {
                    let mut b = vec![0u16; GetWindowTextLengthW(h).max(0) as usize + 1];
                    let n = GetWindowTextW(h, &mut b) as usize;
                    String::from_utf16_lossy(&b[..n])
                });
                if let Some(t) = t {
                    with(|a| a.confirm_edit(t));
                }
            } else {
                with(|a| a.close_edit());
            }
            if with(|a| a.editing.is_none()) == Some(true) {
                // Prima il fuoco alla finestra, poi via il campo.
                let _ = SetFocus(Some(hwnd));
            }
            redraw(hwnd);
            return zero;
        }
        // Tornando da un'altra finestra si riprende a scrivere.
        WM_SETFOCUS if with(|a| a.editing.is_some()) == Some(true) && focus_field() => return zero,
        WM_CTLCOLOREDIT => {
            let b = EDIT.with(|e| e.try_borrow().ok().and_then(|e| e.as_ref().map(|f| f.back)));
            if let Some(b) = b {
                let dc = HDC(w.0 as _);
                SetTextColor(dc, colorref(crate::theme::TEXT));
                SetBkColor(dc, colorref(crate::theme::NIGHT));
                return LRESULT(b.0 as isize);
            }
        }
        WM_ACTION => {
            for a in with(|a| std::mem::take(&mut a.acts)).unwrap_or_default() {
                perform(hwnd, a);
            }
            redraw(hwnd);
            return zero;
        }
        WM_CLOSE => {
            save_state(hwnd);
            HOST.with(|h| h.take());
            sync_field(None);
            // Prima si vede sparire la finestra, poi si smonta il resto.
            let _ = ShowWindow(hwnd, SW_HIDE);
            // Una foto appena ruotata si salva; uno spostamento in corso arriva in fondo.
            with(|a| {
                a.save_rotation();
                a.ops.finish();
            });
            let _ = DestroyWindow(hwnd);
            return zero;
        }
        WM_QUERYENDSESSION => save_state(hwnd),
        // Si spegne il computer: una rotazione in attesa non va persa.
        WM_ENDSESSION if w.0 != 0 => {
            with(|a| {
                a.save_rotation();
                a.ops.finish();
            });
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return zero;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, m, w, l)
}

fn save_state(hwnd: HWND) {
    let mut p = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    let old = PLACEMENT.with(|x| *x.borrow());
    let ok = old.is_some() || unsafe { GetWindowPlacement(hwnd, &mut p) }.is_ok();
    let p = old.unwrap_or(p);
    with(|a| {
        if ok {
            let r = p.rcNormalPosition;
            let max = p.showCmd == SW_SHOWMAXIMIZED.0 as u32 || (p.showCmd == SW_SHOWMINIMIZED.0 as u32 && p.flags.contains(WPF_RESTORETOMAXIMIZED));
            a.set.window = Some((r.left, r.top, r.right - r.left, r.bottom - r.top, max));
        }
        a.set.save();
    });
}

fn perform(hwnd: HWND, a: Act) {
    unsafe {
        match a {
            Act::Minimize => {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
            }
            Act::Maximize => {
                let _ = ShowWindow(hwnd, if IsZoomed(hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
            }
            Act::Close => {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            Act::Fullscreen => fullscreen(hwnd),
            Act::OpenDialog => {
                if let Some(p) = crate::openwith::pick_file(hwnd) {
                    with(|a| a.open(&p));
                }
            }
            Act::OpenWithDialog(p) => crate::openwith::dialog(hwnd, &p),
            Act::EditPath => {
                sync_field(None);
                // Un primo disegno, così la cornice ha la sua misura.
                redraw(hwnd);
                let Some(Some((t, at, k))) = with(|a| a.editing.as_ref().map(|e| (e.text.clone(), field_rect(a), a.g.scale))) else { return };
                if let Ok(f) = Field::open(hwnd, &t, at, k) {
                    EDIT.with(|e| *e.borrow_mut() = Some(f));
                    focus_field();
                } else {
                    with(|a| a.close_edit());
                }
            }
            Act::DropHandler => {
                HOST.with(|h| h.take());
            }
            Act::ShowHandler(p, ext) => {
                HOST.with(|h| h.take());
                let still = |a: &mut App| a.entry().is_some_and(|e| e.path == p);
                let Some(Some(r)) = with(|a| still(a).then(|| host_rect(a))) else { return };
                let host = crate::preview::clsid(&ext).and_then(|id| Host::open(hwnd, &p, &id, r).ok());
                // Mentre il gestore si avviava l'utente può essere andato oltre.
                if with(still) != Some(true) {
                    return;
                }
                let on = host.is_some();
                HOST.with(|h| *h.borrow_mut() = host);
                with(|a| a.handler_on = on);
                let _ = SetFocus(Some(hwnd));
            }
        }
    }
}

fn fullscreen(hwnd: HWND) {
    unsafe {
        let on = !with(|a| a.full).unwrap_or(false);
        if on {
            let mut p = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let _ = GetWindowPlacement(hwnd, &mut p);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
                return;
            }
            PLACEMENT.with(|x| *x.borrow_mut() = Some(p));
            with(|a| {
                a.full = true;
                a.menu = None;
                a.fit();
            });
            SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN).0 as isize);
            let r = mi.rcMonitor;
            let _ = SetWindowPos(hwnd, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
        } else {
            with(|a| {
                a.full = false;
                a.fit();
            });
            SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN).0 as isize);
            if let Some(p) = PLACEMENT.with(|x| x.borrow_mut().take()) {
                let _ = SetWindowPlacement(hwnd, &p);
            }
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER);
        }
        with(|a| a.last_move = Instant::now());
        // Un documento aperto col gestore di Windows va riposizionato da redraw().
        redraw(hwnd);
    }
}

/// Mette il file negli appunti, come "Copia" in Esplora file.
pub fn copy_file(hwnd: HWND, p: &Path) -> bool {
    unsafe {
        let mut names = wide(&p.to_string_lossy());
        names.push(0);
        let head = std::mem::size_of::<DROPFILES>();
        let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, head + names.len() * 2) else { return false };
        let m = GlobalLock(h) as *mut u8;
        if m.is_null() {
            return false;
        }
        (m as *mut DROPFILES).write_unaligned(DROPFILES { pFiles: head as u32, fWide: true.into(), ..Default::default() });
        std::ptr::copy_nonoverlapping(names.as_ptr() as *const u8, m.add(head), names.len() * 2);
        let _ = GlobalUnlock(h);
        if OpenClipboard(Some(hwnd)).is_err() {
            let _ = GlobalFree(Some(h));
            return false;
        }
        let _ = EmptyClipboard();
        let ok = SetClipboardData(15, Some(HANDLE(h.0))).is_ok();
        let _ = CloseClipboard();
        ok
    }
}

/// La parte selezionata nel campo del percorso.
#[cfg(feature = "testkit")]
pub fn selected() -> Option<String> {
    let h = EDIT.with(|e| e.borrow().as_ref().map(|f| f.wnd))?;
    let (mut a, mut b) = (0u32, 0u32);
    let mut t = [0u16; 1024];
    unsafe {
        SendMessageW(h, windows::Win32::UI::Controls::EM_GETSEL, Some(WPARAM(&mut a as *mut _ as usize)), Some(LPARAM(&mut b as *mut _ as isize)));
        let n = GetWindowTextW(h, &mut t);
        Some(String::from_utf16_lossy(&t[(a as usize).min(n as usize)..(b as usize).min(n as usize)]))
    }
}

/// Scrive nel campo del percorso e preme Invio, come farebbe l'utente.
#[cfg(feature = "testkit")]
pub fn type_path(text: &str) {
    if let Some(h) = EDIT.with(|e| e.borrow().as_ref().map(|f| f.wnd)) {
        let t = wide(text);
        unsafe {
            let _ = SetWindowTextW(h, PCWSTR(t.as_ptr()));
            let _ = PostMessageW(Some(h), WM_KEYDOWN, WPARAM(VK_RETURN.0 as usize), LPARAM(0));
        }
    }
}

/// Fotografa lo schermo vero: il campo del percorso non fa parte del disegno del programma.
#[cfg(feature = "testkit")]
pub fn grab(hwnd: HWND) -> Option<crate::image_data::ImageData> {
    unsafe {
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r).ok()?;
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let dc = GetDC(None);
        let mem = CreateCompatibleDC(Some(dc));
        let b = CreateCompatibleBitmap(dc, w, h);
        let old = SelectObject(mem, b.into());
        let ok = BitBlt(mem, 0, 0, w, h, Some(dc), r.left, r.top, SRCCOPY);
        SelectObject(mem, old);
        let i = ok.ok().and_then(|_| crate::decode::from_hbitmap(b).ok());
        let _ = DeleteObject(b.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, dc);
        i
    }
}

#[cfg(feature = "testkit")]
pub fn peek<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    with(f)
}
