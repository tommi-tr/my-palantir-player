//! Elenco dei file di una cartella e sorveglianza dei cambiamenti.
use crate::formats::{classify, ext_of, label, Kind};
use crate::settings::{Settings, Sort};
use crate::util::wide;
use std::cmp::Ordering;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as AO};
use std::sync::Arc;
use std::time::SystemTime;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::UI::Shell::StrCmpLogicalW;

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub ext: String,
    pub kind: Kind,
    pub label: String,
    pub size: u64,
    pub mtime: Option<SystemTime>,
}

impl Entry {
    pub fn from_path(path: &Path) -> Option<Entry> {
        let md = std::fs::metadata(path).ok()?;
        md.is_file().then(|| Self::build(path.to_path_buf(), &md))
    }

    fn build(path: PathBuf, md: &std::fs::Metadata) -> Entry {
        let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let ext = ext_of(&name);
        Entry { kind: classify(&ext).0, label: label(&ext), size: md.len(), mtime: md.modified().ok(), path, name, ext }
    }
}

const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;

/// Legge la cartella. `keep` è il file aperto dall'utente: resta in elenco anche se nascosto.
pub fn scan(dir: &Path, keep: Option<&Path>, s: &Settings) -> Vec<Entry> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut v: Vec<(Vec<u16>, Entry)> = rd
        .flatten()
        .filter_map(|e| {
            // Su Windows questi metadati arrivano già con l'elenco: nessun accesso in più al disco.
            let mut md = e.metadata().ok()?;
            let path = e.path();
            if md.file_type().is_symlink() {
                md = std::fs::metadata(&path).ok()?;
            }
            if !md.is_file() {
                return None;
            }
            let kept = keep == Some(path.as_path());
            if !kept && !s.show_hidden && md.file_attributes() & HIDDEN_OR_SYSTEM != 0 {
                return None;
            }
            let en = Entry::build(path, &md);
            if !kept && !s.show_other && en.kind == Kind::Other {
                return None;
            }
            Some((wide(&en.name), en))
        })
        .collect();
    let by_name = |a: &(Vec<u16>, Entry), b: &(Vec<u16>, Entry)| -> Ordering {
        // Stesso ordine di Esplora file: "foto2" prima di "foto10".
        unsafe { StrCmpLogicalW(PCWSTR(a.0.as_ptr()), PCWSTR(b.0.as_ptr())) }.cmp(&0).then_with(|| a.0.cmp(&b.0))
    };
    v.sort_by(|a, b| {
        let o = match s.sort {
            Sort::Name => Ordering::Equal,
            Sort::Date => a.1.mtime.cmp(&b.1.mtime),
            Sort::Size => a.1.size.cmp(&b.1.size),
            Sort::Type => a.1.label.cmp(&b.1.label),
        }
        .then_with(|| by_name(a, b));
        if s.descending {
            o.reverse()
        } else {
            o
        }
    });
    v.into_iter().map(|x| x.1).collect()
}

/// Avvisa quando qualcosa cambia nella cartella. Si ferma quando viene distrutto.
pub struct Watcher(Arc<AtomicBool>);

impl Watcher {
    pub fn new(dir: &Path, notify: impl Fn() + Send + 'static) -> Watcher {
        let stop = Arc::new(AtomicBool::new(false));
        let (s2, w) = (stop.clone(), wide(&dir.to_string_lossy()));
        std::thread::spawn(move || unsafe {
            let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE;
            let Ok(h) = FindFirstChangeNotificationW(PCWSTR(w.as_ptr()), false, what) else { return };
            while !s2.load(AO::Relaxed) {
                match WaitForSingleObject(h, 500) {
                    WAIT_OBJECT_0 => {
                        // Raggruppa le raffiche (copie di molti file).
                        std::thread::sleep(std::time::Duration::from_millis(300));
                        if s2.load(AO::Relaxed) || FindNextChangeNotification(h).is_err() {
                            break;
                        }
                        notify();
                    }
                    WAIT_TIMEOUT => {}
                    _ => break,
                }
            }
            let _ = FindCloseChangeNotification(h);
        });
        Watcher(stop)
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.0.store(true, AO::Relaxed);
    }
}
