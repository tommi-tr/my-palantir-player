//! Ospita i gestori di anteprima di Windows (quelli del riquadro di anteprima di Esplora file).
use crate::util::wide;
use std::path::Path;
use windows::core::{w, Interface, Result, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::PropertiesSystem::{IInitializeWithFile, IInitializeWithStream};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn clsid(ext: &str) -> Option<GUID> {
    let e = wide(&format!(".{ext}"));
    let mut b = [0u16; 64];
    let mut n = b.len() as u32;
    unsafe {
        AssocQueryStringW(
            ASSOCF_INIT_DEFAULTTOSTAR | ASSOCF_NOTRUNCATE,
            ASSOCSTR_SHELLEXTENSION,
            PCWSTR(e.as_ptr()),
            w!("{8895b1c6-b41f-4c1c-a562-0d564250836f}"),
            Some(PWSTR(b.as_mut_ptr())),
            &mut n,
        )
        .ok()
        .ok()?;
        CLSIDFromString(PCWSTR(b.as_ptr())).ok()
    }
}

pub struct Host {
    h: IPreviewHandler,
    wnd: HWND,
    last: std::cell::Cell<Option<(RECT, bool)>>,
}

impl Host {
    /// Va chiamato fuori da ogni prestito dello stato: COM può far girare altri messaggi.
    pub fn open(parent: HWND, path: &Path, id: &GUID, r: RECT) -> Result<Host> {
        unsafe {
            let h: IPreviewHandler = CoCreateInstance(id, None, CLSCTX_LOCAL_SERVER).or_else(|_| CoCreateInstance(id, None, CLSCTX_INPROC_SERVER))?;
            let p = wide(&path.to_string_lossy());
            let p = PCWSTR(p.as_ptr());
            if let Ok(i) = h.cast::<IInitializeWithStream>() {
                let s = SHCreateStreamOnFileEx(p, STGM_READ.0 | STGM_SHARE_DENY_NONE.0, 0, false, None)?;
                i.Initialize(&s, STGM_READ.0)?;
            } else if let Ok(i) = h.cast::<IInitializeWithItem>() {
                let s: IShellItem = SHCreateItemFromParsingName(p, None)?;
                i.Initialize(&s, STGM_READ.0)?;
            } else {
                h.cast::<IInitializeWithFile>()?.Initialize(p, STGM_READ.0)?;
            }
            let wnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                Some(parent),
                None,
                None,
                None,
            )?;
            let me = Host { h, wnd, last: Default::default() };
            let c = RECT { left: 0, top: 0, right: r.right - r.left, bottom: r.bottom - r.top };
            me.h.SetWindow(wnd, &c)?;
            me.h.DoPreview()?;
            let _ = me.h.SetRect(&c);
            Ok(me)
        }
    }

    /// Allinea posizione e visibilità, solo se sono cambiate.
    pub fn sync(&self, r: RECT, on: bool) {
        if self.last.replace(Some((r, on))) == Some((r, on)) {
            return;
        }
        unsafe {
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let _ = SetWindowPos(self.wnd, None, r.left, r.top, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            let _ = self.h.SetRect(&RECT { left: 0, top: 0, right: w, bottom: h });
            let _ = ShowWindow(self.wnd, if on { SW_SHOWNA } else { SW_HIDE });
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        unsafe {
            let _ = self.h.Unload();
            let _ = DestroyWindow(self.wnd);
        }
    }
}
