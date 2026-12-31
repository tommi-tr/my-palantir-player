//! Menu "Apri con": programmi registrati per il tipo di file, più gli editor installati.
use crate::decode::{item_image, shell_image};
use crate::formats::Kind;
use crate::image_data::ImageData;
use crate::lang as tx;
use crate::util::{com_sta, create, take_pwstr, wide};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use windows::core::{Interface, Result, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_Link_TargetParsingPath};
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

#[derive(Clone, Debug)]
pub enum Launch {
    /// Programma registrato per l'estensione che non è né un eseguibile né un'app dello Store.
    Handler { ext: String, name: String },
    Exe(PathBuf),
    /// App dello Store.
    Package(String),
}

#[derive(Clone, Debug)]
pub struct AppItem {
    pub name: String,
    pub icon: Option<ImageData>,
    pub launch: Launch,
}

#[derive(Clone, Default, Debug)]
pub struct Apps {
    pub view: Vec<AppItem>,
    pub edit: Vec<AppItem>,
}

// Programmi di modifica noti, riconosciuti dal nome mostrato o da quello dell'eseguibile.
const IMAGE: &[&str] = &[
    "photoshop", "gimp", "paint", "mspaint", "paintdotnet", "krita", "affinity", "illustrator", "lightroom", "inkscape", "coreldraw", "corel", "darktable", "rawtherapee",
    "capture one", "luminar", "topaz", "artcraft", "canva", "figma", "clip studio", "aseprite", "photoscape", "photodirector", "photopad", "medibang",
    "firealpaca", "sketchbook", "camera raw", "dxo", "on1", "designer", "snagit", "pixelitor", "blender", "indesign", "pixlr", "polarr", "fotor",
    "strumento di cattura", "snipping", "upscayl", "comfyui", "photofiltre", "sai2", "artweaver",
];
const VIDEO: &[&str] = &[
    "canva", "snagit", "premiere", "after effects", "resolve", "vegas", "capcut", "clipchamp", "shotcut", "kdenlive", "openshot", "filmora", "avidemux", "camtasia",
    "handbrake", "lightworks", "losslesscut", "artcraft", "media encoder", "powerdirector", "videopad", "hitfilm", "olive", "blender", "topaz", "movavi", "edius", "avid",
];
const AUDIO: &[&str] = &[
    "audacity", "audition", "reaper", "fl studio", "ableton", "ocenaudio", "cubase", "wavelab", "mp3tag", "wavosaur", "studio one", "bandlab", "sound forge",
    "wavepad", "lmms", "ardour", "izotope", "goldwave", "tenacity",
];
const PDF: &[&str] = &[
    "acrobat", "foxit", "pdf-xchange", "nitro", "pdfsam", "sejda", "pdfelement", "pdf24", "libreoffice draw", "illustrator", "affinity",
    "artcraft", "word", "inkscape", "photoshop", "indesign", "xodo", "pdfgear", "canva", "master pdf", "soda pdf", "icecream",
];
const OFFICE: &[&str] = &[
    "winword", "powerpnt", "soffice", "word", "excel", "powerpoint", "libreoffice", "openoffice", "wps", "onlyoffice", "writer", "calc", "impress", "softmaker", "planmaker", "textmaker", "visio",
];
const TEXT: &[&str] = &[
    "notepad", "blocco note", "visual studio", "sublime", "vim", "wordpad", "word", "cursor", "zed", "emacs", "ultraedit", "editplus", "textpad",
    "intellij", "pycharm", "webstorm", "rider", "brackets", "atom", "geany", "typora", "obsidian", "libreoffice writer", "code",
];
// Programmi che mostrano soltanto.
const BROWSER: &[&str] = &["chrome", "firefox", "edge", "msedge", "brave", "opera", "vivaldi", "chromium", "arc", "zen"];
const VIEW_IMAGE: &[&str] = &[
    "foto", "photos", "irfanview", "xnview", "faststone", "honeyview", "imageglass", "nomacs", "jpegview", "acdsee", "qview", "bridge",
    "visualizzatore foto", "windows photo", "picasa", "digikam",
];
const VIEW_VIDEO: &[&str] = &[
    "vlc", "mpc", "media player", "lettore multimediale", "wmplayer", "film e tv", "movies & tv", "potplayer", "kmplayer", "mpv", "smplayer", "gom",
    "kodi", "plex", "5kplayer", "quicktime", "foto", "photos",
];
const VIEW_AUDIO: &[&str] = &[
    "vlc", "mpc", "media player", "lettore multimediale", "wmplayer", "foobar", "winamp", "aimp", "musicbee", "itunes", "apple music", "spotify",
    "groove", "mediamonkey", "potplayer", "mpv", "smplayer", "quicktime",
];
const VIEW_PDF: &[&str] = &["sumatra", "okular", "evince", "adobe reader", "calibre", "drawboard"];

