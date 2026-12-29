//! Anteprima di documenti, fogli e presentazioni senza bisogno di Microsoft Office.
//! I file vengono letti e impaginati qui; il risultato è vettoriale, quindi nitido a ogni zoom.
mod docx;
mod grid;
mod legacy;
mod pptx;

use std::sync::Mutex;
use crate::gfx::{rect, Rect};
use crate::image_data::ImageData;
use crate::util::Agile;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Graphics::DirectWrite::*;

pub struct DocPage {
    pub w: f32,
    pub h: f32,
    pub bg: u32,
    pub items: Vec<Item>,
}

pub struct Item {
    pub r: Rect,
    pub rot: f32,
    pub what: What,
}

pub enum Shape {
    Rect,
    Round(f32),
    Ellipse,
    /// Punti già in coordinate di pagina.
    Path(Vec<Seg>),
}

#[derive(Clone, Copy)]
pub enum Seg {
    Move(f32, f32),
    Line(f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    Close,
}

pub enum What {
    Shape { shape: Shape, fill: Option<(u32, f32)>, stroke: Option<(u32, f32)> },
    /// Immagine e ritaglio (sinistra, alto, destra, basso) in frazioni.
    Image(Arc<ImageData>, [f32; 4]),
    Text { layout: Agile<IDWriteTextLayout>, colors: Vec<(u32, u32, u32)>, color: u32 },
}

pub enum Loaded {
    Pages(Vec<DocPage>),
    /// Formato vecchio di cui recuperiamo solo il testo.
    TextOnly(Vec<DocPage>),
}

pub fn load(path: &Path, ext: &str) -> Result<Loaded, String> {
    let r = match ext {
        "docx" | "docm" | "dotx" => docx::load(path).map(Loaded::Pages),
        "pptx" | "pptm" | "ppsx" | "potx" => pptx::load(path).map(Loaded::Pages),
        "xls" | "xlsx" | "xlsm" | "xlsb" | "xltx" | "ods" => grid::workbook(path).map(Loaded::Pages),
        "csv" | "tsv" => grid::csv(path).map(Loaded::Pages),
        "odt" | "odp" => legacy::open_document(path).map(Loaded::TextOnly),
        "doc" | "dot" => legacy::doc(path).map(Loaded::TextOnly),
        "ppt" | "pps" => legacy::ppt(path).map(Loaded::TextOnly),
        "rtf" => legacy::rtf(path).map(Loaded::TextOnly),
        _ => Err("Formato non gestito".into()),
    };
    match r {
        // Un file .doc può essere in realtà un .docx rinominato, e viceversa.
        Err(e) if matches!(ext, "doc" | "dot") => docx::load(path).map(Loaded::Pages).or_else(|_| legacy::rtf(path).map(Loaded::TextOnly)).map_err(|_| e),
        Err(e) if matches!(ext, "ppt" | "pps") => pptx::load(path).map(Loaded::Pages).map_err(|_| e),
        Err(e) if matches!(ext, "docx" | "docm") => legacy::doc(path).map(Loaded::TextOnly).map_err(|_| e),
        r => r,
    }
}

// ---------------------------------------------------------------- pacchetti zip

pub struct Pack(zip::ZipArchive<std::io::BufReader<std::fs::File>>);

impl Pack {
    pub fn open(path: &Path) -> Result<Pack, String> {
        let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
        zip::ZipArchive::new(std::io::BufReader::new(f)).map(Pack).map_err(|_| "Il documento è danneggiato o protetto da password.".into())
    }

    pub fn bytes(&mut self, name: &str) -> Option<Vec<u8>> {
        let f = self.0.by_name(name.trim_start_matches('/')).ok()?;
        let mut v = vec![];
        // Limite contro gli archivi costruiti per esaurire la memoria.
        f.take(256 << 20).read_to_end(&mut v).ok()?;
        Some(v)
    }

    pub fn text(&mut self, name: &str) -> Option<String> {
        let b = self.bytes(name)?;
        let s = String::from_utf8_lossy(&b).into_owned();
        Some(s.trim_start_matches('\u{feff}').to_string())
    }

