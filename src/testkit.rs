//! Pilota automatico per le prove: legge i comandi dal file indicato in PALANTIR_SCRIPT.
use crate::window::peek;
use std::cell::RefCell;
use std::io::Write;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

struct Run {
    lines: Vec<String>,
    at: usize,
    until: Instant,
    deadline: Instant,
    t0: Instant,
    out: std::fs::File,
}

thread_local!(static RUN: RefCell<Option<Run>> = const { RefCell::new(None) });

pub fn start(_: HWND) {
    let Ok(p) = std::env::var("PALANTIR_SCRIPT") else { return };
    let lines = std::fs::read_to_string(&p).unwrap().lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    let now = Instant::now();
    let mut out = std::fs::File::create(format!("{p}.log")).unwrap();
    // Tempo dalla creazione del processo alla finestra pronta.
    let ms = unsafe {
        use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let mut f = [FILETIME::default(); 4];
        let [a, b, c, d] = &mut f;
        let _ = GetProcessTimes(GetCurrentProcess(), a, b, c, d);
        let n = GetSystemTimeAsFileTime();
        let v = |f: &FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
        (v(&n) - v(&f[0])) as f64 / 1e4
    };
    let _ = writeln!(out, "avvio -> finestra: {ms:.0} ms, {}", peek(|a| a.describe()).unwrap_or_default());
    RUN.with(|r| *r.borrow_mut() = Some(Run { lines, at: 0, until: now, deadline: now, t0: now, out }));
}