const NOISE: &[&str] = &["uninstall", "disinstalla", "help", "guida", "readme", "leggimi", "website", "sito web", "manual", "viewer", "updater", "release notes", "documentation"];

fn known(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Image => IMAGE,
        Kind::Video => VIDEO,
        Kind::Audio => AUDIO,
        Kind::Pdf => PDF,
        Kind::Office | Kind::Handler => OFFICE,
        _ => TEXT,
    }
}

fn viewers(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Image => VIEW_IMAGE,
        Kind::Video => VIEW_VIDEO,
        Kind::Audio => VIEW_AUDIO,
        Kind::Pdf => VIEW_PDF,
        _ => &[],
    }
}

fn stem(exe: &str) -> String {
    Path::new(exe).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

/// Ha senso proporre questo programma per questo tipo di file? Windows elenca anche quelli aperti
/// una volta per sbaglio (un video con Word): se si sa che servono ad altro, si scartano.
fn fits(name: &str, exe: &str, kind: Kind, recommended: bool) -> bool {
    let s = stem(exe);
    let is = |l: &[&str]| matches(name, l) || matches(&s, l);
    if is(known(kind)) || is(viewers(kind)) || (is(BROWSER) && !matches!(kind, Kind::Office | Kind::Handler)) {
        return true;
    }
    let other = [IMAGE, VIDEO, AUDIO, PDF, OFFICE, TEXT, BROWSER, VIEW_IMAGE, VIEW_VIDEO, VIEW_AUDIO, VIEW_PDF].iter().any(|l| is(l));
    recommended && !other
}

/// Il termine deve comparire a inizio parola ("word" non deve trovare "password").
/// Cerca le parole a inizio parola. Quelle corte devono finire lì: "photos" non è "Photoshop".
fn matches(name: &str, list: &[&str]) -> bool {
    let n = name.to_lowercase();
    list.iter().any(|k| {
        n.match_indices(k).any(|(i, _)| {
            let start = !n[..i].chars().next_back().is_some_and(char::is_alphanumeric);
            start && (k.len() > 6 || !n[i + k.len()..].starts_with(char::is_alphabetic))
        })
    })
}

pub fn is_editor(name: &str, exe: &str, kind: Kind) -> bool {
    matches(name, known(kind)) || matches(&stem(exe), known(kind))
}

struct Installed {
    name: String,
    id: String,
    target: Option<PathBuf>,
}

/// Tutte le app del menu Start, classiche e dello Store.
fn installed() -> &'static [Installed] {
    static ALL: OnceLock<Vec<Installed>> = OnceLock::new();
    ALL.get_or_init(|| unsafe {
        let mut v = vec![];
        let go = |v: &mut Vec<Installed>| -> Result<()> {
            let f: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
            let e: IEnumShellItems = f.BindToHandler(None, &BHID_EnumItems)?;
            loop {
                let mut it = [None];
                let mut n = 0;
                e.Next(&mut it, Some(&mut n))?;
                let Some(i) = it[0].take() else { return Ok(()) };
                let name = i.GetDisplayName(SIGDN_NORMALDISPLAY).map(|p| take_pwstr(p)).unwrap_or_default();
                if name.is_empty() || matches(&name, NOISE) {
                    continue;
                }
                let Ok(i2) = i.cast::<IShellItem2>() else { continue };
                let id = i2.GetString(&PKEY_AppUserModel_ID).map(|p| take_pwstr(p)).unwrap_or_default();
                let target = i2.GetString(&PKEY_Link_TargetParsingPath).ok().map(|p| PathBuf::from(take_pwstr(p)));
                v.push(Installed { name, id, target });
            }
        };
        let _ = go(&mut v);
        v
    })
}

fn icon_for(exe: &str, loc: &str) -> Option<ImageData> {
    if loc.starts_with('@') {
        let mut b = [0u16; 1024];
        unsafe { SHLoadIndirectString(PCWSTR(wide(loc).as_ptr()), &mut b, None).ok()? };
        let n = b.iter().position(|c| *c == 0)?;
        return crate::decode::from_file_page(Path::new(&String::from_utf16_lossy(&b[..n])), 0, Some((64, 64))).ok();
    }
    shell_image(Path::new(if Path::new(exe).is_file() { exe } else { loc }), 32, false).ok()
}

