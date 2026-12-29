//! Salva una foto o un video ruotati senza perdere qualità. Dove il formato lo prevede (JPEG, TIFF, HEIC, AVIF)
//! cambia solo l'indicazione di orientamento; PNG e BMP, che non perdono nulla, si riscrivono.
//! L'originale si sostituisce soltanto dopo aver riletto la copia e verificato che sia giusta.
//! Nei video MP4 e MOV si riscrivono sul posto i pochi byte dell'orientamento: è immediato anche con file enormi.
use crate::decode;
use crate::image_data::ImageData;
use crate::lang::{self as tx, Text};
use crate::util::{create, wide};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::Storage::FileSystem::*;

pub fn supported(ext: &str) -> bool {
    matches!(ext, "jpg" | "jpeg" | "jpe" | "jfif" | "tif" | "tiff" | "heic" | "heif" | "hif" | "avif" | "png" | "bmp" | "dib") || video(ext)
}

/// I video che dentro hanno un'indicazione di orientamento, quella scritta dai telefoni.
pub fn video(ext: &str) -> bool {
    matches!(ext, "mp4" | "m4v" | "mov" | "qt")
}

/// Orientamento EXIF dopo `turns` quarti di giro in senso orario.
fn turned(o: u16, turns: u8) -> u16 {
    let next = |o| match o {
        1 => 6,
        6 => 3,
        3 => 8,
        8 => 1,
        2 => 7,
        7 => 4,
        4 => 5,
        5 => 2,
        _ => 6,
    };
    (0..turns % 4).fold(o, |o, _| next(o))
}

