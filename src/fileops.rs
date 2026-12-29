//! Operazioni sui file: cestino e ripristino, rinomina e spostamento, foto ruotate.
//! Una alla volta, su un thread proprio: la finestra non aspetta mai il disco.
use crate::lang::{self as tx, Text};
use crate::util::{com_sta, create, take_pwstr, wake, wide};
use std::io::{Error, ErrorKind};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{implement, Ref, Result as Res, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_COPY_ALLOWED, MOVEFILE_WRITE_THROUGH};
use windows::Win32::UI::Shell::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Trash(PathBuf),
    /// Dal cestino (primo percorso) a dov'era (secondo).
    Restore(PathBuf, PathBuf),
    /// `to` è ciò che è stato scritto nel campo del percorso.
    Move { from: PathBuf, to: String },
    /// Quarti di giro in senso orario.
    Rotate { path: PathBuf, ext: String, turns: u8 },
}

pub struct Done {
    pub op: Op,
    /// Fatta per annullarne un'altra: non si annulla a sua volta.
    pub undo: bool,
    /// Il percorso nuovo del file (nel cestino, spostato, ripristinato o lo stesso).
    pub res: Result<PathBuf, Text>,
}

pub struct Ops {
    tx: Sender<(Op, bool)>,
    left: Arc<AtomicUsize>,
}

impl Ops {
    pub fn new(done: impl Fn(Done) + Send + 'static) -> Ops {
        let (tx, rx) = channel::<(Op, bool)>();
        let left = Arc::new(AtomicUsize::new(0));
        let l = left.clone();
        std::thread::spawn(move || {
            com_sta();
            for (op, undo) in rx {
                let res = run(&op);
                done(Done { op, undo, res });
                l.fetch_sub(1, Ordering::SeqCst);
                wake();
            }
        });
        Ops { tx, left }
    }

    pub fn send(&self, op: Op, undo: bool) {
        self.left.fetch_add(1, Ordering::SeqCst);
        if self.tx.send((op, undo)).is_err() {
            self.left.fetch_sub(1, Ordering::SeqCst);
        }
    }

    pub fn busy(&self) -> bool {
        self.left.load(Ordering::SeqCst) > 0
    }