unsafe fn handlers(ext: &str, which: ASSOC_FILTER) -> Result<Vec<IAssocHandler>> {
    let e = SHAssocEnumHandlers(PCWSTR(wide(&format!(".{ext}")).as_ptr()), which)?;
    let mut v = vec![];
    loop {
        let mut h = [None];
        if e.Next(&mut h, None).is_err() {
            break;
        }
        match h[0].take() {
            Some(h) => v.push(h),
            None => break,
        }
    }
    Ok(v)
}

/// Il modo più diretto di aprire un programma. Passando dalle associazioni di Windows, la sua finestra
/// "Come vuoi aprire questo file?" può comparire anche a scelta già fatta.
fn direct(ext: &str, exe: &str, name: &str) -> Launch {
    let p = Path::new(exe);
    // Le app dello Store si avviano con la loro identità, non dal file che le contiene.
    let store = exe.to_lowercase().contains("\\windowsapps\\");
    if !store && p.is_absolute() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) && p.is_file() {
        return Launch::Exe(p.into());
    }
    if exe.contains('!') {
        return Launch::Package(exe.into());
    }
    match installed().iter().find(|a| a.id.contains('!') && a.name.eq_ignore_ascii_case(name)) {
        Some(a) => Launch::Package(a.id.clone()),
        None => Launch::Handler { ext: ext.into(), name: exe.into() },
    }
}

/// Da chiamare su un thread proprio: la prima volta può richiedere qualche decimo di secondo.
pub fn list(ext: &str, kind: Kind) -> Apps {
    com_sta();
    let me = std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase())).unwrap_or_default();
    let mut out = Apps::default();
    let mut seen = HashSet::new();
    unsafe {
        let name_of = |h: &IAssocHandler| h.GetName().map(|p| take_pwstr(p)).unwrap_or_default();
        let good: HashSet<String> = handlers(ext, ASSOC_FILTER_RECOMMENDED).unwrap_or_default().iter().map(name_of).collect();
        for h in handlers(ext, ASSOC_FILTER_NONE).unwrap_or_default() {
            let exe = name_of(&h);
            let name = h.GetUIName().map(|p| take_pwstr(p)).unwrap_or_default();
            if name.is_empty() || exe.to_lowercase().ends_with(&me) || !fits(&name, &exe, kind, good.contains(&exe)) || !seen.insert(name.to_lowercase()) {
                continue;
            }
            seen.insert(exe.to_lowercase());
            let (mut loc, mut idx) = (PWSTR::null(), 0);
            let _ = h.GetIconLocation(&mut loc, &mut idx);
            let icon = icon_for(&exe, &take_pwstr(loc));
            let item = AppItem { icon, launch: direct(ext, &exe, &name), name };
            if is_editor(&item.name, &exe, kind) { &mut out.edit } else { &mut out.view }.push(item);
        }
        for a in installed() {
            let edit = matches(&a.name, known(kind));
            if !(edit || matches(&a.name, viewers(kind))) || seen.contains(&a.name.to_lowercase()) {
                continue;
            }
            let launch = match &a.target {
                Some(t) if t.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) => {
                    if !seen.insert(t.to_string_lossy().to_lowercase()) {
                        continue;
                    }
                    Launch::Exe(t.clone())
                }
                Some(_) => continue,
                None if a.id.contains('!') => Launch::Package(a.id.clone()),
                None => continue,
            };
            seen.insert(a.name.to_lowercase());
            let icon = SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(PCWSTR(wide(&format!("shell:AppsFolder\\{}", a.id)).as_ptr()), None)
                .and_then(|f| item_image(&f, 32, SIIGBF_ICONONLY))
                .ok();
            if edit { &mut out.edit } else { &mut out.view }.push(AppItem { name: a.name.clone(), icon, launch });
        }
    }
    for v in [&mut out.view, &mut out.edit] {
        v.sort_by_key(|a| a.name.to_lowercase());
    }
    out
}

/// Testo di un valore del registro; `value` vuoto è quello predefinito.
fn reg_text(root: HKEY, key: &str, value: &str) -> Option<String> {
    let mut b = [0u16; 512];
    let mut n = std::mem::size_of_val(&b) as u32;
    unsafe {
        RegGetValueW(root, PCWSTR(wide(key).as_ptr()), PCWSTR(wide(value).as_ptr()), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)).ok().ok()?;
    }
    let len = b.iter().position(|c| *c == 0).unwrap_or(b.len());
    Some(String::from_utf16_lossy(&b[..len]))
}

