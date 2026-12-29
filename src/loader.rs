//! Caricamento in background: prima il file aperto, poi i vicini, così il successivo è già pronto.
use crate::decode::{self, Max};
use crate::folder::Entry;
use crate::formats::Kind;
use crate::image_data::ImageData;
use crate::office::{self, DocPage};
use crate::text::{self, TextDoc};
use crate::util::{com_mta, wake};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex};
use std::time::SystemTime;

/// Un contenuto: file (con la sua data, così un file modificato si ricarica) e pagina.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Key {
    pub path: PathBuf,
    pub mtime: Option<SystemTime>,
    pub page: u32,
}

#[derive(Default)]
pub struct AudioInfo {
    pub cover: Option<ImageData>,
    pub title: String,
    pub artist: String,
    pub album: String,
}

pub enum Content {
    Image(ImageData),
    Doc(Vec<DocPage>),
    Text(TextDoc),
    Audio(AudioInfo),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Quality {
    /// Anteprima EXIF, provvisoria.
    Thumb,
    Screen,
    Full,
}

pub struct Loaded {
    pub key: Key,
    pub q: Quality,
    /// Dimensione richiesta (serve ai PDF, ridisegnati quando si ingrandisce).
    pub max: Max,
    pub res: Result<Content, String>,
}

#[derive(Clone)]
pub struct Job {
    pub key: Key,
    pub ext: String,
    pub kind: Kind,
    pub q: Quality,
    pub max: Max,
    /// Se è il file sullo schermo, manda subito la miniatura EXIF.
    pub urgent: bool,
}

struct Shared {
    queue: Mutex<(Vec<Job>, Vec<(Key, Quality)>)>,
    cv: Condvar,
}

pub struct Loader(Arc<Shared>);

impl Loader {
    pub fn new(tx: Sender<Loaded>) -> Loader {
        let s = Arc::new(Shared { queue: Mutex::default(), cv: Condvar::new() });
        let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 6);
        for i in 0..n {
            let (s, tx) = (s.clone(), tx.clone());
            std::thread::spawn(move || {
                com_mta();
                loop {
                    let job = {
                        let mut q = s.queue.lock().unwrap();
                        loop {
                            // Un thread resta sempre libero per il file sullo schermo.
                            let p = q.0.iter().position(|j| i > 0 || j.urgent);
                            if let Some(p) = p {
                                let j = q.0.remove(p);
                                q.1.push((j.key.clone(), j.q));
                                break j;
                            }
                            q = s.cv.wait(q).unwrap();
                        }
                    };
                    // Un decodificatore che va in errore non deve trascinare con sé il programma.
                    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&job, &tx)))
                        .unwrap_or_else(|_| Err("Questo file è danneggiato e non può essere mostrato.".into()));
                    s.queue.lock().unwrap().1.retain(|x| *x != (job.key.clone(), job.q));
                    if tx.send(Loaded { key: job.key, q: job.q, max: job.max, res }).is_err() {
                        return;
                    }
                    wake();
                }
            });
        }
        Loader(s)
    }

    /// Sostituisce la coda: ciò che non serve più non viene nemmeno iniziato.
    pub fn request(&self, jobs: Vec<Job>) {
        let mut q = self.0.queue.lock().unwrap();
        q.0 = jobs.into_iter().filter(|j| !q.1.iter().any(|r| r.0 == j.key && r.1 == j.q)).collect();
        drop(q);
        self.0.cv.notify_all();
    }
}

fn run(j: &Job, tx: &Sender<Loaded>) -> Result<Content, String> {
    let p = &j.key.path;
    match j.kind {
        Kind::Image => {
            if j.urgent && j.q == Quality::Screen && matches!(j.ext.as_str(), "jpg" | "jpeg" | "jpe" | "tif" | "tiff") {
                if let Some(t) = decode::thumbnail(p) {
                    let _ = tx.send(Loaded { key: j.key.clone(), q: Quality::Thumb, max: None, res: Ok(Content::Image(t)) });
                    wake();
                }
            }
            if j.key.page > 0 {
                return decode::from_file_page(p, j.key.page, j.max).map(Content::Image).map_err(|e| e.message());
            }
            decode::decode(p, &j.ext, j.max).map(Content::Image)
        }
        Kind::Video => {
            decode::shell_image(p, 1024, true).map(Content::Image).map_err(|e| e.message())
        }
        Kind::Audio => Ok(Content::Audio(audio(p))),
        Kind::Pdf => crate::pdf::page(p, j.key.page, j.max.unwrap_or((2560, 1440))).map(Content::Image),
        Kind::Text => text::load(p).map(Content::Text),
        Kind::Office => office::load(p, &j.ext).map(|l| match l {
            office::Loaded::Pages(v) | office::Loaded::TextOnly(v) => Content::Doc(v),
        }),
        Kind::Handler | Kind::Other => decode::shell_image(p, 256, false).map(Content::Image).map_err(|_| "Nessuna anteprima per questo tipo di file.".into()),
    }
}

fn audio(p: &Path) -> AudioInfo {
    use lofty::prelude::*;
    let mut a = AudioInfo::default();
    if let Ok(f) = lofty::read_from_path(p) {
        if let Some(t) = f.primary_tag().or(f.first_tag()) {
            a.title = t.title().unwrap_or_default().into();
            a.artist = t.artist().unwrap_or_default().into();
            a.album = t.album().unwrap_or_default().into();
            a.cover = t.pictures().first().and_then(|c| decode::from_memory(c.data(), Some((900, 900)), None).ok());
        }
    }
    a
}

impl Key {
    pub fn of(e: &Entry, page: u32) -> Key {
        Key { path: e.path.clone(), mtime: e.mtime, page }
    }
}
