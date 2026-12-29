//! Vecchi .doc e .ppt binari e OpenDocument: ne recuperiamo il testo.
use super::docx::{flow, Block, Para};
use super::*;
use crate::gfx::dwrite;
use crate::text::cp1252;

const A4: (f32, f32) = (794.0, 1123.0);

fn paginate(text: &str, size: f32, page: (f32, f32)) -> Result<Vec<DocPage>, String> {
    let dw = dwrite().map_err(|e| e.to_string())?;
    let st = Style { size, ..Default::default() };
    let mut v = vec![];
    for (i, sec) in text.split('\u{c}').enumerate() {
        if i > 0 {
            v.push(Block::Break);
        }
        for l in sec.lines() {
            let mut r = Rich::default();
            r.push(if l.is_empty() { " " } else { l }, &st);
            v.push(Block::Para(r, Para { after: 5.0, ..Default::default() }, None));
        }
    }
    Ok(flow(&dw, v, page, [76.0, 76.0, 76.0, 76.0]))
}

fn stream(f: &mut cfb::CompoundFile<std::fs::File>, name: &str) -> Option<Vec<u8>> {
    let mut v = vec![];
    f.open_stream(name).ok()?.read_to_end(&mut v).ok()?;
    Some(v)
}

fn u16_(b: &[u8], o: usize) -> Option<u16> {
    b.get(o..o + 2).map(|x| u16::from_le_bytes([x[0], x[1]]))
}
fn u32_(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
}

pub(super) fn doc(path: &Path) -> Result<Vec<DocPage>, String> {
    let bad = || "Documento Word non leggibile.".to_string();
    let mut f = cfb::open(path).map_err(|_| bad())?;
    let w = stream(&mut f, "/WordDocument").ok_or_else(bad)?;
    if u16_(&w, 10).unwrap_or(0) & 0x100 != 0 {
        return Err("Questo documento è protetto da password.".into());
    }
    let t = if u16_(&w, 10).unwrap_or(0) & 0x200 != 0 { "/1Table" } else { "/0Table" };
    let t = stream(&mut f, t).ok_or_else(bad)?;
    paginate(&doc_text(&w, &t).ok_or_else(bad)?, 14.7, A4)
}

/// Ricompone il testo dalla "piece table" del formato Word 97-2003.
fn doc_text(w: &[u8], t: &[u8]) -> Option<String> {
    let clx = t.get(u32_(w, 0x1a2)? as usize..)?.get(..u32_(w, 0x1a6)? as usize)?;
    let limit = u32_(w, 0x4c)?;
    let mut o = 0;
    while *clx.get(o)? == 1 {
        o += 3 + u16_(clx, o + 1)? as usize;
    }
    let plc = clx.get(o + 5..o + 5 + u32_(clx, o + 1)? as usize)?;
    let n = plc.len().checked_sub(4)? / 12;
    let mut raw = String::new();
    for i in 0..n {
        let (a, b) = (u32_(plc, i * 4)?, u32_(plc, i * 4 + 4)?.min(limit));
        if a >= b {
            continue;
        }
        let fc = u32_(plc, (n + 1) * 4 + i * 8 + 2)?;
        let len = (b - a) as usize;
        if fc & 0x4000_0000 != 0 {
            let s = (fc & 0x3fff_ffff) as usize / 2;
            raw.extend(w.get(s..s + len)?.iter().map(|c| cp1252(*c)));
        } else {
            let u: Vec<u16> = w.get(fc as usize..fc as usize + len * 2)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            raw += &String::from_utf16_lossy(&u);
        }
    }
    let (mut out, mut skip) = (String::new(), 0);
    for c in raw.chars() {
        match c {
            // Campi: si salta il codice, si tiene il risultato.
            '\u{13}' => skip += 1,
            '\u{14}' | '\u{15}' if skip > 0 => skip -= 1,
            _ if skip > 0 => {}
            '\r' | '\u{b}' => out.push('\n'),
            '\u{7}' => out.push('\t'),
            '\u{c}' | '\t' => out.push(c),
            c if (c as u32) < 32 => {}
            c => out.push(c),
        }
    }
    Some(out)
}

pub(super) fn ppt(path: &Path) -> Result<Vec<DocPage>, String> {
    let bad = || "Presentazione non leggibile.".to_string();
    let mut f = cfb::open(path).map_err(|_| bad())?;
    let b = stream(&mut f, "/PowerPoint Document").ok_or_else(bad)?;
    let mut slides: Vec<Vec<String>> = vec![];
    ppt_records(&b, 0, &mut slides);
    let t: Vec<String> = slides.iter().filter(|s| !s.is_empty()).map(|s| s.join("\n")).collect();
    if t.is_empty() {
        return Err("Questa presentazione non contiene testo leggibile.".into());
    }
    paginate(&t.join("\u{c}"), 22.0, (960.0, 720.0))
}