pub fn tick(hwnd: HWND) {
    let next = RUN.with(|r| {
        let mut r = r.borrow_mut();
        let r = r.as_mut()?;
        if Instant::now() < r.until {
            return None;
        }
        let l = r.lines.get(r.at)?.clone();
        r.at += 1;
        Some(l)
    });
    let Some(l) = next else { return };
    let log = |s: String| RUN.with(|r| { let mut r = r.borrow_mut(); let r = r.as_mut().unwrap(); let t = r.t0.elapsed().as_millis(); let _ = writeln!(r.out, "[{t}] {s}"); });
    let mut w = l.splitn(2, ' ');
    let (cmd, arg) = (w.next().unwrap(), w.next().unwrap_or("").to_string());
    let nums: Vec<f32> = arg.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    let post = |m, wp: usize, lp: isize| unsafe {
        let _ = PostMessageW(Some(hwnd), m, WPARAM(wp), LPARAM(lp));
    };
    let scale = peek(|a| a.g.scale).unwrap_or(1.0);
    let lp = |x: f32, y: f32| ((x * scale) as isize & 0xffff) | (((y * scale) as isize & 0xffff) << 16);
    match cmd {
        "open" => { peek(|a| a.open(arg.as_ref())); }
        "wait" => RUN.with(|r| r.borrow_mut().as_mut().unwrap().until = Instant::now() + Duration::from_millis(nums[0] as u64)),
        // Attende che il contenuto sia arrivato, al massimo 20 secondi.
        "ready" => {
            let ok = peek(|a| {
                let media = a.entry().is_some_and(|e| matches!(e.kind, crate::formats::Kind::Video | crate::formats::Kind::Audio));
                !a.scanning && (a.handler_on || a.entry().is_none() || (a.slot().is_some_and(|s| s.q != crate::loader::Quality::Thumb) && (!media || a.media_seen || a.media_err.is_some())))
            }).unwrap_or(false);
            RUN.with(|r| {
                let mut r = r.borrow_mut();
                let r = r.as_mut().unwrap();
                if arg.is_empty() {
                    r.lines[r.at - 1] = "ready .".into();
                    r.deadline = Instant::now() + Duration::from_secs(20);
                }
                if !ok && Instant::now() < r.deadline {
                    r.at -= 1;
                    r.until = Instant::now() + Duration::from_millis(3);
                }
            });
        }
        "key" => {
            let (c, s) = (arg.contains("ctrl"), arg.contains("shift"));
            peek(|a| a.key_down(u16::from_str_radix(arg.split(' ').next().unwrap(), 16).unwrap(), c, s));
            crate::window::redraw(hwnd);
        }
        "wheel" => { peek(|a| a.wheel((nums[0] * 120.0) as i32, arg.contains("ctrl"), arg.contains("shift"))); crate::window::redraw(hwnd); }
        "move" => post(WM_MOUSEMOVE, 0, lp(nums[0], nums[1])),
        "click" => { post(WM_MOUSEMOVE, 0, lp(nums[0], nums[1])); post(WM_LBUTTONDOWN, 1, lp(nums[0], nums[1])); post(WM_LBUTTONUP, 0, lp(nums[0], nums[1])); }
        "down" => post(WM_LBUTTONDOWN, 1, lp(nums[0], nums[1])),
        "up" => post(WM_LBUTTONUP, 0, lp(nums[0], nums[1])),
        "size" => unsafe { let _ = SetWindowPos(hwnd, None, 0, 0, nums[0] as i32, nums[1] as i32, SWP_NOZORDER | SWP_NOMOVE); },
        "shot" => {
            // A stato libero, come farebbe Windows: due giri perché le animazioni si assestino.
            crate::window::redraw(hwnd);
            if let Some(Ok(i)) = peek(|a| { let _ = a.frame(); a.g.capture() }) {
                let mut px = i.px;
                px.chunks_exact_mut(4).for_each(|p| { p.swap(0, 2); p[3] = 255 });
                let _ = image::save_buffer(&arg, &px, i.w, i.h, image::ColorType::Rgba8);
            }
        }
        "lingua" => { peek(|a| { a.set.lang = if arg == "it" { crate::lang::Lang::It } else { crate::lang::Lang::En }; a.relang() }); crate::window::redraw(hwnd); }
        "scrivi" => crate::window::type_path(&arg),
        // Il tasto Invio vero, premuto e rilasciato; "rilascia" è il solo rilascio.
        "invio" => { post(WM_KEYDOWN, 0x0d, 0); post(WM_KEYUP, 0x0d, 0); }
        "rilascia" => post(WM_KEYUP, 0x0d, 0),
        // Invio tenuto premuto quando la finestra si apre: arrivano solo le ripetizioni e il rilascio.
        "ripetuto" => { post(WM_KEYDOWN, 0x0d, 0x4000_0000); post(WM_KEYUP, 0x0d, 0); }
        "selezione" => {
            let v = crate::window::selected();
            log(format!("{} selezione {arg:?}: {v:?}", if v.as_deref() == Some(&arg) { "ok" } else { "ERRORE" }));
        }
        // Attende che cestino, spostamenti e rotazioni siano finiti, e la cartella riletta.
        "fatto" => if peek(|a| a.working()).unwrap_or(true) {
            RUN.with(|r| { let mut r = r.borrow_mut(); let r = r.as_mut().unwrap(); r.at -= 1; r.until = Instant::now() + Duration::from_millis(20); });
        },
        // Controlla lo stato: la riga di stato deve contenere (o, con "non", non contenere) il testo.
        "atteso" | "non" => {
            let d = peek(|a| a.describe()).unwrap_or_default();
            log(format!("{} {cmd} {arg:?}: {d}", if d.contains(&arg) == (cmd == "atteso") { "ok" } else { "ERRORE" }));
        }
        "apricon" => {
            let r = peek(|a| {
                let l = a.entry().and_then(|e| a.apps.get(&e.ext)).and_then(|x| x.as_ref()).and_then(|x| x.view.iter().chain(&x.edit).find(|i| i.name.to_lowercase().contains(&arg.to_lowercase())).cloned());
                let ext = a.entry().map(|e| e.ext.clone()).unwrap_or_default();
                l.map(|l| {
                    let mut s = format!("{:?}", l.launch);
                    if let crate::openwith::Launch::Package(id) = &l.launch {
                        s += &format!(" classe {:?}", crate::openwith::store_class(&ext, id));
                    }
                    a.launch(l.launch, l.name);
                    s
                })
            });
            log(format!("apro con {arg}: {:?}", r.flatten()));
        }
        "schermo" => {
            crate::window::redraw(hwnd);
            std::thread::sleep(Duration::from_millis(250));
            if let Some(i) = crate::window::grab(hwnd) {
                let mut px = i.px;
                px.chunks_exact_mut(4).for_each(|p| { p.swap(0, 2); p[3] = 255 });
                let _ = image::save_buffer(&arg, &px, i.w, i.h, image::ColorType::Rgba8);
            }
        }
        // Le scritte che non stavano nel loro spazio, dall'ultima volta.
        "tagli" => {
            let v = peek(|a| std::mem::take(&mut a.g.cut)).unwrap_or_default();
            for s in v { log(format!("TAGLIATA {arg}: {s}")); }
        }
        "log" => log(format!("{arg} {}", peek(|a| a.describe()).unwrap_or("stato occupato".into()))),
        "mark" => RUN.with(|r| r.borrow_mut().as_mut().unwrap().t0 = Instant::now()),
        // Cerca, scarica e installa l'ultima versione pubblicata, come farebbe il pulsante "Aggiorna".
        "aggiorna" => {
            use crate::app::Upd;
            let again = peek(|a| match a.upd.clone() {
                Upd::Idle => { a.check_updates(false); true }
                Upd::Available(r) => { a.install_update(r); true }
                Upd::Failed(e) => { a.upd = Upd::Failed(e); false }
                Upd::Latest => false,
                _ => true,
            }).unwrap_or(true);
            if again {
                RUN.with(|r| { let mut r = r.borrow_mut(); let r = r.as_mut().unwrap(); r.at -= 1; r.until = Instant::now() + Duration::from_millis(100); });
            } else {
                log(format!("{:?}", peek(|a| a.upd.clone())));
            }
        }
        "quit" => unsafe { let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)); },
        _ => log(format!("comando sconosciuto: {l}")),
    }
}