    /// Prima di chiudere il programma: un file non va lasciato a metà.
    pub fn finish(&self) {
        while self.busy() {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn run(op: &Op) -> Result<PathBuf, Text> {
    match op {
        Op::Trash(p) => {
            wait_free(p)?;
            trash(p)
        }
        Op::Restore(bin, to) => restore(bin, to),
        Op::Move { from, to } => {
            let to = target(from, to)?;
            if to == *from {
                return Ok(to);
            }
            if !to.parent().is_some_and(Path::is_dir) {
                return Err(tx::E_NO_FOLDER);
            }
            wait_free(from)?;
            move_file(from, &to, tx::E_MOVE)?;
            Ok(to)
        }
        Op::Rotate { path, ext, turns } => {
            // Un video si modifica mentre è aperto: non serve che sia libero.
            if !crate::rotate::video(ext) {
                wait_free(path)?;
            }
            crate::rotate::rotate(path, ext, *turns).map(|_| path.clone())
        }
    }
}

/// Che cosa è andato storto, detto in modo utile; `other` se non è uno dei casi comuni.
pub fn explain(e: &Error, other: Text) -> Text {
    match e.raw_os_error().map(|c| WIN32_ERROR(c as u32)) {
        Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION | ERROR_USER_MAPPED_FILE) => tx::E_IN_USE,
        Some(ERROR_ACCESS_DENIED | ERROR_WRITE_PROTECT) => tx::E_DENIED,
        Some(ERROR_FILE_NOT_FOUND) => tx::E_GONE,
        Some(ERROR_PATH_NOT_FOUND | ERROR_BAD_NETPATH | ERROR_BAD_NET_NAME | ERROR_INVALID_DRIVE) => tx::E_NO_FOLDER,
        Some(ERROR_FILE_EXISTS | ERROR_ALREADY_EXISTS) => tx::E_EXISTS,
        Some(ERROR_INVALID_NAME) => tx::E_BAD_NAME,
        Some(ERROR_DISK_FULL | ERROR_HANDLE_DISK_FULL) => tx::E_FULL,
        _ => other,
    }
}

/// Video, PDF e anteprime impiegano un istante a lasciare il file: si aspetta, ma non per sempre.
fn wait_free(p: &Path) -> Result<(), Text> {
    const DELETE: u32 = 0x0001_0000;
    let t = Instant::now();
    loop {
        // Condivisione completa: si chiede solo se qualcuno impedisce di spostarlo.
        match std::fs::OpenOptions::new().access_mode(DELETE).share_mode(7).open(p) {
            Ok(_) => return Ok(()),
            Err(e) if explain(&e, tx::E_MOVE) != tx::E_IN_USE => {
                return match e.kind() {
                    ErrorKind::NotFound => Err(tx::E_GONE),
                    // Il permesso vero lo dirà l'operazione.
                    _ => Ok(()),
                };
            }
            Err(_) if t.elapsed() > Duration::from_secs(4) => return Err(tx::E_IN_USE),
            Err(_) => std::thread::sleep(Duration::from_millis(40)),
        }
    }
}

/// Sposta senza mai sostituire un file che c'è già.
fn move_file(from: &Path, to: &Path, other: Text) -> Result<(), Text> {
    let (a, b) = (wide(&from.to_string_lossy()), wide(&to.to_string_lossy()));
    unsafe { MoveFileExW(PCWSTR(a.as_ptr()), PCWSTR(b.as_ptr()), MOVEFILE_COPY_ALLOWED | MOVEFILE_WRITE_THROUGH) }
        .map_err(|e| explain(&Error::from_raw_os_error(e.code().0 & 0xffff), other))
}

/// Dal testo scritto dall'utente al percorso nuovo: vale anche solo un nome, o solo una cartella.
pub fn target(from: &Path, typed: &str) -> Result<PathBuf, Text> {
    let t = typed.trim().trim_matches('"').trim().replace('/', "\\");
    if t.is_empty() {
        return Err(tx::E_NO_NAME);
    }
    let dir = from.parent().unwrap_or(Path::new(""));
    let old = from.file_name().unwrap_or_default();
    // I due punti sono ammessi solo dopo la lettera del disco.
    let rest = match t.as_bytes() {
        [d, b':', b'\\', ..] if d.is_ascii_alphabetic() => &t[3..],
        _ => &t,
    };
    if rest.contains(['<', '>', ':', '"', '|', '?', '*']) || rest.chars().any(|c| c.is_control()) {
        return Err(tx::E_BAD_NAME);
    }
    let p = std::path::absolute(dir.join(&t)).map_err(|_| tx::E_MOVE)?;
    if p != from && (t.ends_with('\\') || matches!(p.components().next_back(), Some(Component::RootDir)) || p.is_dir()) {
        return Ok(p.join(old));
    }
    let name = p.file_name().ok_or(tx::E_NO_NAME)?.to_string_lossy().into_owned();
    Ok(p.with_file_name(with_ext(&name, &old.to_string_lossy())))
}

/// Se l'estensione è stata tolta per sbaglio, torna quella di prima: senza, il file non si aprirebbe più.
fn with_ext(new: &str, old: &str) -> String {
    let has = |s: &str| s.rfind('.').is_some_and(|i| i > 0 && i + 1 < s.len() && !s[i + 1..].contains(' ') && !s[i + 1..].chars().all(|c| c.is_ascii_digit()));
    match old.rfind('.') {
        Some(i) if i > 0 && !has(new) => format!("{}{}", new.trim_end_matches('.'), &old[i..]),
        _ => new.into(),
    }
}

// ---------------------------------------------------------------- cestino

/// Segue l'eliminazione: la ferma se il cestino non c'è, e annota dove finisce il file.
#[implement(IFileOperationProgressSink)]
struct Sink(Arc<Mutex<(bool, Option<PathBuf>)>>);

impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn PreDeleteItem(&self, flags: u32, _: Ref<IShellItem>) -> Res<()> {
        // Senza questo segno il file verrebbe distrutto davvero.
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            self.0.lock().unwrap().0 = true;
            return Err(E_ABORT.into());
        }
        Ok(())
    }
    fn PostDeleteItem(&self, _: u32, _: Ref<IShellItem>, hr: windows::core::HRESULT, new: Ref<IShellItem>) -> Res<()> {
        if let (true, Some(i)) = (hr.is_ok(), new.as_ref()) {
            let p = unsafe { i.GetDisplayName(SIGDN_FILESYSPATH).map(|p| take_pwstr(p)) };
            self.0.lock().unwrap().1 = p.ok().map(PathBuf::from);
        }
        Ok(())
    }
    fn StartOperations(&self) -> Res<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: windows::core::HRESULT) -> Res<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Res<()> {
        Ok(())
    }
    fn PostRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: windows::core::HRESULT, _: Ref<IShellItem>) -> Res<()> {
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Res<()> {
        Ok(())
    }
    fn PostMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: windows::core::HRESULT, _: Ref<IShellItem>) -> Res<()> {
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Res<()> {
        Ok(())
    }
    fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, _: windows::core::HRESULT, _: Ref<IShellItem>) -> Res<()> {
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Res<()> {
        Ok(())
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, _: windows::core::HRESULT, _: Ref<IShellItem>) -> Res<()> {
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Res<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Res<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Res<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Res<()> {
        Ok(())
    }
}

/// Mette il file nel cestino e dice dove si trova lì dentro.
fn trash(p: &Path) -> Result<PathBuf, Text> {
    let out = Arc::new(Mutex::new((false, None)));
    let go = || -> Res<()> {
        unsafe {
            let op: IFileOperation = create(&FileOperation)?;
            op.SetOperationFlags(FOF_NO_UI | FOFX_ADDUNDORECORD | FOFX_RECYCLEONDELETE | FOFX_EARLYFAILURE)?;
            let w = wide(&p.to_string_lossy());
            let it: IShellItem = SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None)?;
            let sink: IFileOperationProgressSink = Sink(out.clone()).into();
            op.DeleteItem(&it, &sink)?;
            op.PerformOperations()?;
            if op.GetAnyOperationsAborted()?.as_bool() {
                return Err(E_ABORT.into());
            }
            Ok(())
        }
    };
    let r = go();
    let (no_bin, at) = std::mem::take(&mut *out.lock().unwrap());
    if no_bin {
        return Err(tx::E_NO_BIN);
    }
    if p.exists() {
        return Err(if r.is_err_and(|e| e.code() == E_ACCESSDENIED) { tx::E_DENIED } else { tx::E_TRASH });
    }
    // Eliminato, ma senza sapere dove: "ripristina" non potrà trovarlo.
    Ok(at.unwrap_or_default())
}

