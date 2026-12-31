//! Stato del programma e tutto ciò che accade in risposta a tasti, mouse e caricamenti.
use crate::decode::{self, Frame};
use crate::fileops::{Done, Op, Ops};
use crate::folder::{self, Entry, Watcher};
use crate::formats::Kind;
use crate::gfx::*;
use crate::info::{self, Rows};
use crate::lang::{self as tx, Text};
use crate::loader::*;
use crate::media::{self, Player, Status};
use crate::office::DocPage;
use crate::openwith::{self, Apps, Launch};
use crate::settings::{Settings, Tint};
use crate::text::TextDoc;
use crate::ui::{Scroll, Ui, EMBER};
use crate::update::{self, Release};
use crate::util::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;

pub const TOP: f32 = 44.0;
pub const BOTTOM: f32 = 34.0;
const CACHE_BYTES: usize = 700 << 20;
pub const RATES: [f64; 8] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];

/// Per quanto la barra in basso conserva i dati del file precedente, in attesa dei nuovi.
pub const HOLD: Duration = Duration::from_millis(400);

/// Quanto resta acceso il conteggio a inizio e fine elenco.
pub const EDGE: f32 = 1.3;

/// Attesa prima di salvare una rotazione: più pressioni di fila sono un salvataggio solo.
const SAVE_ROTATION: Duration = Duration::from_millis(700);

/// Operazioni che fanno girare altri messaggi di Windows: si eseguono a stato libero.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Minimize,
    Maximize,
    Close,
    Fullscreen,
    OpenDialog,
    OpenWithDialog(PathBuf),
    ShowHandler(PathBuf, String),
    DropHandler,
    /// Apre il campo del percorso, o lo riallinea allo stato.
    EditPath,
}

pub enum Msg {
    Folder { gen: u64, entries: Vec<Entry> },
    Changed(PathBuf),
    Apps { ext: String, apps: Apps },
    Info { key: Key, rows: Rows },
    Update(Upd),
    Toast(String),
    Done(Done),
}

/// Il percorso in basso mentre lo si riscrive.
pub struct Editing {
    pub path: PathBuf,
    pub text: String,
    pub err: Option<Text>,
}

/// Ciò che Ctrl+Z può annullare.
enum Undo {
    /// Dov'è nel cestino, dov'era prima.
    Trash(PathBuf, PathBuf),
    /// Dov'è adesso, dov'era prima.
    Move(PathBuf, PathBuf),
    Rotate(PathBuf, String, u8),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Upd {
    Idle,
    Checking,
    Latest,
    Available(Release),
    Downloading(f32),
    Failed(Text),
    Installing,
}

pub enum Item {
    Img { bmp: ID2D1Bitmap1, w: u32, h: u32, fw: u32, fh: u32, pages: u32 },
    Doc { pages: Vec<DocPage>, imgs: RefCell<HashMap<usize, Option<ID2D1Bitmap1>>> },
    Text(TextDoc),
    Audio { cover: Option<(ID2D1Bitmap1, u32, u32)>, title: String, artist: String, album: String },
    Fail(String),
}

pub struct Slot {
    pub item: Rc<Item>,
    pub q: Quality,
    max: decode::Max,
    bytes: usize,
    used: u64,
}

pub struct Label {
    pub name: String,
    pub count: usize,
    /// Foto o video.
    pub media: bool,
}

#[derive(Clone, Copy)]
pub struct View {
    pub zoom: f32,
    pub x: f32,
    pub y: f32,
    pub rot: u8,
}

impl Default for View {
    fn default() -> Self {
        View { zoom: 1.0, x: 0.0, y: 0.0, rot: 0 }
    }
}

pub struct Anim {
    rx: Receiver<Frame>,
    pub bmp: Option<ID2D1Bitmap1>,
    pub paused: bool,
    next: Instant,
}

#[derive(PartialEq, Clone, Copy, Debug)]
pub enum Modal {
    None,
    Settings,
    Keys,
}

pub struct App {
    pub hwnd: HWND,
    pub g: Gfx,
    pub ui: Ui,
    pub set: Settings,
    pub all: Vec<Entry>,
    pub vis: Vec<usize>,
    pub cur: Option<usize>,
    pub off: HashSet<String>,
    pub labels: Vec<Label>,
    pub chip_scroll: f32,
    pub chip_click: Option<(String, Instant)>,
    pub chips: Rect,
    pub view: View,
    pub page: u32,
    pub text_pos: (usize, f32),
    pub anim: Option<Anim>,
    pub media: Option<Box<dyn Player>>,
    pub media_err: Option<Text>,
    pub media_dims: std::cell::Cell<Status>,
    pub media_seen: bool,
    pub rate: f64,
    pub started: bool,
    pub apps: HashMap<String, Option<Apps>>,
    pub app_icons: HashMap<(String, String), Option<ID2D1Bitmap1>>,
    pub menu: Option<Instant>,
    pub menu_scroll: Scroll,
    pub rate_menu: bool,
    pub modal: Modal,
    pub set_scroll: Scroll,
    pub keys_scroll: Scroll,
    pub infos: HashMap<Key, Rows>,
    /// Righe del pannello informazioni così come si vedono: cambiano tutte insieme, a dati pronti.
    pub panel: Option<(Key, Rows)>,
    pub info_at: Instant,
    pub info_scroll: Scroll,
    info_gen: Arc<AtomicU64>,
    /// Ultimi dati mostrati nella barra in basso, per non lasciarla vuota durante il cambio di file.
    pub held: HashMap<&'static str, (Kind, String)>,
    /// Si è tentato di andare oltre il primo o l'ultimo file.
    pub edge: Option<Instant>,
    /// Dove la rotella cambia velocità e volume.
    pub rate_zone: Rect,
    pub volume_zone: Rect,
    /// Per il video corrente si vuole la risoluzione piena, qualunque sia l'impostazione.
    pub full_video: bool,
    win_accent: Color,
    pub upd: Upd,
    pub toast: Option<(String, Instant)>,
    pub max: bool,
    pub full: bool,
    /// Invio premuto qui e non ancora rilasciato: al rilascio si chiude.
    pub enter: bool,
    pub handler_on: bool,
    pub last_move: Instant,
    pub acts: Vec<Act>,
    pub cache: HashMap<Key, Slot>,
    /// Ultimo contenuto disegnato: resta visibile un attimo mentre arriva il successivo.
    pub stale: Option<(Rc<Item>, View, Instant)>,
    pub press: Option<(f32, f32, View)>,
    pub dragged: bool,
    pub icon: Option<ID2D1Bitmap1>,
    pub dir: Option<PathBuf>,
    pub scanning: bool,
    pub nav_at: Instant,
    pub min_buttons: [Rect; 3],
    pub caption_free: Vec<Rect>,
    screen: (u32, u32),
    loader: Loader,
    loaded: Receiver<Loaded>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    watcher: Option<Watcher>,
    gen: u64,
    tick: u64,
    going: i32,
    settle: Option<Instant>,
    wheel: i32,
    refresh_at: Option<Instant>,
    pub ops: Ops,
    undo: Vec<Undo>,
    /// Ctrl+Z premuto mentre l'operazione da annullare è ancora in corso.
    undo_later: bool,
    /// File in viaggio verso il cestino: non devono riapparire se nel frattempo si rilegge la cartella.
    gone: HashSet<PathBuf>,
    /// Il file su cui portarsi appena compare nell'elenco.
    want: Option<PathBuf>,
    /// Rotazione vista ma non ancora salvata: file, tipo, quarti di giro, da quando.
    turning: Option<(PathBuf, String, i32, Instant)>,
    /// Durante il cambio fra la foto ruotata a schermo e quella appena salvata, niente miniature provvisorie.
    no_thumb: Option<Key>,
    pub editing: Option<Editing>,
    pub path_rect: Rect,
    /// Punto a cui riprendere un video chiuso un attimo per rinominarlo.
    resume: Option<f64>,
    /// Programma da avviare appena la rotazione è nel file: deve trovarlo già girato.
    launching: Option<(Launch, String, PathBuf)>,
}

/// Un avviso lungo resta il tempo di leggerlo.
pub fn toast_ms(s: &str) -> f32 {
    1300.0 + s.chars().count().saturating_sub(18) as f32 * 45.0
}

impl App {
    pub fn new(hwnd: HWND, g: Gfx, set: Settings, win_accent: Color, loader: Loader, loaded: Receiver<Loaded>, screen: (u32, u32)) -> App {
        let (tx, rx) = channel();
        let t = tx.clone();
        let ops = Ops::new(move |d| {
            let _ = t.send(Msg::Done(d));
        });
        let icon = decode::from_memory(include_bytes!("../assets/palantir.png"), None, Some(1)).ok().and_then(|i| g.upload(&i).ok());
        let now = Instant::now();
        App {
            hwnd,
            g,
            ui: Ui::new(if set.tint == Tint::Fire { EMBER } else { win_accent }),
            set,
            all: vec![],
            vis: vec![],
            cur: None,
            off: HashSet::new(),
            labels: vec![],
            chip_scroll: 0.0,
            chip_click: None,
            chips: Rect::default(),
            view: View::default(),
            page: 0,
            text_pos: (0, 0.0),
            anim: None,
            media: None,
            media_err: None,
            media_dims: std::cell::Cell::new(Status::Loading),
            media_seen: false,
            rate: 1.0,
            started: false,
            apps: HashMap::new(),
            app_icons: HashMap::new(),
            menu: None,
            menu_scroll: Scroll::default(),
            rate_menu: false,
            modal: Modal::None,
            set_scroll: Scroll::default(),
            keys_scroll: Scroll::default(),
            infos: HashMap::new(),
            panel: None,
            info_at: now,
            info_scroll: Scroll::default(),
            info_gen: Default::default(),
            held: HashMap::new(),
            edge: None,
            rate_zone: Rect::default(),
            volume_zone: Rect::default(),
            full_video: false,
            win_accent,
            upd: Upd::Idle,
            toast: None,
            max: false,
            full: false,
            enter: false,
            handler_on: false,
            last_move: now,
            acts: vec![],
            cache: HashMap::new(),
            stale: None,
            press: None,
            dragged: false,
            icon,
            dir: None,
            scanning: false,
            nav_at: now - Duration::from_secs(5),
            min_buttons: Default::default(),
            caption_free: vec![],
            screen,
            loader,
            loaded,
            tx,
            rx,
            watcher: None,
            gen: 0,
            tick: 0,
            going: 1,
            settle: None,
            wheel: 0,
            refresh_at: None,
            ops,
            undo: vec![],
            undo_later: false,
            gone: HashSet::new(),
            want: None,
            turning: None,
            no_thumb: None,
            editing: None,
            path_rect: Rect::default(),
            resume: None,
            launching: None,
        }
    }

