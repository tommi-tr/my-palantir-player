//! Aggiornamenti dalle Release di GitHub.
use crate::util::wide;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use windows::core::{w, Error, Result, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO: &str = "tommi-tr/my-palantir-player";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

struct Handle(*mut std::ffi::c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}
fn chk(h: *mut std::ffi::c_void) -> Result<Handle> {
    if h.is_null() { Err(Error::from_thread()) } else { Ok(Handle(h)) }
}

/// GET via HTTPS (segue i reindirizzamenti, usa il proxy di Windows).
fn get(url: &str, max: usize, mut progress: impl FnMut(u64)) -> std::result::Result<Vec<u8>, String> {
    let rest = url.strip_prefix("https://").ok_or("indirizzo non sicuro")?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, path) = (wide(host), wide(&format!("/{path}")));
    let mut go = || -> Result<(u32, Vec<u8>)> {
        unsafe {
            let s = chk(WinHttpOpen(w!("Palantir"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
            let _ = WinHttpSetTimeouts(s.0, 10_000, 10_000, 15_000, 30_000);
            let c = chk(WinHttpConnect(s.0, PCWSTR(host.as_ptr()), 443, 0))?;
            let r = chk(WinHttpOpenRequest(c.0, w!("GET"), PCWSTR(path.as_ptr()), None, None, std::ptr::null(), WINHTTP_FLAG_SECURE))?;
            WinHttpSendRequest(r.0, None, None, 0, 0, 0)?;
            WinHttpReceiveResponse(r.0, std::ptr::null_mut())?;
            let (mut code, mut n) = (0u32, 4u32);
            WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, None, Some(&mut code as *mut _ as _), &mut n, std::ptr::null_mut())?;
            let mut out = vec![];
            let mut b = vec![0u8; 1 << 16];
            loop {
                let mut n = 0;
                WinHttpReadData(r.0, b.as_mut_ptr() as _, b.len() as u32, &mut n)?;
                if n == 0 || out.len() > max {
                    return Ok((code, out));
                }
                out.extend_from_slice(&b[..n as usize]);
                progress(out.len() as u64);
            }
        }
    };
    match go() {
        Ok((200, b)) if b.len() <= max => Ok(b),
        Ok((404, _)) => Err("404".into()),
        Ok((c, _)) => Err(format!("GitHub ha risposto con errore {c}.")),
        Err(e) => Err(format!("Connessione non riuscita. {}", e.message())),
    }
}

fn parse(v: &str) -> Vec<u32> {
    v.trim_start_matches('v').split(['-', '+']).next().unwrap_or("").split('.').map(|x| x.parse().unwrap_or(0)).collect()
}

fn newer(a: &str, b: &str) -> bool {
    // A parità di numeri, una versione definitiva supera quella di sviluppo.
    parse(a) > parse(b) || (parse(a) == parse(b) && b.contains('-') && !a.contains('-'))
}

fn read_release(json: &[u8]) -> Option<Release> {
    let j: serde_json::Value = serde_json::from_slice(json).ok()?;
    let a = j["assets"].as_array()?.iter().find(|a| a["name"].as_str().is_some_and(|n| n.ends_with("Setup.exe")))?;
    let url = a["browser_download_url"].as_str()?;
    // Si scarica solo dal repository ufficiale.
    url.starts_with(&format!("https://github.com/{REPO}/")).then_some(())?;
    Some(Release {
        version: j["tag_name"].as_str()?.trim_start_matches('v').into(),
        url: url.into(),
        size: a["size"].as_u64().unwrap_or(0),
        sha256: a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).unwrap_or("").to_lowercase(),
    })
}

/// None = siamo già all'ultima versione.
pub fn check() -> std::result::Result<Option<Release>, String> {
    let b = match get(&format!("https://api.github.com/repos/{REPO}/releases/latest"), 8 << 20, |_| {}) {
        Err(e) if e == "404" => return Ok(None),
        r => r?,
    };
    let r = read_release(&b).ok_or("Risposta di GitHub non comprensibile.")?;
    #[cfg(feature = "testkit")]
    if let Ok(v) = std::env::var("PALANTIR_FINGI") {
        return Ok(newer(&r.version, &v).then_some(r));
    }
    Ok(newer(&r.version, VERSION).then_some(r))
}

/// Scarica l'installer, ne controlla l'impronta e lo avvia. Dopo, il programma deve chiudersi.
pub fn install(r: &Release, progress: impl FnMut(u64)) -> std::result::Result<(), String> {
    if r.sha256.len() != 64 {
        return Err("La versione pubblicata non ha un'impronta di controllo.".into());
    }
    let b = get(&r.url, 600 << 20, progress)?;
    let h: String = Sha256::digest(&b).iter().map(|x| format!("{x:02x}")).collect();
    if h != r.sha256 {
        return Err("Il file scaricato è danneggiato: aggiornamento annullato.".into());
    }
    let dir = std::env::temp_dir().join(format!("Palantir-{}-{}", r.version, std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let p: PathBuf = dir.join("Palantir-Setup.exe");
    std::fs::write(&p, &b).map_err(|e| e.to_string())?;
    std::process::Command::new(&p).args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/RELAUNCH"]).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        assert!(newer("1.0.1", "1.0.0"));
        assert!(newer("1.10.0", "1.9.9"));
        assert!(newer("1.0.0", "1.0.0-dev"));
        assert!(!newer("1.0.0", "1.0.0"));
        assert!(!newer("0.9.0", "1.0.0-dev"));
    }
    #[test]
    fn release_json() {
        let j = |u: &str| format!(r#"{{"tag_name":"v1.2.0","assets":[{{"name":"x.zip"}},{{"name":"Palantir-Setup.exe","size":9,"digest":"sha256:AB","browser_download_url":"{u}"}}]}}"#);
        let r = read_release(j("https://github.com/tommi-tr/my-palantir-player/releases/download/v1.2.0/Palantir-Setup.exe").as_bytes()).unwrap();
        assert_eq!((r.version.as_str(), r.sha256.as_str(), r.size), ("1.2.0", "ab", 9));
        assert!(read_release(j("https://example.com/Palantir-Setup.exe").as_bytes()).is_none());
    }
}
