//! File di testo: riconosce la codifica e divide in righe.
use std::io::Read;
use std::path::Path;

pub struct TextDoc {
    pub lines: Vec<String>,
    pub encoding: &'static str,
    pub truncated: bool,
}

const MAX: u64 = 24 << 20;
const MAX_LINE: usize = 1500;

pub fn load(path: &Path) -> Result<TextDoc, String> {
    let f = std::fs::File::open(path).map_err(|_| crate::lang::E_READ)?;
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut b = Vec::with_capacity(len.min(MAX) as usize);
    f.take(MAX).read_to_end(&mut b).map_err(|_| crate::lang::E_READ)?;
    let (s, encoding) = decode(&b);
    Ok(TextDoc { lines: split(&s), encoding, truncated: len > MAX })
}


fn split(s: &str) -> Vec<String> {
    let mut v = vec![];
    for l in s.lines() {
        let l: String = l.chars().map(|c| if c == '\0' { '\u{2400}' } else { c }).collect();
        if l.len() <= MAX_LINE {
            v.push(l.replace('\t', "    "));
            continue;
        }
        // Righe sterminate (JSON compattati): a pezzi, altrimenti il disegno rallenta.
        let ch: Vec<char> = l.chars().collect();
        v.extend(ch.chunks(MAX_LINE).map(|c| c.iter().collect::<String>()));
    }
    if v.is_empty() {
        v.push(String::new());
    }
    v
}

fn utf16(b: &[u8], le: bool) -> String {
    let u: Vec<u16> = b.chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect();
    String::from_utf16_lossy(&u)
}

fn decode(b: &[u8]) -> (String, &'static str) {
    if let Some(r) = b.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return (String::from_utf8_lossy(r).into(), "UTF-8");
    }
    if let Some(r) = b.strip_prefix(&[0xff, 0xfe]) {
        return (utf16(r, true), "UTF-16");
    }
    if let Some(r) = b.strip_prefix(&[0xfe, 0xff]) {
        return (utf16(r, false), "UTF-16 BE");
    }
    let head = &b[..b.len().min(4096)];
    let zeros = head.iter().skip(1).step_by(2).filter(|c| **c == 0).count();
    if head.len() >= 8 && zeros * 10 > head.len() * 4 {
        return (utf16(b, true), "UTF-16");
    }
    match std::str::from_utf8(b) {
        Ok(s) => (s.into(), "UTF-8"),
        // Un carattere tagliato a metà dal limite di lettura non cambia la codifica.
        Err(e) if e.error_len().is_none() => (String::from_utf8_lossy(b).into(), "UTF-8"),
        Err(_) => (b.iter().map(|c| cp1252(*c)).collect(), "Windows-1252"),
    }
}

pub fn cp1252(c: u8) -> char {
    const HI: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•',
        '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    match c {
        0x80..=0x9f => HI[c as usize - 0x80],
        _ => c as char,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encodings() {
        assert_eq!(decode("perché".as_bytes()), ("perché".into(), "UTF-8"));
        assert_eq!(decode(b"perch\xe9 \x80"), ("perché €".into(), "Windows-1252"));
        assert_eq!(decode(&[0xff, 0xfe, b'a', 0, 0xe8, 0]).0, "aè");
        let u: Vec<u8> = "Riga lunga".encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        assert_eq!(decode(&u).0, "Riga lunga");
        assert_eq!(split("").len(), 1);
        assert_eq!(split(&"x".repeat(4000)).len(), 3);
    }
}