/// I nomi dei valori di una chiave.
fn reg_names(root: HKEY, key: &str) -> Vec<String> {
    let mut v = vec![];
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(root, PCWSTR(wide(key).as_ptr()), None, KEY_READ, &mut k).is_err() {
            return v;
        }
        for i in 0.. {
            let mut b = [0u16; 256];
            let mut n = b.len() as u32;
            if RegEnumValueW(k, i, Some(PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None).is_err() {
                break;
            }
            v.push(String::from_utf16_lossy(&b[..n as usize]));
        }
        let _ = RegCloseKey(k);
    }
    v
}

/// Il tipo (ProgID) con cui un'app dello Store si è registrata per questa estensione. Prima quello
/// scelto dall'utente per il doppio clic, se è suo.
pub fn store_class(ext: &str, id: &str) -> Option<String> {
    let user = format!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\FileExts\\.{ext}");
    reg_text(HKEY_CURRENT_USER, &format!("{user}\\UserChoice"), "ProgId")
        .into_iter()
        .chain(reg_names(HKEY_CLASSES_ROOT, &format!(".{ext}\\OpenWithProgids")))
        .chain(reg_names(HKEY_CURRENT_USER, &format!("{user}\\OpenWithProgids")))
        .find(|c| reg_text(HKEY_CLASSES_ROOT, &format!("{c}\\Application"), "AppUserModelID").is_some_and(|a| a.eq_ignore_ascii_case(id)))
}

/// Apre il file come un doppio clic su un file di quel tipo.
unsafe fn open_as(file: PCWSTR, class: &str) -> Result<()> {
    let class = wide(class);
    let mut i = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_CLASSNAME | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpFile: file,
        lpClass: PCWSTR(class.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    ShellExecuteExW(&mut i)
}

/// Dice se il programma si è avviato.
pub fn launch(l: &Launch, file: &Path) -> bool {
    com_sta();
    let p = wide(&file.to_string_lossy());
    let r: Result<()> = (|| unsafe {
        match l {
            Launch::Handler { ext, name } => {
                let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(p.as_ptr()), None)?;
                let data: IDataObject = item.BindToHandler(None, &BHID_DataObject)?;
                for h in handlers(ext, ASSOC_FILTER_NONE)? {
                    if h.GetName().map(|p| take_pwstr(p)).is_ok_and(|n| n == *name) {
                        return h.Invoke(&data);
                    }
                }
                Err(E_FAIL.into())
            }
            Launch::Exe(e) => {
                let args = wide(&format!("\"{}\"", file.display()));
                let dir = file.parent().map(|d| wide(&d.to_string_lossy())).unwrap_or(vec![0]);
                let h = ShellExecuteW(None, None, PCWSTR(wide(&e.to_string_lossy()).as_ptr()), PCWSTR(args.as_ptr()), PCWSTR(dir.as_ptr()), SW_SHOWNORMAL);
                if h.0 as usize > 32 { Ok(()) } else { Err(windows::core::Error::from_thread()) }
            }
            Launch::Package(id) => {
                let ext = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                // La via del doppio clic è quella che consegna il file a tutte le app. L'attivazione
                // diretta con Foto può fallire, e Foto si apriva sulle raccolte senza l'immagine.
                let class = store_class(&ext, id);
                if let Some(c) = &class {
                    if open_as(PCWSTR(p.as_ptr()), c).is_ok() {
                        return Ok(());
                    }
                }
                let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(p.as_ptr()), None)?;
                let arr: IShellItemArray = SHCreateShellItemArrayFromShellItem(&item)?;
                let m: IApplicationActivationManager = CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_ALL)?;
                let wid = wide(id);
                let sent = m.ActivateForFile(PCWSTR(wid.as_ptr()), &arr, PCWSTR::null()).map(|_| ());
                let Err(e) = sent else { return Ok(()) };
                // L'indirizzo con cui Microsoft documenta l'apertura di un'immagine in Foto.
                if id.starts_with("Microsoft.Windows.Photos_") {
                    let uri = wide(&format!("ms-photos:viewer?fileName={}", file.display()));
                    let h = ShellExecuteW(None, None, PCWSTR(uri.as_ptr()), None, None, SW_SHOWNORMAL);
                    return if h.0 as usize > 32 { Ok(()) } else { Err(e) };
                }
                // Un'app che dichiara il formato e non riceve il file è un errore, non si apre vuota.
                if class.is_some() {
                    return Err(e);
                }
                m.ActivateApplication(PCWSTR(wid.as_ptr()), PCWSTR::null(), AO_NONE).map(|_| ())
            }
        }
    })();
    r.is_ok()
}

