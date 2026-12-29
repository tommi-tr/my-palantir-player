// Senza finestra nera della console.
#![windows_subsystem = "windows"]

mod app;
mod decode;
mod draw;
mod folder;
mod formats;
mod gfx;
mod image_data;
mod info;
mod loader;
mod media;
mod office;
mod openwith;
mod pdf;
mod preview;
mod settings;
#[cfg(feature = "testkit")]
mod testkit;
mod text;
mod theme;
mod ui;
mod update;
mod util;
mod window;

use folder::Entry;
use formats::Kind;
use loader::{Job, Key, Loader, Quality};
use std::path::PathBuf;

fn main() {
    let file = std::env::args_os().nth(1).map(PathBuf::from).map(|p| std::path::absolute(&p).unwrap_or(p));
    let screen = window::screen();
    let (tx, rx) = std::sync::mpsc::channel();
    let loader = Loader::new(tx);
    // La decodifica parte prima ancora che esista la finestra.
    if let Some(e) = file.as_deref().and_then(Entry::from_path) {
        if !matches!(e.kind, Kind::Other | Kind::Handler) {
            loader.request(vec![Job { key: Key::of(&e, 0), ext: e.ext, kind: e.kind, q: Quality::Screen, max: Some(screen), urgent: true }]);
        }
    }
    util::com_sta();
    if let Err(e) = window::run(settings::Settings::load(), file, loader, rx, screen) {
        use windows::core::{w, PCWSTR};
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
        let t = util::wide(&format!("Palantir non riesce ad avviarsi.\n\n{e}"));
        unsafe { MessageBoxW(None, PCWSTR(t.as_ptr()), w!("Palantir"), MB_ICONERROR) };
    }
    // Uscita immediata: niente attese per thread che stanno ancora decodificando.
    // `exit` passerebbe comunque dalle DLL caricate (codec, estensioni di Esplora file), e qualcuna si blocca.
    use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
}