/// Ruota il file di `turns` quarti di giro in senso orario.
pub fn rotate(path: &Path, ext: &str, turns: u8) -> Result<(), Text> {
    let turns = turns % 4;
    if turns == 0 {
        return Ok(());
    }
    if video(ext) {
        return film(path, turns);
    }
    let tmp = temp_name(path);
    let r = write(path, ext, turns, &tmp).and_then(|_| check(path, &tmp, ext, turns)).and_then(|_| replace(path, &tmp));
    // La copia si butta solo se l'originale è al suo posto.
    if r.is_err() && path.exists() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

fn temp_name(path: &Path) -> PathBuf {
    path.with_file_name(format!("~palantir-{}.tmp", std::process::id()))
}

fn write(path: &Path, ext: &str, turns: u8, tmp: &Path) -> Result<(), Text> {
    if matches!(ext, "png" | "bmp" | "dib") {
        return pixels(path, turns, tmp).map_err(|_| tx::E_ROTATE);
    }
    let b = std::fs::read(path).map_err(|e| crate::fileops::explain(&e, tx::E_ROTATE))?;
    let out = match ext {
        "tif" | "tiff" => tiff(b, turns, true),
        "heic" | "heif" | "hif" | "avif" => heif(b, turns),
        _ => jpeg(b, turns),
    }
    .ok_or(tx::E_ROTATE_FORMAT)?;
    let go = || {
        let mut f = std::fs::File::create(tmp)?;
        f.write_all(&out)?;
        f.sync_all()
    };
    go().map_err(|e| crate::fileops::explain(&e, tx::E_ROTATE))
}

/// Rilegge la copia e la confronta con l'originale ruotato in memoria.
fn check(path: &Path, tmp: &Path, ext: &str, turns: u8) -> Result<(), Text> {
    let small = |p: &Path| decode::decode(p, ext, Some((256, 256))).map_err(|_| tx::E_ROTATE);
    let want = small(path)?.oriented([1, 6, 3, 8][turns as usize]);
    if same(&want, &small(tmp)?) { Ok(()) } else { Err(tx::E_ROTATE) }
}

fn same(a: &ImageData, b: &ImageData) -> bool {
    if (a.w, a.h, a.fw, a.fh, a.pages) != (b.w, b.h, b.fw, b.fh, b.pages) || a.px.len() != b.px.len() {
        return false;
    }
    let d: u64 = a.px.iter().zip(&b.px).map(|(x, y)| x.abs_diff(*y) as u64).sum();
    // Ridurre in un verso o nell'altro cambia appena i pixel.
    d <= a.px.len() as u64 * 6
}

/// Scambia i due file in un colpo solo, conservando data di creazione, attributi e permessi.
fn replace(path: &Path, tmp: &Path) -> Result<(), Text> {
    let (p, t) = (wide(&path.to_string_lossy()), wide(&tmp.to_string_lossy()));
    let start = std::time::Instant::now();
    loop {
        let r = unsafe { ReplaceFileW(PCWSTR(p.as_ptr()), PCWSTR(t.as_ptr()), PCWSTR::null(), REPLACEFILE_IGNORE_MERGE_ERRORS, None, None) };
        let Err(e) = r else { return Ok(()) };
        // Interrotto a metà: l'originale è già stato tolto, la copia ne prende il posto.
        if !path.exists() && tmp.exists() && std::fs::rename(tmp, path).is_ok() {
            return Ok(());
        }
        // 1175: Windows non riesce a togliere il file di prima, di solito perché qualcuno lo sta leggendo.
        let code = e.code().0 & 0xffff;
        let why = if code == 1175 { tx::E_IN_USE } else { crate::fileops::explain(&std::io::Error::from_raw_os_error(code), tx::E_ROTATE) };
        if why != tx::E_IN_USE || start.elapsed() > std::time::Duration::from_secs(5) {
            return Err(why);
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
}

// ---------------------------------------------------------------- JPEG e TIFF

const EXIF: &[u8] = b"Exif\0\0";

fn jpeg(mut b: Vec<u8>, turns: u8) -> Option<Vec<u8>> {
    if !b.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut p = 2;
    let mut after = 2;
    let mut exif = None;
    let mut done = vec![];
    while b.get(p) == Some(&0xff) {
        let mk = *b.get(p + 1)?;
        if mk == 0xff {
            p += 1;
            continue;
        }
        if matches!(mk, 0xda | 0xd9) {
            break;
        }
        let len = u16::from_be_bytes([*b.get(p + 2)?, *b.get(p + 3)?]) as usize;
        let end = p + 2 + len;
        let body = b.get(p + 4..end)?;
        if mk == 0xe0 && p == 2 {
            after = end;
        }
        if mk == 0xe1 && body.starts_with(EXIF) && exif.is_none() {
            exif = Some((p, end));
        } else if mk == 0xe1 && body.starts_with(b"http://ns.adobe.com/xap/1.0/") {
            done.push((p + 4, end));
        }
        p = end;
    }
    let now = exif.and_then(|(p, end)| orientation(&b[p + 10..end])).unwrap_or(1);
    let o = turned(now, turns);
    // Alcuni programmi ripetono l'orientamento nei dati XMP: devono dire la stessa cosa.
    for (s, e) in done {
        for key in [&b"tiff:Orientation=\""[..], b"tiff:Orientation='", b"tiff:Orientation>"] {
            if let Some(i) = b[s..e].windows(key.len()).position(|w| w == key) {
                let at = s + i + key.len();
                if b[at].is_ascii_digit() && !b[at + 1].is_ascii_digit() {
                    b[at] = b'0' + o as u8;
                }
            }
        }
    }
    let (from, to, body) = match exif {
        Some((p, end)) => (p, end, tiff(b[p + 10..end].to_vec(), turns, false)?),
        None => {
            let mut t = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
            t.extend([o as u8, 0, 0, 0, 0, 0, 0, 0]);
            (after, after, t)
        }
    };
    let len = u16::try_from(body.len() + 8).ok()?;
    let mut seg = vec![0xff, 0xe1];
    seg.extend(len.to_be_bytes());
    seg.extend(EXIF);
    seg.extend(body);
    b.splice(from..to, seg);
    Some(b)
}

struct Tiff {
    le: bool,
}

impl Tiff {
    fn of(b: &[u8]) -> Option<Tiff> {
        let t = Tiff { le: b.get(..2)? == b"II" };
        ((t.le || b.starts_with(b"MM")) && t.u16(b, 2)? == 42).then_some(t)
    }
    fn u16(&self, b: &[u8], o: usize) -> Option<u16> {
        let x = b.get(o..o.checked_add(2)?)?.try_into().ok()?;
        Some(if self.le { u16::from_le_bytes(x) } else { u16::from_be_bytes(x) })
    }
    fn u32(&self, b: &[u8], o: usize) -> Option<u32> {
        let x = b.get(o..o.checked_add(4)?)?.try_into().ok()?;
        Some(if self.le { u32::from_le_bytes(x) } else { u32::from_be_bytes(x) })
    }
    fn p16(&self, v: u16) -> [u8; 2] {
        if self.le { v.to_le_bytes() } else { v.to_be_bytes() }
    }
    fn p32(&self, v: u32) -> [u8; 4] {
        if self.le { v.to_le_bytes() } else { v.to_be_bytes() }
    }
    /// Posizione del dato "orientamento" nella tabella che comincia in `ifd`.
    fn find(&self, b: &[u8], ifd: usize) -> Option<usize> {
        let n = self.u16(b, ifd)? as usize;
        (0..n).map(|k| ifd + 2 + k * 12).find(|e| self.u16(b, *e) == Some(274))
    }
}

fn orientation(b: &[u8]) -> Option<u16> {
    let t = Tiff::of(b)?;
    let e = t.find(b, t.u32(b, 4)? as usize)?;
    t.u16(b, e + 8).filter(|o| (1..=8).contains(o))
}

/// Cambia (o aggiunge) l'orientamento nella prima tabella, oppure in tutte: una per pagina.
fn tiff(mut b: Vec<u8>, turns: u8, all: bool) -> Option<Vec<u8>> {
    let t = Tiff::of(&b)?;
    // `at` è dove sta scritto l'indirizzo della tabella.
    let mut at = 4;
    let mut seen = vec![];
    loop {
        let ifd = t.u32(&b, at)? as usize;
        if ifd == 0 || seen.contains(&ifd) || seen.len() > 5000 {
            break;
        }
        let n = t.u16(&b, ifd)? as usize;
        let end = ifd + 2 + n * 12;
        t.u32(&b, end)?;
        if let Some(e) = t.find(&b, ifd) {
            let o = t.u16(&b, e + 8).filter(|o| (1..=8).contains(o)).unwrap_or(1);
            // Un solo valore corto, com'è sempre: il resto della casella è vuoto.
            let mut v = t.p16(3).to_vec();
            v.extend(t.p32(1));
            v.extend(t.p16(turned(o, turns)));
            v.extend([0, 0]);
            b[e + 2..e + 12].copy_from_slice(&v);
            seen.push(ifd);
            at = end;
        } else {
            // Manca: la tabella si ricopia in fondo con una voce in più, al suo posto in ordine.
            let mut e: Vec<Vec<u8>> = b[ifd + 2..end].chunks_exact(12).map(|c| c.to_vec()).collect();
            let mut new = t.p16(274).to_vec();
            new.extend(t.p16(3));
            new.extend(t.p32(1));
            new.extend(t.p16(turned(1, turns)));
            new.extend([0, 0]);
            let i = e.iter().position(|x| t.u16(x, 0) > Some(274)).unwrap_or(e.len());
            e.insert(i, new);
            let next = b[end..end + 4].to_vec();
            if b.len() % 2 == 1 {
                b.push(0);
            }
            let pos = u32::try_from(b.len()).ok()?;
            b.extend(t.p16(n as u16 + 1));
            b.extend(e.concat());
            let last = b.len();
            b.extend(next);
            b[at..at + 4].copy_from_slice(&t.p32(pos));
            seen.push(pos as usize);
            at = last;
        }
        if !all {
            break;
        }
    }
    (!seen.is_empty()).then_some(b)
}

// ---------------------------------------------------------------- HEIC e AVIF

/// (inizio del contenuto, fine) dei riquadri di tipo `kind` fra `from` e `to`.
fn boxes(b: &[u8], from: usize, to: usize, kind: &[u8; 4]) -> Vec<(usize, usize)> {
    let (mut v, mut p) = (vec![], from);
    while p + 8 <= to {
        let n = u32::from_be_bytes(b[p..p + 4].try_into().unwrap()) as usize;
        let (head, size) = match n {
            0 => (8, to - p),
            1 if p + 16 <= to => (16, u64::from_be_bytes(b[p + 8..p + 16].try_into().unwrap()) as usize),
            n => (8, n),
        };
        if size < head || size > to - p {
            break;
        }
        if &b[p + 4..p + 8] == kind {
            v.push((p + head, p + size));
        }
        p += size;
    }
    v
}

/// L'angolo sta in un riquadro "irot": quarti di giro in senso antiorario.
fn heif(mut b: Vec<u8>, turns: u8) -> Option<Vec<u8>> {
    let meta = *boxes(&b, 0, b.len(), b"meta").first()?;
    let iprp = *boxes(&b, meta.0 + 4, meta.1, b"iprp").first()?;
    let ipco = *boxes(&b, iprp.0, iprp.1, b"ipco").first()?;
    let rot = boxes(&b, ipco.0, ipco.1, b"irot");
    for (s, e) in &rot {
        if s < e {
            b[*s] = (b[*s] & !3) | ((b[*s] & 3) + 4 - turns) % 4;
        }
    }
    if rot.is_empty() { add_irot(b, meta, iprp, ipco, turns) } else { Some(b) }
}

/// Le foto mai girate possono non avere "irot": lo si aggiunge all'immagine principale e alle sue miniature.
/// Il file si allunga di qualche byte, perciò si spostano anche gli indirizzi dei dati (iloc).
fn add_irot(mut b: Vec<u8>, meta: (usize, usize), iprp: (usize, usize), ipco: (usize, usize), turns: u8) -> Option<Vec<u8>> {
    let num = |b: &[u8], o: usize, n: usize| b.get(o..o + n).map(|x| x.iter().fold(0u64, |a, c| a << 8 | *c as u64));
    let put = |b: &mut [u8], o: usize, n: usize, v: u64| {
        let ok = n == 8 || v >> (n * 8) == 0;
        b[o..o + n].copy_from_slice(&v.to_be_bytes()[8 - n..]);
        ok.then_some(())
    };
    let one = |kind| {
        let v = boxes(&b, meta.0 + 4, meta.1, kind);
        (v.len() == 1).then(|| v[0])
    };
    // Con una sequenza video dentro ci sarebbero altri indirizzi: meglio non toccare nulla.
    if !boxes(&b, 0, b.len(), b"moov").is_empty() {
        return None;
    }
    let (pitm, iloc) = (one(b"pitm")?, one(b"iloc")?);
    let ipma = match boxes(&b, iprp.0, iprp.1, b"ipma")[..] {
        [x] => x,
        _ => return None,
    };
    // Tutti i riquadri da allungare devono avere la misura scritta nel modo normale.
    for r in [meta, iprp, ipco, ipma] {
        if num(&b, r.0 - 8, 4)? != (r.1 - r.0 + 8) as u64 {
            return None;
        }
    }
    let main = num(&b, pitm.0 + 4, if b[pitm.0] == 0 { 2 } else { 4 })?;
    let mut items = vec![main];
    if let Some(r) = one(b"iref") {
        let n = if b[r.0] == 0 { 2 } else { 4 };
        for (s, e) in boxes(&b, r.0 + 4, r.1, b"thmb") {
            if (0..num(&b, s + n, 2)? as usize).any(|i| s + (i + 2) * n + 2 <= e && num(&b, s + n + 2 + i * n, n) == Some(main)) {
                items.push(num(&b, s, n)?);
            }
        }
    }
    let mut index = 1;
    let mut p = ipco.0;
    while p < ipco.1 {
        p += (num(&b, p, 4)? as usize).max(8);
        index += 1;
    }
    let wide = b[ipma.0 + 3] & 1 == 1;
    if p != ipco.1 || index > if wide { 0x7fff } else { 0x7f } {
        return None;
    }
    // Associazioni: dove aggiungere, e la nuova voce ("essenziale": chi non la capisce non deve ignorarla).
    let n = if b[ipma.0] == 0 { 2 } else { 4 };
    let entry = if wide { (0x8000 | index as u16).to_be_bytes().to_vec() } else { vec![0x80 | index as u8] };
    let mut inserts = vec![(ipco.1, vec![0, 0, 0, 9, b'i', b'r', b'o', b't', (4 - turns) % 4])];
    let mut p = ipma.0 + 8;
    for _ in 0..num(&b, ipma.0 + 4, 4)? {
        let (item, c) = (num(&b, p, n)?, num(&b, p + n, 1)?);
        let end = p + n + 1 + c as usize * entry.len();
        if end > ipma.1 {
            return None;
        }
        if items.contains(&item) {
            put(&mut b, p + n, 1, c + 1)?;
            inserts.push((end, entry.clone()));
        }
        p = end;
    }
    if inserts.len() != items.len() + 1 {
        return None;
    }
    let grown = (inserts.len() - 1) * entry.len();
    let all = (grown + 9) as u64;
    // Indirizzi dei dati.
    let ver = b[iloc.0];
    let (a, c) = (b[iloc.0 + 4], b[iloc.0 + 5]);
    let (os, ls, bs, is) = ((a >> 4) as usize, (a & 15) as usize, (c >> 4) as usize, if ver == 0 { 0 } else { (c & 15) as usize });
    if ver > 2 || [os, ls, bs, is].iter().any(|x| ![0, 4, 8].contains(x)) {
        return None;
    }
    let w = if ver < 2 { 2 } else { 4 };
    let mut p = iloc.0 + 6 + w;
    for _ in 0..num(&b, iloc.0 + 6, w)? {
        p += w;
        let method = if ver == 0 { 0 } else { p += 2; num(&b, p - 2, 2)? & 15 };
        let other = num(&b, p, 2)? != 0;
        p += 2;
        let at = p;
        let base = num(&b, at, bs)?;
        p += bs;
        let count = num(&b, p, 2)?;
        p += 2;
        // Il metodo 1 conta dall'inizio di "idat": lì non cambia niente.
        let moves = method == 0 && !other;
        if moves && base > 0 {
            if base < meta.1 as u64 {
                return None;
            }
            put(&mut b, at, bs, base + all)?;
        }
        for _ in 0..count {
            p += is;
            let o = num(&b, p, os)?;
            if moves && base == 0 {
                if os == 0 {
                    return None;
                }
                if o >= meta.1 as u64 {
                    put(&mut b, p, os, o + all)?;
                } else if o + 1 > (meta.0 as u64) {
                    return None;
                }
            }
            p += os + ls;
        }
    }
    if p > iloc.1 {
        return None;
    }
    for (r, d) in [(meta, all), (iprp, all), (ipco, 9), (ipma, grown as u64)] {
        put(&mut b, r.0 - 8, 4, (r.1 - r.0 + 8) as u64 + d)?;
    }
    inserts.sort_by_key(|x| std::cmp::Reverse(x.0));
    for (at, v) in inserts {
        b.splice(at..at, v);
    }
    Some(b)
}

// ---------------------------------------------------------------- MP4 e MOV

type Matrix = [i32; 9];
const ONE: i32 = 1 << 16;

/// La matrice del video dopo `turns` quarti di giro in senso orario. `w` e `h` sono in sedicesimi binari, come nel file.
fn matrix(m: Matrix, w: i32, h: i32, turns: u8) -> Option<Matrix> {
    let [a, b, u, c, d, v, _, _, one] = m;
    // Solo giri interi e specchi: con altro (ritagli, inclinazioni) non si tocca nulla.
    let unit = |x: i32, y: i32| (x == 0 && y.abs() == ONE) || (y == 0 && x.abs() == ONE);
    if !unit(a, b) || !unit(c, d) || !unit(a, c) || (u, v, one) != (0, 0, 1 << 30) || w <= 0 || h <= 0 {
        return None;
    }
    let (a, b, c, d) = (0..turns % 4).fold((a, b, c, d), |(a, b, c, d), _| (-b, a, -d, c));
    // Lo spostamento riporta l'immagine nell'angolo in alto a sinistra.
    let back = |p: i32, q: i32| -((p.signum() * w).min(0) + (q.signum() * h).min(0));
    Some([a, b, 0, c, d, 0, back(a, c), back(b, d), 1 << 30])
}

/// Un riquadro del file: tipo, inizio e fine del contenuto.
fn next_box<F: Read + Seek>(f: &mut F, at: u64, end: u64) -> Option<([u8; 4], u64, u64)> {
    let mut b = [0; 8];
    f.seek(SeekFrom::Start(at)).ok()?;
    f.read_exact(&mut b).ok()?;
    let (mut size, mut head) = (u32::from_be_bytes(b[..4].try_into().unwrap()) as u64, 8);
    let kind = b[4..].try_into().unwrap();
    if size == 1 {
        f.read_exact(&mut b).ok()?;
        (size, head) = (u64::from_be_bytes(b), 16);
    } else if size == 0 {
        size = end - at;
    }
    (size >= head && size <= end - at).then_some((kind, at + head, at + size))
}

/// Dove sta la matrice di ogni traccia video, e come diventa.
fn film_plan<F: Read + Seek>(f: &mut F, turns: u8) -> Option<Vec<(u64, [u8; 36], [u8; 36])>> {
    let len = f.seek(SeekFrom::End(0)).ok()?;
    let mut at = 0;
    let (s, e) = loop {
        let (k, s, e) = next_box(f, at, len)?;
        if &k == b"moov" {
            break (s, e);
        }
        at = e;
    };
    // L'indice sta in memoria senza problemi; se è enorme il file non è quello che sembra.
    if e - s > 256 << 20 {
        return None;
    }
    let mut b = vec![0; (e - s) as usize];
    f.seek(SeekFrom::Start(s)).ok()?;
    f.read_exact(&mut b).ok()?;
    let read = |o: usize| -> Option<Matrix> {
        let m = b.get(o..o + 36)?;
        Some(std::array::from_fn(|i| i32::from_be_bytes(m[i * 4..i * 4 + 4].try_into().unwrap())))
    };
    // La versione 1 del riquadro ha date e durata più lunghe.
    let long = |o: usize| b.get(o) == Some(&1);
    let (mv, _) = *boxes(&b, 0, b.len(), b"mvhd").first()?;
    if read(mv + if long(mv) { 48 } else { 36 })? != [ONE, 0, 0, 0, ONE, 0, 0, 0, 1 << 30] {
        return None;
    }
    let mut v = vec![];
    for (s0, e0) in boxes(&b, 0, b.len(), b"trak") {
        let (ms, me) = *boxes(&b, s0, e0, b"mdia").first()?;
        let (hs, he) = *boxes(&b, ms, me, b"hdlr").first()?;
        if b[hs..he].get(8..12) != Some(b"vide") {
            continue;
        }
        let (t, te) = *boxes(&b, s0, e0, b"tkhd").first()?;
        let o = t + if long(t) { 52 } else { 40 };
        if o + 44 > te {
            return None;
        }
        let size = |o: usize| i32::from_be_bytes(b[o..o + 4].try_into().unwrap());
        let new = matrix(read(o)?, size(o + 36), size(o + 40), turns)?;
        let mut out = [0; 36];
        for (i, x) in new.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
        }
        v.push((s + o as u64, b[o..o + 36].try_into().unwrap(), out));
    }
    (!v.is_empty()).then_some(v)
}

/// Scrive, rilegge, e se qualcosa non torna rimette i byte di prima.
fn film_write<F: Read + Write + Seek>(f: &mut F, plan: &[(u64, [u8; 36], [u8; 36])]) -> std::io::Result<()> {
    let mut put = |new: bool| {
        for (at, a, b) in plan {
            f.seek(SeekFrom::Start(*at))?;
            f.write_all(if new { b } else { a })?;
        }
        f.flush()?;
        for (at, a, b) in plan {
            let mut x = [0; 36];
            f.seek(SeekFrom::Start(*at))?;
            f.read_exact(&mut x)?;
            if x != *(if new { b } else { a }) {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
        }
        Ok(())
    };
    put(true).inspect_err(|_| {
        let _ = put(false);
    })
}

/// Il lettore impiega un istante a lasciare il video: si riprova, ma non per sempre.
fn film(path: &Path, turns: u8) -> Result<(), Text> {
    let start = std::time::Instant::now();
    let mut f = loop {
        match std::fs::OpenOptions::new().read(true).write(true).share_mode(7).open(path) {
            Ok(f) => break f,
            Err(e) => {
                let why = crate::fileops::explain(&e, tx::E_ROTATE);
                if why != tx::E_IN_USE || start.elapsed() > std::time::Duration::from_secs(4) {
                    return Err(why);
                }
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
        }
    };
    let plan = film_plan(&mut f, turns).ok_or(tx::E_ROTATE_FORMAT)?;
    film_write(&mut f, &plan).and_then(|_| f.sync_all()).map_err(|e| crate::fileops::explain(&e, tx::E_ROTATE))
}

// ---------------------------------------------------------------- PNG e BMP

fn pixels(path: &Path, turns: u8, tmp: &Path) -> windows::core::Result<()> {
    let fail = || windows::core::Error::from(windows::Win32::Foundation::E_FAIL);
    unsafe {
        let f: IWICImagingFactory = create(&CLSID_WICImagingFactory)?;
        let (p, t) = (wide(&path.to_string_lossy()), wide(&tmp.to_string_lossy()));
        let dec = f.CreateDecoderFromFilename(PCWSTR(p.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnLoad)?;
        let kind = dec.GetContainerFormat()?;
        // Un file con l'estensione sbagliata, o un PNG animato, resta com'è.
        if kind != GUID_ContainerFormatPng && kind != GUID_ContainerFormatBmp {
            return Err(fail());
        }
        if kind == GUID_ContainerFormatPng && std::fs::read(path).map_err(|_| fail())?.windows(4).take(1 << 16).any(|w| w == b"acTL") {
            return Err(fail());
        }
        let src = dec.GetFrame(0)?;
        let turn = f.CreateBitmapFlipRotator()?;
        turn.Initialize(&src, [WICBitmapTransformRotate0, WICBitmapTransformRotate90, WICBitmapTransformRotate180, WICBitmapTransformRotate270][turns as usize])?;
        let (mut w, mut h) = (0, 0);
        turn.GetSize(&mut w, &mut h)?;
        let out = f.CreateStream()?;
        out.InitializeFromFilename(PCWSTR(t.as_ptr()), windows::Win32::Foundation::GENERIC_WRITE.0)?;
        let enc = f.CreateEncoder(&kind, std::ptr::null())?;
        enc.Initialize(&out, WICBitmapEncoderNoCache)?;
        let mut fr = None;
        let mut opt = None;
        enc.CreateNewFrame(&mut fr, &mut opt)?;
        let fr = fr.ok_or_else(fail)?;
        fr.Initialize(opt.as_ref())?;
        fr.SetSize(w, h)?;
        let (mut dx, mut dy) = (0.0, 0.0);
        if src.GetResolution(&mut dx, &mut dy).is_ok() && dx > 0.0 && dy > 0.0 {
            if turns % 2 == 1 { fr.SetResolution(dy, dx)? } else { fr.SetResolution(dx, dy)? }
        }
        let want = src.GetPixelFormat()?;
        let mut fmt = want;
        fr.SetPixelFormat(&mut fmt)?;
        // Con un altro formato di pixel qualcosa si perderebbe.
        if fmt != want {
            return Err(fail());
        }
        let pal = f.CreatePalette()?;
        if src.CopyPalette(&pal).is_ok() {
            let _ = fr.SetPalette(&pal);
        }
        let mut n = 0;
        if src.GetColorContexts(&mut [], &mut n).is_ok() && n > 0 && n < 8 {
            let mut v: Vec<Option<IWICColorContext>> = (0..n).map(|_| f.CreateColorContext().ok()).collect();
            if src.GetColorContexts(&mut v, &mut n).is_ok() {
                let _ = fr.SetColorContexts(&v);
            }
        }
        if let (Ok(r), Ok(w)) = (src.cast::<IWICMetadataBlockReader>(), fr.cast::<IWICMetadataBlockWriter>()) {
            let _ = w.InitializeFromBlockReader(&r);
        }
        fr.WriteSource(&turn, std::ptr::null())?;
        fr.Commit()?;
        enc.Commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3x2 con sei colori diversi: ogni orientamento dà una disposizione diversa.
    fn img() -> ImageData {
        ImageData { w: 3, h: 2, fw: 3, fh: 2, px: (0..6).flat_map(|i| [i, 0, 0, 255]).collect(), pages: 1 }
    }

    #[test]
    fn turning_an_orientation() {
        for o in 1..=8 {
            for t in 0..4u8 {
                let a = img().oriented(o).oriented([1, 6, 3, 8][t as usize]);
                let b = img().oriented(turned(o, t));
                assert_eq!((a.w, a.h, &a.px), (b.w, b.h, &b.px), "{o} girato {t} volte");
            }
        }
    }

    #[test]
    fn jpeg_without_and_with_exif() {
        let plain = [&[0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2][..], &[0xff, 0xda, 0, 2, 9, 9, 0xff, 0xd9]].concat();
        let one = jpeg(plain.clone(), 1).unwrap();
        // I dati dell'immagine restano identici, l'indicazione va dopo il blocco JFIF.
        assert!(one.starts_with(&plain[..8]) && one.ends_with(&plain[8..]));
        let exif = |b: &[u8]| {
            let p = b.windows(6).position(|w| w == EXIF).unwrap() + 6;
            orientation(&b[p..]).unwrap()
        };
        assert_eq!(exif(&one), 6);
        let two = jpeg(one.clone(), 1).unwrap();
        assert_eq!((exif(&two), two.len()), (3, one.len()));
        assert_eq!(jpeg(two, 2).unwrap().len(), one.len());
        assert!(jpeg(b"non sono un jpeg".to_vec(), 1).is_none());
    }

    #[test]
    fn jpeg_exif_without_orientation_and_xmp() {
        // Big endian, una sola voce (marca) con il valore altrove: deve restare leggibile.
        let mut t = b"MM\0*\0\0\0\x08\0\x01".to_vec();
        t.extend([0x01, 0x0f, 0, 2, 0, 0, 0, 6, 0, 0, 0, 26, 0, 0, 0, 0]);
        t.extend(b"Marca\0");
        let mut b = vec![0xff, 0xd8, 0xff, 0xe1];
        b.extend((t.len() as u16 + 8).to_be_bytes());
        b.extend(EXIF);
        b.extend(&t);
        let x = b"http://ns.adobe.com/xap/1.0/\0<a tiff:Orientation=\"1\"/>";
        b.extend([0xff, 0xe1]);
        b.extend((x.len() as u16 + 2).to_be_bytes());
        b.extend(x);
        b.extend([0xff, 0xd9]);
        let r = jpeg(b, 3).unwrap();
        let p = r.windows(6).position(|w| w == EXIF).unwrap() + 6;
        assert_eq!(orientation(&r[p..]), Some(8));
        assert_eq!(&r[p + 26..p + 31], b"Marca");
        assert!(r.windows(20).any(|w| w == b"tiff:Orientation=\"8\""));
    }

    #[test]
    fn tiff_every_page() {
        // Due pagine: la prima senza orientamento, la seconda capovolta.
        let mut t = b"II*\0\x08\0\0\0\x01\0".to_vec();
        t.extend([0, 1, 3, 0, 1, 0, 0, 0, 5, 0, 0, 0, 26, 0, 0, 0]);
        t.extend([1, 0, 0x12, 1, 3, 0, 1, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0]);
        let r = tiff(t, 1, true).unwrap();
        assert_eq!(orientation(&r), Some(6));
        let k = Tiff { le: true };
        let first = k.u32(&r, 4).unwrap() as usize;
        let n = k.u16(&r, first).unwrap() as usize;
        let second = k.u32(&r, first + 2 + n * 12).unwrap() as usize;
        assert_eq!((n, second), (2, 26));
        assert_eq!(k.u16(&r, k.find(&r, second).unwrap() + 8), Some(8));
    }

    #[test]
    fn heif_angle() {
        let bx = |k: &[u8], c: &[u8]| [&(c.len() as u32 + 8).to_be_bytes()[..], k, c].concat();
        let ipco = bx(b"ipco", &[bx(b"ispe", &[0; 12]), bx(b"irot", &[0])].concat());
        let f = [bx(b"ftyp", b"heic"), bx(b"meta", &[vec![0; 4], bx(b"iprp", &ipco)].concat())].concat();
        let one = heif(f.clone(), 1).unwrap();
        assert_eq!((one.len(), one[one.len() - 1]), (f.len(), 3));
        assert_eq!(heif(one, 3).unwrap(), f);
        assert!(heif(bx(b"ftyp", b"heic"), 1).is_none());
    }

    /// Una foto senza "irot": si aggiunge, e i dati si trovano ancora dove dice l'indice.
    #[test]
    fn heif_without_angle() {
        let bx = |k: &[u8], c: &[u8]| [&(c.len() as u32 + 8).to_be_bytes()[..], k, c].concat();
        let make = |at: u32| {
            let pitm = bx(b"pitm", &[0, 0, 0, 0, 0, 1]);
            // Due immagini: la prima è la principale, la seconda la sua miniatura.
            let item = |id: u8, o: u32| [&[0, id, 0, 0, 0, 1][..], &o.to_be_bytes(), &[0, 0, 0, 4]].concat();
            let iloc = bx(b"iloc", &[&[0, 0, 0, 0, 0x44, 0, 0, 2][..], &item(1, at), &item(2, at + 4)].concat());
            let iref = bx(b"iref", &[&[0; 4][..], &bx(b"thmb", &[0, 2, 0, 1, 0, 1])].concat());
            let ipma = bx(b"ipma", &[0, 0, 0, 0, 0, 0, 0, 2, 0, 1, 1, 0x81, 0, 2, 1, 0x81]);
            let iprp = bx(b"iprp", &[bx(b"ipco", &bx(b"ispe", &[0; 12])), ipma].concat());
            let meta = bx(b"meta", &[vec![0; 4], pitm, iloc, iref, iprp].concat());
            [bx(b"ftyp", b"heic"), meta, bx(b"mdat", b"FOTOmini")].concat()
        };
        let at = make(0).len() as u32 - 8;
        let one = heif(make(at), 1).unwrap();
        assert_eq!(one.len(), at as usize + 8 + 9 + 2);
        let meta = boxes(&one, 0, one.len(), b"meta")[0];
        let iloc = boxes(&one, meta.0 + 4, meta.1, b"iloc")[0].0 + 8;
        for (i, want) in [b"FOTO", b"mini"].iter().enumerate() {
            let o = iloc + i * 14 + 6;
            let o = u32::from_be_bytes(one[o..o + 4].try_into().unwrap()) as usize;
            assert_eq!(&&one[o..o + 4], want);
        }
        let iprp = boxes(&one, meta.0 + 4, meta.1, b"iprp")[0];
        let ipma = boxes(&one, iprp.0, iprp.1, b"ipma")[0];
        assert_eq!(one[ipma.0 + 8..ipma.1], [0, 1, 2, 0x81, 0x82, 0, 2, 2, 0x81, 0x82]);
        // La seconda volta cambia solo l'angolo; un indirizzo che non torna ferma tutto.
        assert_eq!(heif(one.clone(), 1).unwrap().len(), one.len());
        assert!(heif(make(60), 1).is_none());
    }

    /// Quattro giri riportano ogni byte com'era, e uno solo cambia la matrice e nient'altro.
    #[test]
    fn film_in_place() {
        let bx = |k: &[u8], c: &[u8]| [&(c.len() as u32 + 8).to_be_bytes()[..], k, c].concat();
        let mat = |m: Matrix| m.iter().flat_map(|x| x.to_be_bytes()).collect::<Vec<u8>>();
        let id = mat([ONE, 0, 0, 0, ONE, 0, 0, 0, 1 << 30]);
        let size = [(1920 * ONE).to_be_bytes(), (1080 * ONE).to_be_bytes()].concat();
        let trak = |ver: u8, kind: &[u8]| {
            let tkhd = bx(b"tkhd", &[vec![ver], vec![7; if ver == 1 { 51 } else { 39 }], id.clone(), size.clone()].concat());
            bx(b"trak", &[tkhd, bx(b"mdia", &bx(b"hdlr", &[&[0; 8][..], kind, &[0; 12]].concat()))].concat())
        };
        for ver in [0, 1] {
            let mvhd = bx(b"mvhd", &[vec![ver], vec![0; if ver == 1 { 47 } else { 35 }], id.clone(), vec![0; 28]].concat());
            let moov = bx(b"moov", &[mvhd, trak(ver, b"soun"), trak(ver, b"vide")].concat());
            // I dati prima dell'indice, con la misura lunga, come nei file molto grandi.
            let mdat = [&1u32.to_be_bytes()[..], b"mdat", &20u64.to_be_bytes(), b"DATI"].concat();
            let orig = [bx(b"ftyp", b"qt  "), mdat, moov].concat();
            let mut f = std::io::Cursor::new(orig.clone());
            let turn = |f: &mut std::io::Cursor<Vec<u8>>, t| {
                let p = film_plan(f, t).unwrap();
                assert_eq!(p.len(), 1);
                film_write(f, &p).unwrap();
                p[0]
            };
            let (at, _, new) = turn(&mut f, 1);
            assert_eq!(new.to_vec(), mat([0, ONE, 0, -ONE, 0, 0, 1080 * ONE, 0, 1 << 30]));
            let at = at as usize;
            assert_eq!((&f.get_ref()[..at], &f.get_ref()[at + 36..]), (&orig[..at], &orig[at + 36..]));
            let (_, _, half) = turn(&mut f, 1);
            assert_eq!(half.to_vec(), mat([-ONE, 0, 0, 0, -ONE, 0, 1920 * ONE, 1080 * ONE, 1 << 30]));
            turn(&mut f, 2);
            assert_eq!(*f.get_ref(), orig);
        }
        assert!(film_plan(&mut std::io::Cursor::new(b"non sono un video".to_vec()), 1).is_none());
        assert!(matrix([ONE / 2, 0, 0, 0, ONE, 0, 0, 0, 1 << 30], 9, 9, 1).is_none());
    }

    /// Prova con i codec veri: i file si riscrivono, si rileggono e quattro giri riportano all'inizio.
    #[test]
    fn real_files() {
        crate::util::com_mta();
        let d = std::env::temp_dir().join(format!("palantir-ruota-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let im = image::RgbImage::from_fn(90, 60, |x, y| image::Rgb([(x * 2) as u8, (y * 4) as u8, if x > 45 { 200 } else { 20 }]));
        for ext in ["jpg", "png", "bmp", "tiff"] {
            let p = d.join(format!("prova.{ext}"));
            if ext == "tiff" {
                // Il più semplice possibile: una striscia sola, non compressa.
                let mut t = b"II*\0\x08\0\0\0\x09\0".to_vec();
                for (tag, ty, n, v) in [(256u16, 3u16, 1u32, 90u32), (257, 3, 1, 60), (258, 3, 3, 122), (259, 3, 1, 1), (262, 3, 1, 2), (273, 4, 1, 128), (277, 3, 1, 3), (278, 3, 1, 60), (279, 4, 1, 16200)] {
                    t.extend(tag.to_le_bytes());
                    t.extend(ty.to_le_bytes());
                    t.extend(n.to_le_bytes());
                    t.extend(v.to_le_bytes());
                }
                t.extend([0; 4]);
                t.extend([8, 0, 8, 0, 8, 0]);
                t.extend(im.as_raw());
                std::fs::write(&p, t).unwrap();
            } else if ext == "jpg" {
                std::fs::write(&p, include_bytes!("../tools/prova.jpg")).unwrap();
            } else {
                im.save(&p).unwrap();
            }
            let before = decode::decode(&p, ext, None).unwrap();
            rotate(&p, ext, 1).unwrap_or_else(|e| panic!("{ext}: {}", &*e));
            let after = decode::decode(&p, ext, None).unwrap();
            assert_eq!((after.w, after.h), (before.h, before.w), "{ext}");
            assert!(same(&decode::decode(&p, ext, None).unwrap(), &after));
            for _ in 0..3 {
                rotate(&p, ext, 1).unwrap();
            }
            assert_eq!(decode::decode(&p, ext, None).unwrap().px, before.px, "{ext}: quattro giri non riportano all'inizio");
        }
        // Qualcuno sta ancora leggendo la foto: si aspetta che finisca, invece di rinunciare.
        let p = d.join("prova.jpg");
        let busy = std::fs::OpenOptions::new().read(true).share_mode(1).open(&p).unwrap();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            drop(busy);
        });
        rotate(&p, "jpg", 1).unwrap_or_else(|e| panic!("in lettura: {}", &*e));
        t.join().unwrap();
        // Un file rovinato resta com'è.
        let p = d.join("rotto.jpg");
        std::fs::write(&p, b"non sono un jpeg").unwrap();
        assert!(rotate(&p, "jpg", 1).is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"non sono un jpeg");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 5);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