/// Finestra standard di Windows "Scegli un'app".
pub fn dialog(owner: HWND, file: &Path) {
    let p = wide(&file.to_string_lossy());
    let i = OPENASINFO { pcszFile: PCWSTR(p.as_ptr()), pcszClass: PCWSTR::null(), oaifInFlags: OAIF_EXEC | OAIF_HIDE_REGISTRATION };
    unsafe {
        let _ = SHOpenWithDialog(Some(owner), &i);
    }
}

pub fn reveal(file: &Path) {
    let p = wide(&file.to_string_lossy());
    std::thread::spawn(move || unsafe {
        com_sta();
        let id = ILCreateFromPathW(PCWSTR(p.as_ptr()));
        if !id.is_null() {
            let _ = SHOpenFolderAndSelectItems(id, None, 0);
            ILFree(Some(id));
        }
    });
}

pub fn open_uri(uri: &str) {
    let u = wide(uri);
    unsafe {
        ShellExecuteW(None, None, PCWSTR(u.as_ptr()), None, None, SW_SHOWNORMAL);
    }
}

pub fn pick_file(owner: HWND) -> Option<PathBuf> {
    unsafe {
        let d: IFileOpenDialog = create(&FileOpenDialog).ok()?;
        let f = wide(&crate::formats::open_filter());
        let (all, any) = (wide(&tx::FILTER_ALL), wide(&tx::FILTER_ANY));
        let spec = [
            Common::COMDLG_FILTERSPEC { pszName: PCWSTR(all.as_ptr()), pszSpec: PCWSTR(f.as_ptr()) },
            Common::COMDLG_FILTERSPEC { pszName: PCWSTR(any.as_ptr()), pszSpec: windows::core::w!("*.*") },
        ];
        let _ = d.SetFileTypes(&spec);
        d.Show(Some(owner)).ok()?;
        Some(PathBuf::from(take_pwstr(d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editors() {
        assert!(is_editor("Adobe Photoshop 2026", "C:\\x\\Photoshop.exe", Kind::Image));
        assert!(is_editor("Paint", "", Kind::Image));
        assert!(is_editor("ArtCraft", "artcraft.exe", Kind::Pdf));
        assert!(!is_editor("Foto", "Photos.exe", Kind::Image));
        assert!(!is_editor("1Password", "1Password.exe", Kind::Office));
        assert!(!is_editor("Google Chrome", "chrome.exe", Kind::Pdf));
        assert!(!is_editor("Paint", "mspaint.exe", Kind::Video));
    }
    #[test]
    fn opens_programs_directly() {
        let me = std::env::current_exe().unwrap();
        assert!(matches!(direct("jpg", &me.to_string_lossy(), "Prova"), Launch::Exe(p) if p == me));
        assert!(matches!(direct("jpg", "Microsoft.Paint_8wekyb3d8bbwe!App", "Paint"), Launch::Package(_)));
        assert!(matches!(direct("jpg", "C:\\manca\\x.dll", "Programma mai visto"), Launch::Handler { .. }));
    }
    #[test]
    fn only_fitting_programs() {
        let f = |n, e, k| fits(n, e, k, true);
        for n in ["Word", "Excel", "Blocco note", "Paint", "Adobe Photoshop 2026", "Microsoft Visual Studio Version Selector"] {
            assert!(!f(n, "", Kind::Video), "{n}");
        }
        for n in ["CapCut", "VLC media player", "Adobe Premiere Pro 2026", "Lettore multimediale", "Google Chrome", "Programma mai visto"] {
            assert!(f(n, "", Kind::Video), "{n}");
        }
        assert!(f("Adobe Photoshop 2026", "", Kind::Image) && f("GIMP 3", "", Kind::Image) && f("ArtCraft", "", Kind::Image));
        assert!(!f("Word", "WINWORD.EXE", Kind::Image) && f("Word", "WINWORD.EXE", Kind::Office) && !f("VLC", "", Kind::Image));
        assert!(!f("Adobe Premiere Pro 2026", "", Kind::Pdf));
        assert!(!fits("Programma mai visto", "", Kind::Video, false));
    }
}
