// Senza finestra nera della console.
#![windows_subsystem = "windows"]

mod app;
mod decode;
mod draw;
mod extra;
mod fileops;
mod folder;
mod formats;
mod gfx;
mod image_data;
mod info;
mod lang;
mod loader;
mod media;
mod office;
mod openwith;
mod pdf;
mod preview;
mod rotate;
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
    let set = settings::Settings::load();
    lang::set(set.lang);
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
    if window::run(set, file, loader, rx, screen).is_err() {
        use windows::core::{w, PCWSTR};
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
        let t = util::wide(&lang::E_START);
        unsafe { MessageBoxW(None, PCWSTR(t.as_ptr()), w!("Palantir"), MB_ICONERROR) };
    }
    // Uscita immediata: niente attese per thread che stanno ancora decodificando.
    // `exit` passerebbe comunque dalle DLL caricate (codec, estensioni di Esplora file), e qualcuna si blocca.
    use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
}