    /// Relazioni di una parte: id -> (tipo, destinazione).
    pub fn rels(&mut self, part: &str) -> Vec<(String, String, String)> {
        let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
        let Some(x) = self.text(&format!("{dir}/_rels/{file}.rels")) else { return vec![] };
        let Ok(d) = roxmltree::Document::parse(&x) else { return vec![] };
        d.descendants()
            .filter(|n| n.has_tag_name("Relationship") || n.tag_name().name() == "Relationship")
            .filter_map(|n| Some((n.attribute("Id")?.into(), n.attribute("Type")?.rsplit('/').next()?.into(), resolve(dir, n.attribute("Target")?))))
            .collect()
    }

    pub fn image(&mut self, name: &str) -> Option<Arc<ImageData>> {
        let b = self.bytes(name)?;
        crate::decode::from_memory(&b, Some((2400, 2400)), None).ok().map(Arc::new)
    }
}

fn resolve(dir: &str, target: &str) -> String {
    if let Some(t) = target.strip_prefix('/') {
        return t.into();
    }
    let mut v: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for p in target.split('/') {
        match p {
            ".." => {
                v.pop();
            }
            "." | "" => {}
            _ => v.push(p),
        }
    }
    v.join("/")
}

pub type Node<'a, 'b> = roxmltree::Node<'a, 'b>;

pub fn kid<'a, 'b>(n: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    n.children().find(|c| c.tag_name().name() == name)
}

/// Attributo cercato per nome locale, qualunque sia il prefisso.
pub fn attr<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == name).map(|a| a.value())
}

pub fn num(n: Node, name: &str) -> Option<f32> {
    attr(n, name)?.trim_end_matches('%').parse().ok()
}

pub fn hex(s: &str) -> Option<u32> {
    (s.len() == 6).then(|| u32::from_str_radix(s, 16).ok()).flatten()
}

// ---------------------------------------------------------------- testo formattato

#[derive(Clone, PartialEq)]
pub struct Style {
    pub font: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub under: bool,
    pub strike: bool,
    pub color: u32,
}

impl Default for Style {
    fn default() -> Self {
        Style { font: "Calibri".into(), size: 14.7, bold: false, italic: false, under: false, strike: false, color: 0 }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
    Justify,
}

pub fn align_of(s: &str) -> Align {
    match s {
        "center" | "ctr" => Align::Center,
        "right" | "end" | "r" => Align::Right,
        "both" | "distribute" | "just" => Align::Justify,
        _ => Align::Left,
    }
}

#[derive(Clone, Default)]
pub struct Rich {
    pub text: Vec<u16>,
    pub runs: Vec<(u32, u32, Style)>,
}

/// Il carattere del documento se è installato, altrimenti quello che gli somiglia di più.
fn family(dw: &IDWriteFactory, name: &str) -> Vec<u16> {
    static SEEN: Mutex<Vec<(String, Vec<u16>)>> = Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(f) = seen.iter().find(|f| f.0 == name) {
        return f.1.clone();
    }
    let l = name.to_lowercase();
    let has = |w: &[&str]| w.iter().any(|w| l.contains(w));
    let like: &[&str] = if has(&["mono", "courier", "consol", "code"]) {
        &["Consolas", "Courier New"]
    } else if !has(&["sans"]) && has(&["serif", "times", "cambria", "georgia", "garamond", "roman", "palatino", "book"]) {
        &["Cambria", "Times New Roman"]
    } else {
        &["Calibri", "Arial"]
    };
    let f = crate::gfx::pick_family(dw, &[&[name], like, &["Segoe UI", "Tahoma"]].concat());
    seen.push((name.into(), f.clone()));
    f
}

impl Rich {
    pub fn push(&mut self, s: &str, st: &Style) {
        let a = self.text.len() as u32;
        self.text.extend(s.encode_utf16());
        let n = self.text.len() as u32 - a;
        match self.runs.last_mut() {
            Some(l) if l.2 == *st => l.1 += n,
            _ => self.runs.push((a, n, st.clone())),
        }
    }