/// Riporta il file dov'era. Nel cestino ogni file "$R…" ha accanto un "$I…" con i suoi dati.
fn restore(bin: &Path, to: &Path) -> Result<PathBuf, Text> {
    if bin.as_os_str().is_empty() || !bin.exists() {
        return Err(tx::E_BIN_EMPTIED);
    }
    if let Some(d) = to.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    move_file(bin, to, tx::E_MOVE)?;
    if let Some(n) = bin.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("$R")) {
        let _ = std::fs::remove_file(bin.with_file_name(format!("$I{n}")));
    }
    let d = bin.parent().map(|d| wide(&d.to_string_lossy())).unwrap_or(vec![0]);
    unsafe { SHChangeNotify(SHCNE_UPDATEDIR, SHCNF_PATHW, Some(d.as_ptr() as _), None) };
    Ok(to.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_paths() {
        let f = Path::new(r"C:\Foto non esiste\mare.JPG");
        let t = |s: &str| target(f, s).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(t("lago").unwrap(), r"C:\Foto non esiste\lago.JPG");
        assert_eq!(t("lago.png").unwrap(), r"C:\Foto non esiste\lago.png");
        assert_eq!(t("estate 12.5").unwrap(), r"C:\Foto non esiste\estate 12.5.JPG");
        assert_eq!(t(r#" "D:\Altro\lago.jpg" "#).unwrap(), r"D:\Altro\lago.jpg");
        assert_eq!(t(r"D:\Altro\").unwrap(), r"D:\Altro\mare.JPG");
        assert_eq!(t("D:/Altro/x.jpg").unwrap(), r"D:\Altro\x.jpg");
        assert_eq!(t(r"..\su.jpg").unwrap(), r"C:\su.jpg");
        assert_eq!(t(r"C:\Foto non esiste\mare.JPG").unwrap(), f.to_string_lossy());
        for bad in ["a:b.jpg", "a?.jpg", r"C:\x\a|b.jpg", "C:x.jpg"] {
            assert_eq!(t(bad), Err(tx::E_BAD_NAME), "{bad}");
        }
        assert_eq!(t("  "), Err(tx::E_NO_NAME));
        assert_eq!(with_ext(".gitignore", "nota.txt"), ".gitignore.txt");
        assert_eq!(with_ext("LICENZA", "LICENSE"), "LICENZA");
    }

    #[test]
    fn move_never_overwrites() {
        let d = std::env::temp_dir().join(format!("palantir-sposta-{}", std::process::id()));
        std::fs::create_dir_all(d.join("altra")).unwrap();
        let (a, b) = (d.join("a.txt"), d.join("b.txt"));
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        let go = |from: &Path, to: &str| run(&Op::Move { from: from.into(), to: to.into() });
        assert_eq!(go(&a, "b"), Err(tx::E_EXISTS));
        assert_eq!(std::fs::read(&b).unwrap(), b"b");
        assert_eq!(go(&a, r"manca\a.txt"), Err(tx::E_NO_FOLDER));
        assert_eq!(go(&a, "altra").unwrap(), d.join("altra").join("a.txt"));
        assert_eq!(go(&a, "c"), Err(tx::E_GONE));
        // Cambiare solo le maiuscole è un nome nuovo a tutti gli effetti.
        assert_eq!(go(&b, "B.txt").unwrap(), d.join("B.txt"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn trash_and_back() {
        com_sta();
        let d = std::env::temp_dir().join(format!("palantir-cestino-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("da buttare.txt");
        std::fs::write(&p, "ciao").unwrap();
        let bin = run(&Op::Trash(p.clone())).unwrap_or_else(|e| panic!("{}", &*e));
        assert!(!p.exists() && bin.exists(), "{bin:?}");
        // Se nel frattempo il posto è occupato, non si sovrascrive nulla.
        std::fs::write(&p, "nuovo").unwrap();
        assert_eq!(run(&Op::Restore(bin.clone(), p.clone())), Err(tx::E_EXISTS));
        std::fs::remove_file(&p).unwrap();
        run(&Op::Restore(bin.clone(), p.clone())).unwrap_or_else(|e| panic!("{}", &*e));
        assert_eq!(std::fs::read(&p).unwrap(), b"ciao");
        assert_eq!(run(&Op::Restore(bin, p)), Err(tx::E_BIN_EMPTIED));
        std::fs::remove_dir_all(&d).unwrap();
    }
}