    pub fn retint(&mut self) {
        self.ui.accent = if self.set.tint == Tint::Fire { EMBER } else { self.win_accent };
    }

    pub fn entry(&self) -> Option<&Entry> {
        self.cur.and_then(|i| self.all.get(i))
    }

    pub fn key(&self) -> Option<Key> {
        self.entry().map(|e| Key::of(e, if matches!(e.kind, Kind::Pdf | Kind::Image) { self.page } else { 0 }))
    }

    pub fn slot(&self) -> Option<&Slot> {
        self.key().and_then(|k| self.cache.get(&k))
    }

    pub fn say(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), Instant::now()));
    }

    // ------------------------------------------------------------ apertura e cartella

    pub fn open(&mut self, path: &Path) {
        self.want = None;
        let path = std::path::absolute(path).unwrap_or(path.to_path_buf());
        self.off.clear();
        if path.is_dir() {
            self.stop();
            self.all.clear();
            self.cur = None;
            self.relist();
            self.enter_dir(path, None);
            return;
        }
        let Some(e) = Entry::from_path(&path) else {
            self.say(tx::NOT_FOUND);
            return;
        };
        self.stop();
        // Il file si mostra subito; il resto della cartella arriva un istante dopo.
        self.all = vec![e];
        self.cur = Some(0);
        self.relist();
        self.arrive();
        if let Some(d) = path.parent() {
            self.enter_dir(d.to_path_buf(), Some(path.clone()));
        }
    }

    fn enter_dir(&mut self, d: PathBuf, keep: Option<PathBuf>) {
        if self.dir.as_ref() != Some(&d) {
            let (tx, d2) = (self.tx.clone(), d.clone());
            self.watcher = Some(Watcher::new(&d, move || {
                let _ = tx.send(Msg::Changed(d2.clone()));
                wake();
            }));
            self.dir = Some(d);
        }
        self.scan(keep);
    }

    pub fn scan(&mut self, keep: Option<PathBuf>) {
        let Some(d) = self.dir.clone() else { return };
        self.gen += 1;
        self.scanning = true;
        let (gen, tx, s) = (self.gen, self.tx.clone(), self.set.clone());
        std::thread::spawn(move || {
            let entries = folder::scan(&d, keep.as_deref(), &s);
            let _ = tx.send(Msg::Folder { gen, entries });
            wake();
        });
    }

    pub fn rescan(&mut self) {
        self.scan(self.entry().map(|e| e.path.clone()));
    }

    fn set_entries(&mut self, mut v: Vec<Entry>) {
        v.retain(|e| !self.gone.contains(&e.path));
        let old = self.entry().map(|e| (e.path.clone(), e.mtime));
        let was = self.cur.unwrap_or(0);
        self.all = v;
        self.cur = match &old {
            Some((p, _)) => self.all.iter().position(|e| e.path == *p),
            None => None,
        };
        // Un file appena ripristinato o spostato qui: ci si va, anche se il suo tipo era spento.
        if let Some(i) = self.want.take().and_then(|w| self.all.iter().position(|e| e.path == w)) {
            self.cur = Some(i);
            self.off.remove(&self.all[i].label);
        }
        let missing = self.cur.is_none();
        if missing && !self.all.is_empty() {
            self.cur = Some(was.min(self.all.len() - 1));
        }
        self.relist();
        let changed = old.as_ref().is_none_or(|(p, t)| self.entry().is_none_or(|e| e.path != *p || e.mtime != *t));
        if changed || missing {
            self.stop();
            self.fix_current();
            self.arrive();
        } else {
            self.schedule();
        }
    }

    /// Ricalcola pallini ed elenco dei file visibili.
    fn relist(&mut self) {
        let mut n: HashMap<&str, (usize, bool)> = HashMap::new();
        for e in &self.all {
            let c = n.entry(&e.label).or_default();
            c.0 += 1;
            c.1 |= matches!(e.kind, Kind::Image | Kind::Video);
        }
        let mut v: Vec<Label> = n.into_iter().map(|(k, (count, media))| Label { name: k.into(), count, media }).collect();
        v.sort_by(|a, b| b.count.cmp(&a.count).then(a.name.cmp(&b.name)));
        self.labels = v;
        self.vis = (0..self.all.len()).filter(|i| !self.off.contains(&self.all[*i].label)).collect();
    }

    /// Dopo un cambio di filtro: se il file corrente è nascosto, passa al più vicino visibile.
    fn fix_current(&mut self) -> bool {
        let c = self.cur.unwrap_or(0);
        if self.cur.is_some() && self.vis.binary_search(&c).is_ok() {
            return false;
        }
        let i = self.vis.partition_point(|v| *v < c);
        self.cur = self.vis.get(i).or(self.vis.last()).copied();
        true
    }

    pub fn filter(&mut self, f: impl FnOnce(&mut HashSet<String>, &[Label])) {
        // Se non c'è nulla di visibile, si riparte da dove si era.
        let before = self.cur;
        f(&mut self.off, &self.labels);
        self.relist();
        if self.fix_current() || self.cur != before {
            self.stop();
            self.arrive();
        } else {
            self.schedule();
        }
    }

    /// Il filtro lascia in vista proprio e soltanto foto e video?
    pub fn only_media(&self) -> bool {
        !self.off.is_empty() && self.labels.iter().all(|l| l.media != self.off.contains(&l.name))
    }

    /// Solo foto e video; premuto di nuovo, torna tutto.
    pub fn toggle_media(&mut self) {
        if !self.labels.iter().any(|l| l.media) {
            self.say(tx::NO_MEDIA_HERE);
        } else if self.only_media() {
            self.filter(|o, _| o.clear());
        } else {
            self.filter(|o, all| *o = all.iter().filter(|l| !l.media).map(|l| l.name.clone()).collect());
        }
    }

    /// Un video più grande dello schermo, da mostrare alleggerito.
    pub fn lightened(&self) -> bool {
        self.set.light_video && !self.full_video && self.oversize()
    }

    pub fn oversize(&self) -> bool {
        let Status::Ready(Some((w, h))) = self.media_dims.get() else { return false };
        let (n, s) = (w as f32 * h as f32, self.screen.0 as f32 * self.screen.1 as f32);
        n > s * 1.1 && self.entry().is_some_and(|e| e.kind == Kind::Video)
    }

    /// Misura di un video ridotto allo schermo (il lato lungo conta anche per quelli verticali).
    pub fn shown_size(&self, d: (u32, u32)) -> (u32, u32) {
        crate::image_data::fit(d.0, d.1, self.screen)
    }

    pub fn screen(&self) -> (u32, u32) {
        self.screen
    }

    pub fn position(&self) -> Option<usize> {
        self.cur.and_then(|c| self.vis.binary_search(&c).ok())
    }

    // ------------------------------------------------------------ navigazione

    pub fn step(&mut self, n: i32) {
        let len = self.vis.len() as i64;
        let Some(p) = self.position() else { return };
        let t = p as i64 + n as i64;
        let t = if self.set.wrap && n.abs() == 1 { t.rem_euclid(len) } else { t.clamp(0, len - 1) };
        if t == p as i64 {
            self.edge = Some(Instant::now());
            return;
        }
        self.goto(t as usize, if n < 0 { -1 } else { 1 });
    }

    pub fn goto(&mut self, p: usize, going: i32) {
        let Some(i) = self.vis.get(p).copied() else { return };
        if self.cur == Some(i) {
            return;
        }
        self.going = going;
        let keep = self.slot().map(|s| s.item.clone());
        if let Some(it) = keep.filter(|i| matches!(**i, Item::Img { .. })) {
            self.stale = Some((it, self.view, Instant::now()));
        }
        self.stop();
        self.cur = Some(i);
        self.arrive();
    }

    fn stop(&mut self) {
        self.save_rotation();
        self.editing = None;
        self.no_thumb = None;
        self.resume = None;
        self.media = None;
        self.media_err = None;
        self.media_dims.set(Status::Loading);
        self.media_seen = false;
        self.started = false;
        self.anim = None;
        self.settle = None;
        self.rate_menu = false;
        self.full_video = false;
        self.press = None;
        if self.handler_on {
            self.handler_on = false;
            self.act(Act::DropHandler);
        }
    }

    fn arrive(&mut self) {
        let fast = self.nav_at.elapsed() < Duration::from_millis(160);
        self.nav_at = Instant::now();
        if self.set.keep_zoom {
            self.view.rot = 0;
        } else {
            self.view = View::default();
        }
        self.page = 0;
        self.text_pos = (0, 0.0);
        self.rate = 1.0;
        // Scorrendo veloci non si avviano video e animazioni che nessuno guarderà.
        self.settle = Some(Instant::now() + Duration::from_millis(if fast { 140 } else { 0 }));
        self.schedule();
        if self.set.info_open {
            self.load_info();
        }
        self.title();
    }

    fn title(&self) {
        let t = self.entry().map(|e| format!("{} - Palantir", e.name)).unwrap_or("Palantir".into());
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(self.hwnd, windows::core::PCWSTR(wide(&t).as_ptr()));
        }
    }

    pub fn uses_handler(&self, e: &Entry) -> bool {
        e.kind == Kind::Handler || (e.kind == Kind::Office && self.set.office_handler && !matches!(e.ext.as_str(), "csv" | "tsv"))
            // I vecchi formati binari li sappiamo leggere solo come testo: se Office c'è, meglio lui.
            || (matches!(e.ext.as_str(), "doc" | "dot" | "ppt" | "pps" | "rtf") && crate::preview::clsid(&e.ext).is_some())
    }

    fn settled(&mut self) {
        let Some(e) = self.entry().cloned() else { return };
        match e.kind {
            Kind::Video | Kind::Audio => self.start_media(false),
            Kind::Image => {
                self.anim = decode::animate(&e.path, &e.ext).map(|rx| Anim { rx, bmp: None, paused: false, next: Instant::now() });
            }
            _ if self.uses_handler(&e) => self.act(Act::ShowHandler(e.path.clone(), e.ext.clone())),
            _ => {}
        }
        self.want_apps(&e.ext, e.kind);
    }

    fn start_media(&mut self, force_fallback: bool) {
        let Some(e) = self.entry().cloned() else { return };
        let video = e.kind == Kind::Video;
        let r = if force_fallback { media::fallback(&e.path, video).ok_or(String::new()) } else { media::open(&e.path, &e.ext, video, &self.g) };
        match r {
            Ok(mut p) => {
                p.volume(self.set.volume, self.set.muted);
                p.looping(self.set.loop_media);
                if self.rate != 1.0 {
                    p.rate(self.rate);
                }
                if self.started || (video && self.set.autoplay_video) || (!video && self.set.autoplay_audio) {
                    self.started = true;
                    p.play();
                }
                self.media = Some(p);
            }
            Err(_) => {
                self.media = None;
                self.media_err = Some(tx::E_CODEC);
            }
        }
    }

    // ------------------------------------------------------------ caricamento

    fn job(&self, e: &Entry, page: u32, urgent: bool) -> Job {
        Job { key: Key::of(e, page), ext: e.ext.clone(), kind: e.kind, q: Quality::Screen, max: Some(self.screen), urgent }
    }

    fn schedule(&mut self) {
        let mut v = vec![];
        let ready = |s: &Self, k: &Key| s.cache.get(k).is_some_and(|x| x.q != Quality::Thumb);
        if let Some(e) = self.entry() {
            let k = self.key().unwrap();
            if !ready(self, &k) {
                v.push(self.job(e, k.page, true));
            }
            if let Some(Item::Img { pages, .. }) = self.slot().map(|s| &*s.item) {
                // Pagine accanto, per PDF e TIFF.
                for p in [k.page + 1, k.page.wrapping_sub(1), k.page + 2] {
                    if p < *pages && !ready(self, &Key::of(e, p)) {
                        v.push(self.job(e, p, false));
                    }
                }
            }
        }
        if let Some(p) = self.position() {
            let (d, w) = (self.going as i64, self.set.wheel_step as i64);
            let mut seen = HashSet::new();
            for o in [d, w * d, -d, 2 * d, 2 * w * d, -w * d, 3 * d] {
                let Some(i) = usize::try_from(p as i64 + o).ok().and_then(|q| self.vis.get(q)) else { continue };
                let e = &self.all[*i];
                let heavy = e.size > 200 << 20 && e.kind != Kind::Video;
                if seen.insert(*i) && !heavy && !matches!(e.kind, Kind::Other | Kind::Handler) && !ready(self, &Key::of(e, 0)) {
                    v.push(self.job(e, 0, false));
                }
            }
        }
        self.loader.request(v);
        self.evict();
    }

    fn evict(&mut self) {
        let cur = self.key();
        let mut total: usize = self.cache.values().map(|s| s.bytes).sum();
        while total > CACHE_BYTES {
            let Some(k) = self.cache.iter().filter(|(k, _)| Some(*k) != cur.as_ref()).min_by_key(|(_, s)| s.used).map(|(k, _)| k.clone()) else { return };
            total -= self.cache.remove(&k).map_or(0, |s| s.bytes);
        }
    }

    fn receive(&mut self, l: Loaded) {
        if l.q == Quality::Thumb && (self.cache.contains_key(&l.key) || self.no_thumb.as_ref() == Some(&l.key)) {
            return;
        }
        if l.res.is_err() && l.q == Quality::Full {
            // Il dettaglio non è arrivato: si tiene ciò che c'è, senza riprovare all'infinito.
            if let Some(s) = self.cache.get_mut(&l.key) {
                s.q = Quality::Full;
                s.max = None;
            }
            return;
        }
        let (item, bytes) = match l.res {
            Err(e) => (Item::Fail(e), 0),
            Ok(Content::Image(i)) => match self.g.upload(&i) {
                Ok(bmp) => (Item::Img { bmp, w: i.w, h: i.h, fw: i.fw, fh: i.fh, pages: i.pages }, i.px.len()),
                Err(_) => (Item::Fail(tx::E_VRAM.into()), 0),
            },
            Ok(Content::Doc(pages)) => (Item::Doc { pages, imgs: Default::default() }, 8 << 20),
            Ok(Content::Text(t)) => {
                let b = t.lines.iter().map(|l| l.len() + 24).sum();
                (Item::Text(t), b)
            }
            Ok(Content::Audio(a)) => {
                let cover = a.cover.and_then(|c| self.g.upload(&c).ok().map(|b| (b, c.w, c.h)));
                (Item::Audio { cover, title: a.title, artist: a.artist, album: a.album }, 3 << 20)
            }
        };
        self.tick += 1;
        let first = !self.cache.get(&l.key).is_some_and(|s| s.q != Quality::Thumb);
        // Ora si sa quante pagine ci sono: si preparano le vicine.
        let more = first && matches!(item, Item::Img { pages: 2.., .. }) && self.key().as_ref() == Some(&l.key);
        self.cache.insert(l.key, Slot { item: Rc::new(item), q: l.q, max: l.max, bytes, used: self.tick });
        if more {
            self.schedule();
        } else {
            self.evict();
        }
    }

    /// Chiede più pixel quando lo zoom supera quelli disponibili. `need` = larghezza sullo schermo.
    pub fn detail(&mut self, need: (f32, f32)) {
        let (Some(e), Some(k)) = (self.entry(), self.key()) else { return };
        let Some(s) = self.cache.get(&k) else { return };
        let Item::Img { w, h, fw, fh, .. } = &*s.item else { return };
        let vector = e.kind == Kind::Pdf || matches!(e.ext.as_str(), "svg" | "svgz");
        if s.q == Quality::Thumb || (need.0 <= *w as f32 * 1.05 && need.1 <= *h as f32 * 1.05) {
            return;
        }
        let max = if vector {
            if s.q == Quality::Full && s.max.is_none() || *w >= 8000 || *h >= 8000 {
                return;
            }
            let k = (need.0 / *w as f32).max(need.1 / *h as f32) * 1.25;
            Some((((*w as f32 * k) as u32).min(8192), ((*h as f32 * k) as u32).min(8192)))
        } else {
            if s.q == Quality::Full || (w >= fw && h >= fh) || e.kind != Kind::Image {
                return;
            }
            None
        };
        let j = Job { q: Quality::Full, max, ..self.job(e, k.page, true) };
        self.loader.request(vec![j]);
    }

    /// Legge i dettagli del file corrente e, in anticipo, quelli dei vicini.
    pub fn load_info(&mut self) {
        self.info_at = Instant::now();
        if self.infos.len() > 3000 {
            self.infos.clear();
        }
        let Some(p) = self.position() else { return };
        let (d, w) = (self.going as i64, self.set.wheel_step as i64);
        let mut v: Vec<(Key, Kind)> = vec![];
        for o in [0, d, w * d, -d, 2 * d, 3 * d] {
            if let Some(e) = usize::try_from(p as i64 + o).ok().and_then(|q| self.vis.get(q)).map(|i| &self.all[*i]) {
                let k = Key::of(e, 0);
                if !self.infos.contains_key(&k) && !v.iter().any(|x| x.0 == k) {
                    v.push((k, e.kind));
                }
            }
        }
        if v.is_empty() {
            return;
        }
        let n = self.info_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let (tx, gen) = (self.tx.clone(), self.info_gen.clone());
        std::thread::spawn(move || {
            com_sta();
            for (key, kind) in v {
                // Si è già passati oltre: i file che restano non servono più.
                if gen.load(Ordering::SeqCst) != n {
                    return;
                }
                let rows = info::read(&key.path, kind);
                let _ = tx.send(Msg::Info { key, rows });
                wake();
            }
        });
    }

    /// Dettagli e contenuto del file corrente sono arrivati?
    pub fn info_ready(&self) -> bool {
        let Some(e) = self.entry() else { return true };
        self.infos.contains_key(&Key::of(e, 0)) && self.slot().is_some() && (e.kind != Kind::Video || self.media_seen || self.media_err.is_some())
    }

    pub const INFO_WAIT: Duration = Duration::from_millis(800);

    fn want_apps(&mut self, ext: &str, kind: Kind) {
        if ext.is_empty() || self.apps.contains_key(ext) {
            return;
        }
        self.apps.insert(ext.into(), None);
        let (tx, ext) = (self.tx.clone(), ext.to_string());
        std::thread::spawn(move || {
            // Prima l'immagine, poi il menu: così l'apertura resta immediata.
            std::thread::sleep(Duration::from_millis(150));
            let apps = openwith::list(&ext, kind);
            let _ = tx.send(Msg::Apps { ext, apps });
            wake();
        });
    }

    // ------------------------------------------------------------ messaggi e tempo

    /// Smaltisce la posta e avanza ciò che dipende dal tempo. Dice se ridisegnare.
    pub fn pump(&mut self) -> bool {
        let mut dirty = false;
        while let Ok(l) = self.loaded.try_recv() {
            self.receive(l);
            dirty = true;
        }
        while let Ok(m) = self.rx.try_recv() {
            dirty = true;
            match m {
                Msg::Folder { gen, entries } if gen == self.gen => {
                    self.scanning = false;
                    self.set_entries(entries);
                }
                Msg::Folder { .. } => {}
                Msg::Changed(d) => {
                    if Some(&d) == self.dir.as_ref() {
                        self.refresh_at = Some(Instant::now());
                    }
                }
                Msg::Apps { ext, apps } => {
                    self.apps.insert(ext, Some(apps));
                }
                Msg::Info { key, rows } => {
                    self.infos.insert(key, rows);
                }
                Msg::Update(u) => {
                    if u == Upd::Installing {
                        self.act(Act::Close);
                    }
                    self.upd = u;
                }
                Msg::Toast(s) => self.say(s),
                Msg::Done(d) => self.done(d),
            }
        }
        if self.refresh_at.take().is_some() {
            self.rescan();
        }
        if self.settle.is_some_and(|t| t <= Instant::now()) {
            self.settle = None;
            self.settled();
            dirty = true;
        }
        if self.turning.as_ref().is_some_and(|t| !crate::rotate::video(&t.1) && t.3.elapsed() >= SAVE_ROTATION) {
            self.save_rotation();
        }
        dirty |= self.tick_media();
        dirty |= self.tick_anim();
        dirty
    }

    fn tick_media(&mut self) -> bool {
        let Some(m) = &mut self.media else { return false };
        let st = m.status();
        self.media_dims.set(st);
        let video = self.entry().is_some_and(|e| e.kind == Kind::Video);
        let m = self.media.as_mut().unwrap();
        let bad = st == Status::Failed || (video && st == Status::Ready(None));
        if bad && m.name() != "mpv" {
            // Codec mancante in Windows (tipico l'HEVC degli iPhone): si passa a mpv.
            let audio_only = st != Status::Failed;
            if media::mpv_available() {
                self.start_media(true);
            } else if !audio_only {
                self.media = None;
                self.media_err = Some(tx::E_CODEC);
            } else {
                self.media_seen = true;
            }
            return true;
        }
        if bad && st == Status::Failed {
            self.media = None;
            self.media_err = Some(tx::E_MEDIA);
            return true;
        }
        let playing = !m.paused() && !m.ended();
        let first = matches!(st, Status::Ready(_)) && !self.media_seen;
        if first {
            if let Some(t) = self.resume.take() {
                m.seek(t);
            }
        }
        self.media_seen |= first;
        playing || first || st == Status::Loading
    }

    fn tick_anim(&mut self) -> bool {
        let Some(a) = &mut self.anim else { return false };
        if a.paused || Instant::now() < a.next {
            return false;
        }
        match a.rx.try_recv() {
            Ok(f) => {
                a.bmp = self.g.upload(&f.im).ok();
                let now = Instant::now();
                a.next += Duration::from_millis(f.ms as u64);
                if a.next < now {
                    a.next = now;
                }
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(_) => {
                if a.bmp.is_none() {
                    self.anim = None;
                }
                false
            }
        }
    }

    /// Fra quanto serve un nuovo giro: None = si può dormire finché non succede qualcosa.
    pub fn next_wake(&self) -> Option<Duration> {
        let now = Instant::now();
        let mut t: Option<Duration> = None;
        let mut at = |x: Instant| {
            let d = x.saturating_duration_since(now);
            t = Some(t.map_or(d, |v| v.min(d)));
        };
        if let Some(s) = self.settle {
            at(s);
        }
        if let Some(a) = &self.anim {
            if !a.paused {
                at(a.next.max(now + Duration::from_millis(if a.bmp.is_none() { 8 } else { 2 })));
            }
        }
        if let Some((s, t0)) = &self.toast {
            at(*t0 + Duration::from_millis(toast_ms(s) as u64));
        }
        if let Some(t) = self.turning.as_ref().filter(|t| !crate::rotate::video(&t.1)) {
            at(t.3 + SAVE_ROTATION);
        }
        if let Some((_, _, t0)) = &self.stale {
            at(*t0 + Duration::from_millis(260));
        }
        if self.slot().is_none() && self.entry().is_some() {
            at(now + Duration::from_millis(33));
        }
        if self.set.info_open && !self.info_ready() {
            at((self.info_at + Self::INFO_WAIT).max(now + Duration::from_millis(50)));
        }
        if let Some(t0) = self.edge {
            at(t0 + Duration::from_secs_f32(EDGE));
        }
        if self.nav_at.elapsed() < HOLD {
            at(self.nav_at + HOLD);
        }
        if self.full || self.media.is_some() {
            at((self.last_move + Duration::from_millis(2600)).max(now + Duration::from_millis(100)));
        }
        t
    }

    pub fn playing(&self) -> bool {
        self.media.as_ref().is_some_and(|m| !m.paused() && !m.ended())
    }

    pub fn act(&mut self, a: Act) {
        self.acts.push(a);
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(self.hwnd), WM_ACTION, Default::default(), Default::default());
        }
    }

    // ------------------------------------------------------------ comandi

    pub fn toggle_play(&mut self) {
        if let Some(a) = &mut self.anim {
            a.paused = !a.paused;
            a.next = Instant::now();
            return;
        }
        if let Some(m) = &mut self.media {
            if m.paused() || m.ended() {
                m.play();
            } else {
                m.pause();
            }
            self.started = true;
            self.last_move = Instant::now();
        } else if self.entry().is_some_and(|e| matches!(e.kind, Kind::Video | Kind::Audio)) && self.media_err.is_none() {
            // Space premuto prima che il video sia pronto: partirà appena possibile.
            self.started = true;
        }
    }

    pub fn seek_by(&mut self, d: f64) {
        if let Some(m) = &mut self.media {
            let t = (m.pos() + d).clamp(0.0, m.dur());
            m.seek(t);
            let s = format!("{} / {}", fmt_time(t), fmt_time(m.dur()));
            self.say(s);
        }
    }

    pub fn set_volume(&mut self, v: f32, muted: bool) {
        self.set.volume = v.clamp(0.0, 1.0);
        self.set.muted = muted;
        if let Some(m) = &mut self.media {
            m.volume(self.set.volume, muted);
        }
        self.say(if muted { tx::MUTED.into() } else { tx::VOLUME.with(&[&(self.set.volume * 100.0).round().to_string()]) });
    }

    pub fn set_rate(&mut self, r: f64) {
        self.rate = r;
        if let Some(m) = &mut self.media {
            m.rate(r);
        }
        self.say(tx::SPEED.with(&[&tx::num(r, 2)]));
    }

    fn rate_step(&mut self, d: i32) {
        let i = RATES.iter().position(|r| *r == self.rate).unwrap_or(3) as i32 + d;
        self.set_rate(RATES[i.clamp(0, RATES.len() as i32 - 1) as usize]);
    }

    pub fn pages(&self) -> u32 {
        match self.slot().map(|s| &*s.item) {
            Some(Item::Img { pages, .. }) if self.entry().is_some_and(|e| matches!(e.kind, Kind::Pdf | Kind::Image)) => *pages,
            Some(Item::Doc { pages, .. }) => pages.len() as u32,
            _ => 1,
        }
    }

    /// Un PDF ancora da caricare alla pagina nuova non deve far perdere il conteggio.
    pub fn turn(&mut self, d: i32) {
        let n = self.pages();
        let p = (self.page as i64 + d as i64).clamp(0, n as i64 - 1) as u32;
        if p != self.page {
            if let Some(s) = self.slot() {
                self.stale = Some((s.item.clone(), self.view, Instant::now()));
            }
            self.page = p;
            (self.view.x, self.view.y) = (0.0, 0.0);
            self.schedule();
        }
    }

    pub fn is_text(&self) -> bool {
        matches!(self.slot().map(|s| &*s.item), Some(Item::Text(_)))
    }

    fn line_height(&mut self, i: usize, w: f32, ts: Ts) -> Option<f32> {
        let it = self.slot()?.item.clone();
        let Item::Text(t) = &*it else { return None };
        let l = self.g.layout(t.lines.get(i)?, ts, true, w)?;
        Some(metrics(&l).1)
    }

    pub fn text_metrics(&self, area: Rect) -> (Rect, Ts) {
        let w = (area.w - 120.0).clamp(200.0, 1040.0);
        (rect(area.cx() - w / 2.0, area.y + 18.0, w, area.h - 36.0), Ts((140.0 * self.view.zoom).clamp(60.0, 900.0) as u16, 400))
    }

    pub fn scroll_text(&mut self, px: f32) {
        let area = self.area();
        let (r, ts) = self.text_metrics(area);
        let n = match self.slot().map(|s| &*s.item) {
            Some(Item::Text(t)) => t.lines.len(),
            _ => return,
        };
        let (mut i, mut o) = self.text_pos;
        o += px;
        while o < 0.0 && i > 0 {
            i -= 1;
            o += self.line_height(i, r.w, ts).unwrap_or(18.0);
        }
        loop {
            let h = self.line_height(i, r.w, ts).unwrap_or(18.0);
            if o < h || i + 1 >= n {
                break;
            }
            o -= h;
            i += 1;
        }
        self.text_pos = if i + 1 >= n { (n - 1, 0.0) } else { (i, o.max(0.0)) };
    }

    pub fn area(&self) -> Rect {
        let v = self.g.view();
        let w = if self.set.info_open { (v.w - 300.0).max(200.0) } else { v.w };
        if self.full {
            rect(0.0, 0.0, w, v.h)
        } else {
            rect(0.0, TOP, w, (v.h - TOP - BOTTOM).max(10.0))
        }
    }

    pub fn zoom_by(&mut self, k: f32, at: Option<(f32, f32)>) {
        let a = self.area();
        if self.is_text() {
            self.view.zoom = (self.view.zoom * k).clamp(0.5, 5.0);
            return;
        }
        let v = &mut self.view;
        let z = (v.zoom * k).clamp(0.2, 60.0);
        // Il fit è un punto di arresto naturale.
        let z = if (v.zoom - 1.0) * (z - 1.0) < 0.0 { 1.0 } else { z };
        let k = z / v.zoom;
        let (mx, my) = at.map(|p| (p.0 - a.cx(), p.1 - a.cy())).unwrap_or((0.0, 0.0));
        v.x = mx - (mx - v.x) * k;
        v.y = my - (my - v.y) * k;
        v.zoom = z;
    }

    /// Dimensioni naturali del contenuto (pixel) e se può essere ingrandito per riempire lo spazio.
    pub fn natural(&self) -> Option<(f32, f32, bool)> {
        let kind = self.entry()?.kind;
        if kind == Kind::Video {
            if let Some(Status::Ready(Some((w, h)))) = self.media_size() {
                return Some((w as f32, h as f32, true));
            }
        }
        match &*self.slot()?.item {
            Item::Img { fw, fh, .. } => Some((*fw as f32, *fh as f32, self.set.upscale || matches!(kind, Kind::Pdf | Kind::Video))),
            Item::Doc { pages, .. } => pages.get(self.page as usize).map(|p| (p.w, p.h, true)),
            _ => None,
        }
    }

    fn media_size(&self) -> Option<Status> {
        self.media.as_ref().map(|_| self.media_dims.get())
    }

    /// Rettangolo in cui disegnare, zoom compreso. Con rotazione di 90° è quello già ruotato.
    pub fn place(&self, a: Rect, n: (f32, f32, bool), v: &View) -> Rect {
        let (w, h) = if v.rot % 2 == 1 { (n.1, n.0) } else { (n.0, n.1) };
        let px = self.g.scale;
        let fit = (a.w * px / w).min(a.h * px / h);
        let s = if n.2 { fit } else { fit.min(1.0) } * v.zoom / px;
        let (dw, dh) = (w * s, h * s);
        // Niente vuoti ai bordi quando l'immagine è più grande dello spazio.
        let lim = |o: f32, d: f32, s: f32| if d <= s { 0.0 } else { o.clamp(-(d - s) / 2.0, (d - s) / 2.0) };
        rect(a.cx() + lim(v.x, dw, a.w) - dw / 2.0, a.cy() + lim(v.y, dh, a.h) - dh / 2.0, dw, dh)
    }

    pub fn clamp_view(&mut self) {
        if let Some(n) = self.natural() {
            let a = self.area();
            let r = self.place(a, n, &self.view);
            (self.view.x, self.view.y) = (r.cx() - a.cx(), r.cy() - a.cy());
        }
    }

    /// Percentuale di ingrandimento rispetto ai pixel originali.
    pub fn percent(&self) -> Option<f32> {
        if self.is_text() {
            return Some(self.view.zoom * 100.0);
        }
        let n = self.natural()?;
        let r = self.place(self.area(), n, &self.view);
        let w = if self.view.rot % 2 == 1 { n.1 } else { n.0 };
        Some(r.w * self.g.scale / w * 100.0)
    }

    pub fn actual_size(&mut self, at: Option<(f32, f32)>) {
        if let Some(p) = self.percent() {
            if p > 0.0 {
                self.zoom_by(100.0 / p, at);
            }
        }
    }

    pub fn fit(&mut self) {
        self.view = View { rot: self.view.rot, ..Default::default() };
    }

    pub fn rotate(&mut self, d: i32) {
        self.view = View { rot: (self.view.rot as i32 + d).rem_euclid(4) as u8, ..Default::default() };
        let Some(e) = self.entry().filter(|e| matches!(e.kind, Kind::Image | Kind::Video) && self.set.save_rotation) else { return };
        if !crate::rotate::supported(&e.ext) {
            self.say(tx::E_ROTATE_FORMAT);
            return;
        }
        let e = e.clone();
        // Un avviso rimasto dal file di prima qui sarebbe falso.
        self.toast = None;
        let n = self.turning.as_ref().filter(|t| t.0 == e.path).map_or(0, |t| t.2) + d;
        self.turning = Some((e.path, e.ext, n, Instant::now()));
    }

    pub fn wheel(&mut self, delta: i32, ctrl: bool, shift: bool) {
        self.wheel += delta;
        let n = self.wheel / 120;
        self.wheel -= n * 120;
        let (mx, my) = (self.ui.mx, self.ui.my);
        if self.modal != Modal::None {
            if self.modal == Modal::Keys { &mut self.keys_scroll } else { &mut self.set_scroll }.wheel(-delta as f32 * 0.6);
            return;
        }
        if self.menu.is_some() {
            self.menu_scroll.wheel(-delta as f32 * 0.6);
            return;
        }
        if self.set.info_open && mx > self.area().r() {
            self.info_scroll.wheel(-delta as f32 * 0.6);
            return;
        }
        if self.chips.has(mx, my) {
            self.chip_scroll -= delta as f32 * 0.6;
            return;
        }
        if self.volume_zone.has(mx, my) {
            self.wheel = 0;
            self.set_volume(self.set.volume + delta as f32 / 120.0 * 0.05, false);
            return;
        }
        if self.rate_zone.has(mx, my) {
            if n != 0 {
                self.rate_step(n);
            }
            return;
        }
        if ctrl {
            // Continuo anche con i touchpad, che mandano frazioni di scatto.
            self.wheel = 0;
            self.zoom_by(1.18f32.powf(delta as f32 / 120.0), Some((mx, my)));
            return;
        }
        if shift {
            if self.is_text() {
                self.wheel = 0;
                self.scroll_text(-delta as f32 * 0.6);
            } else if n != 0 {
                self.turn(-n);
            }
            return;
        }
        if n != 0 {
            self.step(-n * self.set.wheel_step as i32);
        }
    }

    pub fn toggle_info(&mut self) {
        self.set.info_open = !self.set.info_open;
        self.panel = None;
        if self.set.info_open {
            self.info_scroll = Scroll::default();
            self.load_info();
        }
    }

    pub fn key_down(&mut self, vk: u16, ctrl: bool, shift: bool) -> bool {
        const LEFT: u16 = 0x25;
        let c = |x: char| x as u16;
        let media = self.media.is_some();
        if self.modal != Modal::None || self.menu.is_some() {
            if vk == 0x1b || (self.modal == Modal::Keys && vk == 0x70) {
                self.modal = Modal::None;
                self.menu = None;
                self.set.save();
                return true;
            }
            if self.modal != Modal::None {
                return false;
            }
        }
        match vk {
            LEFT if ctrl || shift => self.seek_by(if ctrl { -30.0 } else { -5.0 }),
            0x27 if ctrl || shift => self.seek_by(if ctrl { 30.0 } else { 5.0 }),
            LEFT => self.step(-1),
            0x27 => self.step(1),
            0x26 | 0x28 => {
                let up = vk == 0x26;
                if media {
                    self.set_volume(self.set.volume + if up { 0.05 } else { -0.05 }, false);
                } else if self.is_text() {
                    self.scroll_text(if up { -60.0 } else { 60.0 });
                } else if self.view.zoom > 1.0 {
                    self.view.y += if up { 80.0 } else { -80.0 };
                    self.clamp_view();
                } else {
                    self.turn(if up { -1 } else { 1 });
                }
            }
            0x21 | 0x22 => {
                let d = if vk == 0x21 { -1 } else { 1 };
                if self.is_text() {
                    let h = self.area().h - 80.0;
                    self.scroll_text(d as f32 * h);
                } else if self.pages() > 1 {
                    self.turn(d);
                } else {
                    self.step(d * self.set.wheel_step as i32);
                }
            }
            0x24 => self.goto(0, 1),
            0x23 => self.goto(self.vis.len().saturating_sub(1), -1),
            0x20 => {
                if self.media.is_some() || self.anim.is_some() || self.entry().is_some_and(|e| matches!(e.kind, Kind::Video | Kind::Audio)) {
                    self.toggle_play();
                } else {
                    self.step(1);
                }
            }
            0x1b if self.full => self.act(Act::Fullscreen),
            0x7a => self.act(Act::Fullscreen),
            // Come il visualizzatore del Mac: Invio apre da Esplora file e Invio richiude.
            0x0d if !ctrl && !shift && self.editing.is_none() => self.enter = true,
            0x70 => {
                self.modal = Modal::Keys;
                self.keys_scroll = Scroll::default();
            }
            0x74 => self.rescan(),
            0x71 => self.edit_path(),
            0x2e if !ctrl && !shift => self.trash(),
            k if ctrl && k == c('Z') => self.undo(),
            k if ctrl && k == c('O') => self.act(Act::OpenDialog),
            k if ctrl && k == c('C') => self.copy(),
            k if ctrl && k == c('E') => self.reveal(),
            k if ctrl && k == c('W') => self.act(Act::Close),
            0xbb | 0x6b => self.zoom_by(1.25, None),
            0xbd | 0x6d => self.zoom_by(0.8, None),
            0xbc | 0xbe if media => self.rate_step(if vk == 0xbc { -1 } else { 1 }),
            k if k == c('0') || k == 0x60 => self.fit(),
            k if k == c('1') || k == 0x61 => self.actual_size(None),
            _ if ctrl => return false,
            k if k == c('F') => self.act(Act::Fullscreen),
            k if k == c('I') => self.toggle_info(),
            k if k == c('R') => self.rotate(if shift { -1 } else { 1 }),
            k if k == c('M') => self.set_volume(self.set.volume, !self.set.muted),
            k if k == c('L') => {
                self.toggle_loop();
            }
            k if k == c('V') => self.toggle_media(),
            k if k == c('A') => self.filter(|o, _| o.clear()),
            _ => return false,
        }
        true
    }

    /// Si chiude al rilascio: tenendo premuto Invio, le ripetizioni arriverebbero a Esplora file,
    /// che riaprirebbe subito il file.
    pub fn enter_up(&mut self) {
        if std::mem::take(&mut self.enter) {
            self.act(Act::Close);
        }
    }

    pub fn toggle_loop(&mut self) {
        self.set.loop_media = !self.set.loop_media;
        let on = self.set.loop_media;
        if let Some(m) = &mut self.media {
            m.looping(on);
        }
        self.say(if on { tx::LOOP_ON } else { tx::LOOP_OFF });
    }

    pub fn copy(&mut self) {
        if let Some(e) = self.entry() {
            let ok = crate::window::copy_file(self.hwnd, &e.path);
            self.say(if ok { tx::COPIED } else { tx::COPY_FAILED });
        }
    }

    pub fn reveal(&self) {
        if let Some(e) = self.entry() {
            openwith::reveal(&e.path);
        }
    }

    pub fn launch(&mut self, l: Launch, name: String) {
        let Some(p) = self.entry().map(|e| e.path.clone()) else { return };
        if let Some(m) = &mut self.media {
            m.pause();
        }
        self.menu = None;
        self.say(tx::OPENING.with(&[&name]));
        self.save_rotation();
        if self.ops.busy() {
            self.launching = Some((l, name, p));
        } else {
            self.start_app(l, name, p);
        }
    }

    fn start_app(&self, l: Launch, name: String, p: PathBuf) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if !openwith::launch(&l, &p) {
                let _ = tx.send(Msg::Toast(tx::OPEN_FAILED.with(&[&name])));
                wake();
            }
        });
    }

    // ------------------------------------------------------------ operazioni sui file

    /// Lascia il file corrente, così lo si può spostare; ciò che si vede resta.
    fn release(&mut self) {
        let Some(e) = self.entry() else { return };
        let (path, playable) = (e.path.clone(), matches!(e.kind, Kind::Video | Kind::Audio));
        crate::pdf::close(&path);
        if playable && self.media.is_some() {
            let (at, on) = self.media.as_ref().map_or((0.0, false), |m| (m.pos(), !m.paused() && !m.ended()));
            self.media = None;
            self.media_seen = false;
            self.media_dims.set(Status::Loading);
            self.settle = None;
            self.resume = (at > 0.0).then_some(at);
            self.started = on;
        }
        if self.handler_on {
            self.handler_on = false;
            self.act(Act::DropHandler);
        }
    }

    /// Dopo `release`: rimette in funzione ciò che era stato chiuso.
    fn reopen(&mut self) {
        if let Some(e) = self.entry() {
            if matches!(e.kind, Kind::Video | Kind::Audio) || self.uses_handler(e) {
                self.settle = Some(Instant::now());
            }
        }
    }

    /// Toglie un file dall'elenco; se era quello mostrato passa al successivo.
    fn forget(&mut self, path: &Path) {
        let Some(i) = self.all.iter().position(|e| e.path == path) else { return };
        let here = self.cur == Some(i);
        let place = self.position();
        if here {
            self.stop();
            self.stale = None;
        }
        self.all.remove(i);
        self.cur = self.cur.filter(|_| !here).map(|c| if c > i { c - 1 } else { c });
        self.relist();
        if here {
            self.cur = place.and_then(|p| self.vis.get(p)).or(self.vis.last()).copied();
            self.arrive();
        } else {
            self.schedule();
        }
    }

    pub fn trash(&mut self) {
        let Some(p) = self.entry().map(|e| e.path.clone()) else { return };
        // Una rotazione in attesa si salva prima: la coda rispetta l'ordine.
        self.save_rotation();
        self.release();
        self.gone.insert(p.clone());
        self.forget(&p);
        self.ops.send(Op::Trash(p), false);
    }

    pub fn undo(&mut self) {
        if let Some((_, _, n, _)) = self.turning.take() {
            // Non ancora salvata: basta tornare com'era.
            self.view = View { rot: (self.view.rot as i32 - n).rem_euclid(4) as u8, ..Default::default() };
            return;
        }
        if self.ops.busy() {
            self.undo_later = true;
            return;
        }
        match self.undo.pop() {
            None => self.say(tx::NOTHING_TO_UNDO),
            Some(Undo::Trash(bin, to)) => self.ops.send(Op::Restore(bin, to), true),
            Some(Undo::Move(from, to)) => {
                if self.entry().is_some_and(|e| e.path == from) {
                    self.release();
                }
                self.ops.send(Op::Move { from, to: to.to_string_lossy().into_owned() }, true);
            }
            Some(Undo::Rotate(path, ext, turns)) => {
                if self.entry().is_some_and(|e| e.path == path) {
                    self.view = View { rot: (self.view.rot + turns) % 4, ..Default::default() };
                    if crate::rotate::video(&ext) {
                        self.release();
                    }
                }
                self.ops.send(Op::Rotate { path, ext, turns }, true);
            }
        }
    }

    pub fn edit_path(&mut self) {
        if let Some(e) = self.entry() {
            self.editing = Some(Editing { path: e.path.clone(), text: e.path.to_string_lossy().into_owned(), err: None });
            self.menu = None;
            self.act(Act::EditPath);
        }
    }

    pub fn close_edit(&mut self) {
        self.editing = None;
    }

    /// Invio nel campo del percorso.
    pub fn confirm_edit(&mut self, text: String) {
        let Some(ed) = self.editing.take() else { return };
        if text == ed.path.to_string_lossy() {
            return;
        }
        match crate::fileops::target(&ed.path, &text) {
            Err(e) => self.editing = Some(Editing { path: ed.path, text, err: Some(e) }),
            Ok(p) if p == ed.path => {}
            Ok(_) => {
                self.save_rotation();
                self.release();
                self.ops.send(Op::Move { from: ed.path, to: text }, false);
            }
        }
    }

    /// Una foto si salva dopo un istante. Un video, che in riproduzione è bloccato, quando lo si lascia:
    /// così non si interrompe mai.
    pub fn save_rotation(&mut self) {
        let Some((path, ext, n, _)) = self.turning.take() else { return };
        let turns = n.rem_euclid(4) as u8;
        if turns != 0 {
            if crate::rotate::video(&ext) && self.entry().is_some_and(|e| e.path == path) {
                self.release();
            }
            self.ops.send(Op::Rotate { path, ext, turns }, false);
        }
    }

    fn done(&mut self, d: Done) {
        let undo = d.undo;
        match (d.op, d.res) {
            (Op::Trash(p), Ok(bin)) => {
                self.gone.remove(&p);
                self.undo.push(Undo::Trash(bin, p));
                self.say(tx::TRASHED);
            }
            (Op::Trash(p), Err(e)) => {
                self.gone.remove(&p);
                self.want = Some(p);
                self.say(e);
            }
            (Op::Restore(_, _), Ok(p)) => {
                self.say(tx::RESTORED);
                self.visit(p);
            }
            (Op::Restore(bin, p), Err(e)) => {
                // Se il motivo si può rimuovere (posto occupato, disco pieno), si potrà riprovare.
                if e != tx::E_BIN_EMPTIED {
                    self.undo.push(Undo::Trash(bin, p));
                }
                self.say(e);
            }
            (Op::Move { from, .. }, Ok(to)) => {
                if from == to {
                    self.reopen();
                } else {
                    self.moved(&from, &to, undo);
                }
            }
            (Op::Move { from, to }, Err(e)) => {
                self.reopen();
                // Il campo si riapre com'era scritto, con il motivo accanto.
                if !undo && self.entry().is_some_and(|x| x.path == from) {
                    self.editing = Some(Editing { path: from, text: to, err: Some(e) });
                    self.act(Act::EditPath);
                } else {
                    if undo {
                        self.undo.push(Undo::Move(from, to.into()));
                    }
                    self.say(e);
                }
            }
            (Op::Rotate { path, ext, turns }, Ok(_)) => {
                self.rotated(&path, turns);
                if undo {
                    self.say(tx::ROTATION_UNDONE);
                } else {
                    self.undo.push(Undo::Rotate(path, ext, 4 - turns));
                    self.say(tx::ROTATION_SAVED);
                }
            }
            (Op::Rotate { path, ext, turns }, Err(e)) => {
                if undo {
                    // Il file è rimasto ruotato: si rivede com'è, e si potrà riprovare.
                    if self.entry().is_some_and(|x| x.path == path) {
                        self.view = View { rot: (self.view.rot + 4 - turns) % 4, ..Default::default() };
                    }
                    self.undo.push(Undo::Rotate(path, ext, turns));
                }
                self.say(e);
            }
        }
        if !self.ops.busy() {
            // Il video lasciato per scriverci dentro riprende da dov'era.
            if self.media.is_none() && self.media_err.is_none() && self.entry().is_some_and(|e| e.kind == Kind::Video) {
                self.reopen();
            }
            if let Some((l, n, p)) = self.launching.take() {
                self.start_app(l, n, p);
            }
        }
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.rescan();
        if std::mem::take(&mut self.undo_later) {
            self.undo();
        }
    }

    /// Mostra un file che è appena tornato al suo posto.
    fn visit(&mut self, p: PathBuf) {
        if p.parent() == self.dir.as_deref() {
            self.want = Some(p);
        } else {
            self.open(&p);
        }
    }

    fn moved(&mut self, from: &Path, to: &Path, undo: bool) {
        let same_dir = from.parent() == to.parent();
        self.say(match (undo, same_dir) {
            (true, _) => tx::MOVED_BACK.into(),
            (_, true) => tx::RENAMED.into(),
            _ => tx::MOVED.with(&[&to.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default()]),
        });
        if !undo {
            self.undo.push(Undo::Move(to.into(), from.into()));
        }
        if !same_dir {
            self.forget(from);
            if undo {
                self.visit(to.into());
            }
            return;
        }
        let Some(i) = self.all.iter().position(|e| e.path == from) else {
            if undo {
                self.visit(to.into());
            }
            return;
        };
        let Some(e) = Entry::from_path(to) else { return };
        // Ciò che era già pronto resta valido: cambia solo il nome.
        if e.kind == self.all[i].kind {
            for k in self.cache.keys().filter(|k| k.path == from).cloned().collect::<Vec<_>>() {
                let s = self.cache.remove(&k).unwrap();
                self.cache.insert(Key { path: to.into(), mtime: e.mtime, page: k.page }, s);
            }
        }
        for k in self.infos.keys().filter(|k| k.path == from).cloned().collect::<Vec<_>>() {
            let r = self.infos.remove(&k).unwrap();
            self.infos.insert(Key { path: to.into(), mtime: e.mtime, page: k.page }, r);
        }
        let here = self.cur == Some(i);
        self.off.remove(&e.label);
        self.all[i] = e;
        self.relist();
        if here {
            self.title();
            self.reopen();
            self.schedule();
        } else if undo {
            self.want = Some(to.into());
        }
    }

    /// La foto sul disco ora è girata: si passa a quella senza che a schermo si noti.
    fn rotated(&mut self, path: &Path, turns: u8) {
        let Some(i) = self.all.iter().position(|e| e.path == path) else { return };
        let Some(e) = Entry::from_path(path) else {
            // Salvata e subito rinominata: col nome nuovo si rilegge già girata, senza girarla due volte.
            if self.cur == Some(i) {
                if let Some(s) = self.slot().filter(|s| matches!(*s.item, Item::Img { .. })) {
                    self.stale = Some((s.item.clone(), self.view, Instant::now() + Duration::from_secs(8)));
                }
                self.view.rot = (self.view.rot + 4 - turns) % 4;
            }
            self.cache.retain(|k, _| k.path != path);
            self.infos.retain(|k, _| k.path != path);
            return;
        };
        if self.cur == Some(i) && e.kind == Kind::Video {
            // Riaperto, il video è già girato di suo.
            self.view.rot = (self.view.rot + 4 - turns) % 4;
            self.all[i] = e;
            self.cache.retain(|k, _| k.path != path);
            self.schedule();
            if self.set.info_open {
                self.load_info();
            }
            return;
        }
        let old = self.all[i].mtime;
        self.cache.retain(|k, s| k.path != path || (self.cur == Some(i) && s.q != Quality::Thumb));
        if self.cur == Some(i) && e.mtime != old {
            if let Some(s) = self.slot().filter(|s| matches!(*s.item, Item::Img { .. })) {
                self.stale = Some((s.item.clone(), self.view, Instant::now() + Duration::from_secs(8)));
            }
            self.anim = None;
            self.view.rot = (self.view.rot + 4 - turns) % 4;
            self.all[i] = e;
            self.no_thumb = self.key();
            self.nav_at = Instant::now();
            self.cache.retain(|k, _| k.path != path);
            self.schedule();
            if self.set.info_open {
                self.load_info();
            }
        } else {
            self.all[i] = e;
        }
    }

    /// Cambia lingua subito: ciò che era già scritto nell'altra si rifà.
    pub fn relang(&mut self) {
        tx::set(self.set.lang);
        self.infos.clear();
        self.panel = None;
        self.held.clear();
        self.toast = None;
        if matches!(self.upd, Upd::Failed(_)) {
            self.upd = Upd::Idle;
        }
        self.cache.retain(|_, s| !matches!(*s.item, Item::Fail(_) | Item::Doc { .. }));
        self.schedule();
        if self.set.info_open {
            self.load_info();
        }
    }

    pub fn check_updates(&mut self, quiet: bool) {
        if matches!(self.upd, Upd::Checking | Upd::Downloading(_) | Upd::Installing) {
            return;
        }
        if !quiet {
            self.upd = Upd::Checking;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if quiet {
                std::thread::sleep(Duration::from_secs(3));
            }
            let u = match update::check() {
                Ok(Some(r)) => Upd::Available(r),
                Ok(None) if quiet => return,
                Ok(None) => Upd::Latest,
                Err(_) if quiet => return,
                Err(e) => Upd::Failed(e),
            };
            let _ = tx.send(Msg::Update(u));
            wake();
        });
    }

    pub fn install_update(&mut self, r: Release) {
        self.upd = Upd::Downloading(0.0);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let mut last = 0;
            let res = update::install(&r, |n| {
                let p = n * 100 / r.size.max(1);
                if p != last {
                    last = p;
                    let _ = tx.send(Msg::Update(Upd::Downloading(p as f32 / 100.0)));
                    wake();
                }
            });
            let _ = tx.send(Msg::Update(match res {
                Ok(()) => Upd::Installing,
                Err(e) => Upd::Failed(e),
            }));
            wake();
        });
    }

    /// Il dispositivo grafico è andato perso: si butta tutto ciò che vi risiedeva.
    pub fn rebuild(&mut self, g: Gfx) {
        self.g = g;
        self.cache.clear();
        self.app_icons.clear();
        self.stale = None;
        self.icon = decode::from_memory(include_bytes!("../assets/palantir.png"), None, Some(1)).ok().and_then(|i| self.g.upload(&i).ok());
        let started = self.started;
        self.stop();
        self.started = started;
        self.settle = Some(Instant::now());
        self.schedule();
    }

    #[cfg(feature = "testkit")]
    pub fn working(&self) -> bool {
        self.ops.busy() || self.scanning || self.turning.as_ref().is_some_and(|t| !crate::rotate::video(&t.1)) || self.refresh_at.is_some() || self.slot().is_none() && self.entry().is_some()
    }

    #[cfg(feature = "testkit")]
    pub fn describe(&self) -> String {
        let it = match self.slot().map(|s| (&*s.item, s.q)) {
            None => "in caricamento".into(),
            Some((Item::Img { w, h, fw, fh, pages, .. }, q)) => format!("img {w}x{h} di {fw}x{fh} pag {pages} {q:?}"),
            Some((Item::Doc { pages, .. }, _)) => format!("doc {} pagine", pages.len()),
            Some((Item::Text(t), _)) => format!("testo {} righe {}", t.lines.len(), t.encoding),
            Some((Item::Audio { title, artist, .. }, _)) => format!("audio {title:?} {artist:?}"),
            Some((Item::Fail(e), _)) => format!("ERRORE {e}"),
        };
        let m = self.media.as_ref().map(|m| format!(" | {} suono={} saltati={} {} pos {:.2}/{:.2} paused={} dims={:?}", m.name(), m.sound(), m.dropped(), if self.lightened() { "leggero" } else { "pieno" }, m.pos(), m.dur(), m.paused(), self.media_dims.get()));
        let ow = self.entry().and_then(|e| self.apps.get(&e.ext)).and_then(|a| a.as_ref()).map(|a| {
            let f = |v: &Vec<openwith::AppItem>| v.iter().map(|x| format!("{}{}", x.name, if x.icon.is_some() { "" } else { "(senza icona)" })).collect::<Vec<_>>().join(", ");
            format!(" | vedi [{}] modifica [{}]", f(&a.view), f(&a.edit))
        });
        format!(
            "{} | rot {} | avviso {:?} | {it}{}{} | {:?}/{} rotella {} volume {:.2} velocità {} info {} zoom {:.2} anim={} err={:?} labels={:?}",
            self.entry().map(|e| e.path.to_string_lossy().into_owned()).unwrap_or("-".into()),
            self.view.rot,
            self.toast.as_ref().map(|t| &t.0),
            m.unwrap_or_default(),
            ow.unwrap_or_default(),
            self.position().map(|p| p + 1),
            self.vis.len(),
            self.set.wheel_step,
            self.set.volume,
            self.rate,
            self.panel.as_ref().map_or(0, |p| p.1.len()),
            self.view.zoom,
            self.anim.as_ref().is_some_and(|a| a.bmp.is_some()),
            self.media_err.map(|e| e.s()),
            self.labels.iter().map(|l| format!("{}{}:{}", if self.off.contains(&l.name) { "-" } else { "" }, l.name, l.count)).collect::<Vec<_>>(),
        )
    }
}