fn ppt_records(mut b: &[u8], depth: u32, out: &mut Vec<Vec<String>>) {
    while let (Some(v), Some(ty), Some(len)) = (u16_(b, 0), u16_(b, 2), u32_(b, 4)) {
        let Some(d) = b.get(8..8usize.saturating_add(len as usize)) else { return };
        let push = |out: &mut Vec<Vec<String>>, s: String| {
            let s = s.replace(['\r', '\u{b}'], "\n");
            if !s.trim().is_empty() && s.trim() != "*" {
                if out.is_empty() {
                    out.push(vec![]);
                }
                out.last_mut().unwrap().push(s);
            }
        };
        match ty {
            4000 => push(out, String::from_utf16_lossy(&d.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>())),
            4008 => push(out, d.iter().map(|c| cp1252(*c)).collect()),
            // Inizio di una diapositiva nell'elenco o nel corpo.
            1011 | 1006 => {
                out.push(vec![]);
                if v & 15 == 15 {
                    ppt_records(d, depth + 1, out);
                }
            }
            // Schemi e note: solo testo segnaposto.
            1016 | 1008 => {}
            4080 if v >> 4 != 0 => {}
            _ if v & 15 == 15 && depth < 12 => ppt_records(d, depth + 1, out),
            _ => {}
        }
        b = &b[8 + len as usize..];
    }
}

pub(super) fn open_document(path: &Path) -> Result<Vec<DocPage>, String> {
    let mut p = Pack::open(path)?;
    let x = p.text("content.xml").ok_or("Documento non leggibile.")?;
    let d = roxmltree::Document::parse(&x).map_err(|e| e.to_string())?;
    let mut s = String::new();
    let mut slides = 0;
    for n in d.descendants() {
        match n.tag_name().name() {
            "page" => {
                slides += 1;
                if slides > 1 {
                    s.push('\u{c}');
                }
            }
            "p" | "h" => {
                for t in n.descendants() {
                    if t.is_text() {
                        s += t.text().unwrap_or("");
                    } else if t.tag_name().name() == "tab" {
                        s.push('\t');
                    } else if t.tag_name().name() == "line-break" {
                        s.push('\n');
                    }
                }
                s.push('\n');
            }
            _ => {}
        }
    }
    if slides > 0 {
        paginate(&s, 22.0, (960.0, 720.0))
    } else {
        paginate(&s, 14.7, A4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn piece_table() {
        let mut w = vec![0u8; 0x400];
        w[0x4c] = 9;
        w[0x1a6] = 5 + 4 * 3 + 8 * 2;
        w[0x200..0x205].copy_from_slice(b"Ciao\r");
        let u: Vec<u8> = "è ok".encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        w[0x300..0x308].copy_from_slice(&u);
        let mut t = vec![2u8];
        t.extend((4u32 * 3 + 8 * 2).to_le_bytes());
        for cp in [0u32, 5, 9] {
            t.extend(cp.to_le_bytes());
        }
        for fc in [0x4000_0000u32 | 0x400, 0x300] {
            t.extend([0, 0]);
            t.extend(fc.to_le_bytes());
            t.extend([0, 0]);
        }
        assert_eq!(doc_text(&w, &t).unwrap(), "Ciao\nè ok");
        assert!(doc_text(&[0; 10], &[]).is_none());
    }
    #[test]
    fn ppt_text() {
        let atom = |ty: u16, d: &[u8]| {
            let mut v = vec![0, 0];
            v.extend(ty.to_le_bytes());
            v.extend((d.len() as u32).to_le_bytes());
            v.extend(d);
            v
        };
        let mut inner = atom(1011, &[0; 4]);
        inner.extend(atom(4008, b"Titolo"));
        inner.extend(atom(1011, &[0; 4]));
        inner.extend(atom(4008, b"Due"));
        let mut b = vec![0x0f, 0];
        b.extend(4080u16.to_le_bytes());
        b.extend((inner.len() as u32).to_le_bytes());
        b.extend(inner);
        let mut o = vec![];
        ppt_records(&b, 0, &mut o);
        assert_eq!(o, vec![vec!["Titolo".to_string()], vec!["Due".into()]]);
    }
}