    pub fn is_blank(&self) -> bool {
        self.text.iter().all(|c| matches!(*c, 32 | 9 | 10 | 13 | 0xa0))
    }

    /// Parte dal carattere `at` in poi (per spezzare un paragrafo su due pagine).
    pub fn tail(&self, at: u32) -> Rich {
        let runs = self.runs.iter().filter(|r| r.0 + r.1 > at).map(|r| {
            let a = r.0.max(at);
            (a - at, r.0 + r.1 - a, r.2.clone())
        });
        Rich { text: self.text[at as usize..].to_vec(), runs: runs.collect() }
    }

    pub fn head(&self, at: u32) -> Rich {
        let runs = self.runs.iter().filter(|r| r.0 < at).map(|r| (r.0, r.1.min(at - r.0), r.2.clone()));
        Rich { text: self.text[..at as usize].to_vec(), runs: runs.collect() }
    }

    pub fn layout(&self, dw: &IDWriteFactory, w: f32, al: Align, spacing: f32) -> Option<IDWriteTextLayout> {
        let base = self.runs.first().map(|r| r.2.clone()).unwrap_or_default();
        unsafe {
            let f = dw
                .CreateTextFormat(
                    PCWSTR(family(dw, &base.font).as_ptr()),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    base.size.clamp(1.0, 2000.0),
                    w!("it-IT"),
                )
                .ok()?;
            let _ = f.SetTextAlignment(match al {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
                Align::Justify => DWRITE_TEXT_ALIGNMENT_JUSTIFIED,
            });
            let _ = f.SetIncrementalTabStop(48.0);
            let l = dw.CreateTextLayout(&self.text, &f, w.max(1.0), 1e6).ok()?;
            for (a, n, s) in &self.runs {
                let r = DWRITE_TEXT_RANGE { startPosition: *a, length: *n };
                let _ = l.SetFontFamilyName(PCWSTR(family(dw, &s.font).as_ptr()), r);
                let _ = l.SetFontSize(s.size.clamp(1.0, 2000.0), r);
                if s.bold {
                    let _ = l.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, r);
                }
                if s.italic {
                    let _ = l.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, r);
                }
                if s.under {
                    let _ = l.SetUnderline(true, r);
                }
                if s.strike {
                    let _ = l.SetStrikethrough(true, r);
                }
            }
            if (spacing - 1.0).abs() > 0.01 {
                if let Ok(l3) = l.cast::<IDWriteTextLayout3>() {
                    let sp = DWRITE_LINE_SPACING { method: DWRITE_LINE_SPACING_METHOD_PROPORTIONAL, height: spacing, baseline: spacing, ..Default::default() };
                    let _ = l3.SetLineSpacing(&sp);
                }
            }
            Some(l)
        }
    }

    pub fn item(&self, l: IDWriteTextLayout, x: f32, y: f32) -> Item {
        let (w, h) = crate::gfx::metrics(&l);
        let color = self.runs.first().map(|r| r.2.color).unwrap_or(0);
        let colors = self.runs.iter().filter(|r| r.2.color != color).map(|r| (r.0, r.1, r.2.color)).collect();
        Item { r: rect(x, y, w, h), rot: 0.0, what: What::Text { layout: Agile(l), colors, color } }
    }
}

pub fn box_item(r: Rect, fill: Option<u32>, stroke: Option<(u32, f32)>) -> Item {
    Item { r, rot: 0.0, what: What::Shape { shape: Shape::Rect, fill: fill.map(|c| (c, 1.0)), stroke } }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_and_split() {
        assert_eq!(resolve("ppt/slides", "../media/a.png"), "ppt/media/a.png");
        assert_eq!(resolve("word", "/word/x.xml"), "word/x.xml");
        let mut r = Rich::default();
        let b = Style { bold: true, ..Default::default() };
        r.push("abc", &Style::default());
        r.push("def", &b);
        let (h, t) = (r.head(4), r.tail(4));
        assert_eq!((h.text.len(), h.runs.len(), h.runs[1].1), (4, 2, 1));
        assert_eq!((t.text.len(), t.runs.len(), t.runs[0].0, t.runs[0].1), (2, 1, 0, 2));
    }
}
