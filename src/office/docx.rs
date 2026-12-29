//! Word: stili, elenchi, tabelle e immagini, impaginati sul formato di pagina del documento.
use super::*;
use crate::gfx::{dwrite, metrics};
use std::collections::HashMap;

const TW: f32 = 96.0 / 1440.0; // twip -> DIP
const EMU: f32 = 96.0 / 914400.0;

#[derive(Clone)]
pub(super) struct Para {
    pub align: Align,
    pub before: f32,
    pub after: f32,
    pub line: f32,
    pub left: f32,
    pub right: f32,
    pub first: f32,
    pub break_before: bool,
    pub num: Option<(String, usize)>,
}

impl Default for Para {
    fn default() -> Self {
        Para { align: Align::Left, before: 0.0, after: 0.0, line: 1.0, left: 0.0, right: 0.0, first: 0.0, break_before: false, num: None }
    }
}

pub(super) enum Block {
    Para(Rich, Para, Option<Rich>),
    Image(Arc<ImageData>, f32, f32, Para),
    Table(Vec<Row>, bool),
    Break,
}

pub(super) struct Row {
    cells: Vec<(f32, Option<u32>, Vec<Block>)>,
    height: f32,
}

struct Ctx<'a> {
    pack: &'a mut Pack,
    rels: HashMap<String, String>,
    styles: HashMap<String, (Style, Para)>,
    def: (Style, Para),
    def_style: Option<String>,
    fonts: (String, String),
    nums: HashMap<(String, usize), (String, String, f32, f32)>,
    counts: HashMap<(String, usize), u32>,
}

pub(super) fn load(path: &Path) -> Result<Vec<DocPage>, String> {
    let bad = || "Documento Word non leggibile.".to_string();
    let mut pack = Pack::open(path)?;
    let main = pack.rels("").into_iter().find(|r| r.1 == "officeDocument").map(|r| r.2).unwrap_or("word/document.xml".into());
    let xml = pack.text(&main).ok_or_else(bad)?;
    let doc = roxmltree::Document::parse(&xml).map_err(|_| bad())?;
    let body = kid(doc.root_element(), "body").ok_or_else(bad)?;
    let rels = pack.rels(&main);
    let find = |t: &str| rels.iter().find(|r| r.1 == t).map(|r| r.2.clone());
    let theme = find("theme").and_then(|t| pack.text(&t));
    let styles = find("styles").and_then(|t| pack.text(&t));
    let numbering = find("numbering").and_then(|t| pack.text(&t));
    let mut c = Ctx {
        pack: &mut pack,
        rels: rels.iter().map(|r| (r.0.clone(), r.2.clone())).collect(),
        styles: HashMap::new(),
        def: (Style { font: "Times New Roman".into(), size: 10.0 * 96.0 / 72.0, ..Default::default() }, Para::default()),
        def_style: None,
        fonts: ("Calibri".into(), "Calibri Light".into()),
        nums: HashMap::new(),
        counts: HashMap::new(),
    };
    if let Some(d) = theme.as_deref().and_then(|t| roxmltree::Document::parse(t).ok()) {
        let f = |n: &str| d.descendants().find(|x| x.tag_name().name() == n).and_then(|x| kid(x, "latin")).and_then(|x| attr(x, "typeface")).map(String::from);
        c.fonts = (f("minorFont").unwrap_or(c.fonts.0), f("majorFont").unwrap_or(c.fonts.1));
    }
    if let Some(d) = numbering.as_deref().and_then(|t| roxmltree::Document::parse(t).ok()) {
        c.numbering(d.root_element());
    }
    if let Some(d) = styles.as_deref().and_then(|t| roxmltree::Document::parse(t).ok()) {
        c.read_styles(d.root_element());
    }
    let sect = kid(body, "sectPr");
    let g = |tag: &str, a: &str, dflt: f32| sect.and_then(|s| kid(s, tag)).and_then(|n| num(n, a)).unwrap_or(dflt).abs() * TW;
    let (pw, ph) = (g("pgSz", "w", 11906.0).max(100.0), g("pgSz", "h", 16838.0).max(100.0));
    let m = [g("pgMar", "left", 1134.0), g("pgMar", "top", 1417.0), g("pgMar", "right", 1134.0), g("pgMar", "bottom", 1134.0)];
    let (hy, fy) = (g("pgMar", "header", 708.0), g("pgMar", "footer", 708.0));
    let w = (pw - m[0] - m[2]).max(50.0);
    let blocks = c.blocks(body, w);

    // Intestazione e piè di pagina predefiniti, uguali su ogni pagina.
    let mut part = |tag: &str| -> Vec<Block> {
        let id = sect.and_then(|s| {
            let mut v: Vec<_> = s.children().filter(|n| n.tag_name().name() == tag).collect();
            v.sort_by_key(|n| attr(*n, "type") != Some("default"));
            v.first().and_then(|n| attr(*n, "id")).map(String::from)
        });
        let Some(p) = id.and_then(|i| c.rels.get(&i).cloned()) else { return vec![] };
        let Some(x) = c.pack.text(&p) else { return vec![] };
        let Ok(d) = roxmltree::Document::parse(&x) else { return vec![] };
        let r = c.pack.rels(&p).into_iter().map(|r| (r.0, r.2)).collect();
        let old = std::mem::replace(&mut c.rels, r);
        let b = c.blocks(d.root_element(), w);
        c.rels = old;
        b
    };
    let (head, foot) = (part("headerReference"), part("footerReference"));
    let dw = dwrite().map_err(|e| e.to_string())?;
    let mut pages = flow(&dw, blocks, (pw, ph), m);
    for p in &mut pages {
        let (mut it, _) = stack(&dw, &head, w);
        shift(&mut it, m[0], hy);
        p.items.append(&mut it);
        let (mut it, h) = stack(&dw, &foot, w);
        shift(&mut it, m[0], ph - fy - h);
        p.items.append(&mut it);
    }
    Ok(pages)
}

pub(super) fn shift(items: &mut [Item], dx: f32, dy: f32) {
    for i in items {
        i.r.x += dx;
        i.r.y += dy;
    }
}

/// Distribuisce i blocchi sulle pagine.
pub(super) fn flow(dw: &IDWriteFactory, blocks: Vec<Block>, (pw, ph): (f32, f32), m: [f32; 4]) -> Vec<DocPage> {
    let new = || DocPage { w: pw, h: ph, bg: 0xffffff, items: vec![] };
    let (x0, top, bottom) = (m[0], m[1], (ph - m[3]).max(m[1] + 50.0));
    let w = (pw - m[0] - m[2]).max(50.0);
    let mut pages = vec![new()];
    let mut y = top;
    for b in blocks {
        if pages.len() > 400 {
            break;
        }
        match b {
            Block::Break => {
                pages.push(new());
                y = top;
            }
            Block::Para(mut r, p, mark) => {
                if p.break_before && y > top {
                    pages.push(new());
                    y = top;
                }
                if y > top {
                    y += p.before;
                }
                let mut mark = mark;
                loop {
                    let Some(l) = para_layout(dw, &r, &p, w) else { break };
                    let h = metrics(&l).1;
                    let avail = bottom - y;
                    if h <= avail + 1.0 || (y <= top && h <= avail) {
                        place(dw, pages.last_mut().unwrap(), &r, l, &p, mark.take(), x0, y);
                        y += h + p.after;
                        break;
                    }
                    // Quante righe stanno ancora in questa pagina?
                    let mut n = 0;
                    let mut lm = vec![DWRITE_LINE_METRICS::default(); 4096];
                    unsafe {
                        let _ = l.GetLineMetrics(Some(&mut lm), &mut n);
                    }
                    let (mut acc, mut chars, mut lines) = (0.0, 0, 0);
                    for q in &lm[..(n as usize).min(lm.len())] {
                        if acc + q.height > avail {
                            break;
                        }
                        acc += q.height;
                        chars += q.length;
                        lines += 1;
                    }
                    if lines == 0 && y <= top {
                        // Riga più alta della pagina: la si mette comunque.
                        place(dw, pages.last_mut().unwrap(), &r, l, &p, mark.take(), x0, y);
                        y = bottom;
                        break;
                    }
                    if lines > 0 && (chars as usize) < r.text.len() {
                        let h = r.head(chars);
                        if let Some(l) = para_layout(dw, &h, &p, w) {
                            place(dw, pages.last_mut().unwrap(), &h, l, &p, mark.take(), x0, y);
                        }
                        r = r.tail(chars);
                    }
                    pages.push(new());
                    y = top;
                    if pages.len() > 400 {
                        break;
                    }
                }
            }
            Block::Image(im, iw, ih, p) => {
                let k = (w / iw).min((bottom - top) / ih).min(1.0);
                let (iw, ih) = (iw * k, ih * k);
                if y + ih > bottom && y > top {
                    pages.push(new());
                    y = top;
                }
                let x = x0 + image_x(&p, w, iw);
                pages.last_mut().unwrap().items.push(Item { r: rect(x, y, iw, ih), rot: 0.0, what: What::Image(im, [0.0; 4]) });
                y += ih + p.after;
            }
            Block::Table(rows, lines) => {
                for r in rows {
                    let (mut it, h) = row(dw, &r, lines);
                    if y + h > bottom && y > top {
                        pages.push(new());
                        y = top;
                    }
                    shift(&mut it, x0, y);
                    pages.last_mut().unwrap().items.append(&mut it);
                    y += h;
                }
            }
        }
    }
    // Un'interruzione finale non deve lasciare una pagina bianca.
    while pages.len() > 1 && pages.last().is_some_and(|p| p.items.is_empty()) {
        pages.pop();
    }
    pages
}

fn image_x(p: &Para, w: f32, iw: f32) -> f32 {
    match p.align {
        Align::Center => (w - iw) / 2.0,
        Align::Right => w - iw,
        _ => p.left.min((w - iw).max(0.0)),
    }
}

fn para_layout(dw: &IDWriteFactory, r: &Rich, p: &Para, w: f32) -> Option<IDWriteTextLayout> {
    r.layout(dw, w - p.left - p.right, p.align, p.line)
}

#[allow(clippy::too_many_arguments)]
fn place(dw: &IDWriteFactory, pg: &mut DocPage, r: &Rich, l: IDWriteTextLayout, p: &Para, mark: Option<Rich>, x: f32, y: f32) {
    if let Some(m) = mark {
        if let Some(ml) = m.layout(dw, 200.0, Align::Left, p.line) {
            let back = if p.first < -1.0 { -p.first } else { 20.0 };
            pg.items.push(m.item(ml, x + (p.left - back).max(0.0), y));
        }
    }
    pg.items.push(r.item(l, x + p.left, y));
}

/// Impila blocchi senza salti di pagina (celle, intestazioni).
fn stack(dw: &IDWriteFactory, blocks: &[Block], w: f32) -> (Vec<Item>, f32) {
    let mut pg = DocPage { w, h: 0.0, bg: 0, items: vec![] };
    let mut y = 0.0;
    for b in blocks {
        match b {
            Block::Para(r, p, m) => {
                let Some(l) = para_layout(dw, r, p, w) else { continue };
                if y > 0.0 {
                    y += p.before;
                }
                let h = metrics(&l).1;
                place(dw, &mut pg, r, l, p, m.clone(), 0.0, y);
                y += h + p.after;
            }
            Block::Image(im, iw, ih, p) => {
                let k = (w / iw).min(1.0);
                pg.items.push(Item { r: rect(image_x(p, w, iw * k), y, iw * k, ih * k), rot: 0.0, what: What::Image(im.clone(), [0.0; 4]) });
                y += ih * k + p.after;
            }
            Block::Table(rows, lines) => {
                for r in rows {
                    let (mut it, h) = row(dw, r, *lines);
                    shift(&mut it, 0.0, y);
                    pg.items.append(&mut it);
                    y += h;
                }
            }
            Block::Break => {}
        }
    }
    (pg.items, y)
}

fn row(dw: &IDWriteFactory, r: &Row, lines: bool) -> (Vec<Item>, f32) {
    let cells: Vec<_> = r.cells.iter().map(|c| stack(dw, &c.2, (c.0 - 14.0).max(8.0))).collect();
    let h = cells.iter().map(|c| c.1).fold(r.height, f32::max) + 2.0;
    let (mut out, mut x) = (vec![], 0.0);
    for ((w, fill, _), (mut it, _)) in r.cells.iter().zip(cells) {
        if fill.is_some() || lines {
            out.push(box_item(rect(x, 0.0, *w, h), *fill, lines.then_some((0x808080, 0.75))));
        }
        shift(&mut it, x + 7.0, 1.0);
        out.append(&mut it);
        x += w;
    }
    (out, h)
}

fn on(n: Node) -> bool {
    !matches!(attr(n, "val"), Some("0" | "false" | "none" | "off"))
}

impl Ctx<'_> {
    fn read_styles(&mut self, root: Node) {
        if let Some(d) = kid(root, "docDefaults") {
            let r = kid(d, "rPrDefault").and_then(|n| kid(n, "rPr"));
            let p = kid(d, "pPrDefault").and_then(|n| kid(n, "pPr"));
            let (mut s, mut q) = self.def.clone();
            self.rpr(r, &mut s);
            self.ppr(p, &mut q);
            self.def = (s, q);
        }
        let all: HashMap<&str, Node> = root.children().filter(|n| n.tag_name().name() == "style").filter_map(|n| Some((attr(n, "styleId")?, n))).collect();
        for (id, n) in &all {
            if attr(*n, "type") == Some("paragraph") && attr(*n, "default") == Some("1") {
                self.def_style = Some(id.to_string());
            }
            // Catena basedOn, dalla radice in giù.
            let mut chain = vec![*n];
            while let Some(b) = kid(chain[chain.len() - 1], "basedOn").and_then(|b| attr(b, "val")).and_then(|b| all.get(b)) {
                if chain.len() > 20 {
                    break;
                }
                chain.push(*b);
            }
            let (mut s, mut p) = self.def.clone();
            for c in chain.iter().rev() {
                self.rpr(kid(*c, "rPr"), &mut s);
                self.ppr(kid(*c, "pPr"), &mut p);
            }
            self.styles.insert(id.to_string(), (s, p));
        }
    }

    fn numbering(&mut self, root: Node) {
        let abs: HashMap<&str, Node> = root.children().filter(|n| n.tag_name().name() == "abstractNum").filter_map(|n| Some((attr(n, "abstractNumId")?, n))).collect();
        for n in root.children().filter(|n| n.tag_name().name() == "num") {
            let (Some(id), Some(a)) = (attr(n, "numId"), kid(n, "abstractNumId").and_then(|a| attr(a, "val")).and_then(|a| abs.get(a))) else { continue };
            for l in a.children().filter(|l| l.tag_name().name() == "lvl") {
                let v = |t: &str| kid(l, t).and_then(|x| attr(x, "val")).unwrap_or("").to_string();
                let ind = kid(l, "pPr").and_then(|p| kid(p, "ind"));
                let g = |a: &str| ind.and_then(|i| num(i, a)).unwrap_or(0.0) * TW;
                let lv = attr(l, "ilvl").and_then(|x| x.parse().ok()).unwrap_or(0);
                self.nums.insert((id.into(), lv), (v("numFmt"), v("lvlText"), g("left") + g("start"), g("firstLine") - g("hanging")));
            }
        }
    }

    fn rpr(&self, n: Option<Node>, s: &mut Style) {
        for c in n.into_iter().flat_map(|n| n.children()) {
            match c.tag_name().name() {
                "b" => s.bold = on(c),
                "i" => s.italic = on(c),
                "u" => s.under = on(c),
                "strike" => s.strike = on(c),
                "sz" => s.size = num(c, "val").unwrap_or(22.0) / 2.0 * 96.0 / 72.0,
                "color" => s.color = attr(c, "val").and_then(hex).unwrap_or(0),
                "rFonts" => {
                    if let Some(t) = attr(c, "asciiTheme") {
                        s.font = if t.starts_with("major") { self.fonts.1.clone() } else { self.fonts.0.clone() };
                    } else if let Some(f) = attr(c, "ascii") {
                        s.font = f.into();
                    }
                }
                _ => {}
            }
        }
    }

    fn ppr(&self, n: Option<Node>, p: &mut Para) {
        for c in n.into_iter().flat_map(|n| n.children()) {
            match c.tag_name().name() {
                "jc" => p.align = align_of(attr(c, "val").unwrap_or("")),
                "pageBreakBefore" => p.break_before = on(c),
                "spacing" => {
                    if let Some(v) = num(c, "before") {
                        p.before = v * TW;
                    }
                    if let Some(v) = num(c, "after") {
                        p.after = v * TW;
                    }
                    if let (Some(v), None | Some("auto")) = (num(c, "line"), attr(c, "lineRule")) {
                        p.line = (v / 240.0).clamp(0.5, 5.0);
                    }
                }
                "ind" => {
                    if let Some(v) = num(c, "left").or(num(c, "start")) {
                        p.left = v * TW;
                    }
                    if let Some(v) = num(c, "right").or(num(c, "end")) {
                        p.right = v * TW;
                    }
                    if let Some(v) = num(c, "hanging") {
                        p.first = -v * TW;
                    } else if let Some(v) = num(c, "firstLine") {
                        p.first = v * TW;
                    }
                }
                "numPr" => {
                    let id = kid(c, "numId").and_then(|x| attr(x, "val")).map(String::from).or(p.num.clone().map(|n| n.0));
                    let lv = kid(c, "ilvl").and_then(|x| attr(x, "val")).and_then(|x| x.parse().ok()).unwrap_or(0);
                    p.num = id.filter(|i| i != "0").map(|i| (i, lv));
                    if let Some(d) = p.num.as_ref().and_then(|k| self.nums.get(k)) {
                        (p.left, p.first) = (d.2, d.3);
                    }
                }
                _ => {}
            }
        }
    }

    fn blocks(&mut self, n: Node, w: f32) -> Vec<Block> {
        let mut v = vec![];
        for c in n.children() {
            match c.tag_name().name() {
                "p" => self.para(c, &mut v),
                "tbl" => {
                    let t = self.table(c, w);
                    v.push(t);
                }
                "sdt" => {
                    if let Some(s) = kid(c, "sdtContent") {
                        v.extend(self.blocks(s, w));
                    }
                }
                "customXml" | "ins" => v.extend(self.blocks(c, w)),
                _ => {}
            }
        }
        v
    }

    fn mark(&mut self, p: &Para, s: &Style) -> Option<Rich> {
        let (id, lv) = p.num.clone()?;
        let (fmt, text, ..) = self.nums.get(&(id.clone(), lv))?.clone();
        *self.counts.entry((id.clone(), lv)).or_insert(0) += 1;
        for d in lv + 1..9 {
            self.counts.remove(&(id.clone(), d));
        }
        let t = if fmt == "bullet" {
            match text.chars().next() {
                Some('o') => "◦".to_string(),
                Some('\u{f0a7}') => "▪".into(),
                Some(c) if (c as u32) < 0xe000 => text,
                _ => "•".into(),
            }
        } else {
            let mut t = text;
            for d in 0..=lv {
                let n = *self.counts.get(&(id.clone(), d)).unwrap_or(&1);
                let f = self.nums.get(&(id.clone(), d)).map(|x| x.0.as_str()).unwrap_or("decimal");
                t = t.replace(&format!("%{}", d + 1), &number(n, f));
            }
            t
        };
        let mut r = Rich::default();
        r.push(&t, &Style { under: false, ..s.clone() });
        Some(r)
    }

    fn para(&mut self, n: Node, out: &mut Vec<Block>) {
        let ppr = kid(n, "pPr");
        let sid = ppr.and_then(|p| kid(p, "pStyle")).and_then(|s| attr(s, "val")).map(String::from).or(self.def_style.clone());
        let (st, mut p) = sid.and_then(|s| self.styles.get(&s).cloned()).unwrap_or(self.def.clone());
        self.ppr(ppr, &mut p);
        let mut r = Rich::default();
        let mut extra = vec![];
        self.runs(n, &st, &mut r, &mut extra);
        let only_images = r.is_blank() && !extra.is_empty();
        if !only_images {
            let blank = r.is_blank();
            if r.text.is_empty() {
                let mut s = st.clone();
                self.rpr(ppr.and_then(|p| kid(p, "rPr")), &mut s);
                r.push(" ", &s);
            }
            let mark = if blank { None } else { self.mark(&p, &r.runs[0].2) };
            if p.first > 1.0 && mark.is_none() && !blank {
                // Rientro della prima riga reso con spazi unificatori.
                let sp = r.runs[0].2.size * 0.25;
                let pad: Vec<u16> = vec![0xa0; (p.first / sp).round() as usize];
                let k = pad.len() as u32;
                r.text.splice(0..0, pad);
                r.runs.iter_mut().for_each(|x| x.0 += k);
                r.runs[0].0 = 0;
                r.runs[0].1 += k;
            }
            out.push(Block::Para(r, p.clone(), mark));
        }
        for b in extra {
            match b {
                Block::Image(i, w, h, _) => out.push(Block::Image(i, w, h, p.clone())),
                b => out.push(b),
            }
        }
        // Una sezione che finisce qui comincia, di norma, su una pagina nuova.
        if let Some(s) = ppr.and_then(|p| kid(p, "sectPr")) {
            if kid(s, "type").and_then(|t| attr(t, "val")) != Some("continuous") {
                out.push(Block::Break);
            }
        }
    }

    fn runs(&mut self, n: Node, st: &Style, r: &mut Rich, extra: &mut Vec<Block>) {
        for c in n.children() {
            match c.tag_name().name() {
                "r" => {
                    let rp = kid(c, "rPr");
                    let mut s = st.clone();
                    if let Some(cs) = rp.and_then(|x| kid(x, "rStyle")).and_then(|x| attr(x, "val")).and_then(|x| self.styles.get(x)) {
                        // Dallo stile carattere si prende solo ciò che differisce dal predefinito.
                        let (cs, d) = (&cs.0, &self.def.0);
                        if cs.color != d.color {
                            s.color = cs.color;
                        }
                        s.bold |= cs.bold;
                        s.italic |= cs.italic;
                        s.under |= cs.under;
                        if cs.size != d.size {
                            s.size = cs.size;
                        }
                    }
                    self.rpr(rp, &mut s);
                    let caps = rp.and_then(|x| kid(x, "caps")).is_some_and(on);
                    if rp.and_then(|x| kid(x, "vanish")).is_some_and(on) {
                        continue;
                    }
                    self.run(c, &s, caps, r, extra);
                }
                "hyperlink" | "ins" | "smartTag" | "fldSimple" => self.runs(c, st, r, extra),
                "sdt" => {
                    if let Some(x) = kid(c, "sdtContent") {
                        self.runs(x, st, r, extra);
                    }
                }
                _ => {}
            }
        }
    }

    fn run(&mut self, c: Node, s: &Style, caps: bool, r: &mut Rich, extra: &mut Vec<Block>) {
        for t in c.children() {
            match t.tag_name().name() {
                "t" => {
                    let x = t.text().unwrap_or("");
                    r.push(&if caps { x.to_uppercase() } else { x.into() }, s)
                }
                "tab" => r.push("\t", s),
                "br" if attr(t, "type") == Some("page") => extra.push(Block::Break),
                "br" | "cr" => r.push("\n", s),
                "noBreakHyphen" => r.push("-", s),
                "sym" => r.push("•", s),
                "drawing" | "pict" | "object" => self.drawing(t, extra),
                "AlternateContent" => {
                    if let Some(ch) = kid(t, "Choice") {
                        self.run(ch, s, caps, r, extra);
                    }
                }
                _ => {}
            }
        }
    }

    fn drawing(&mut self, t: Node, extra: &mut Vec<Block>) {
        if let Some(tx) = t.descendants().find(|x| x.tag_name().name() == "txbxContent") {
            extra.extend(self.blocks(tx, 300.0));
        }
        let Some(b) = t.descendants().find(|x| matches!(x.tag_name().name(), "blip" | "imagedata")) else { return };
        let Some(im) = attr(b, "embed").or(attr(b, "id")).and_then(|i| self.rels.get(i).cloned()).and_then(|p| self.pack.image(&p)) else { return };
        let ex = t.descendants().find(|x| x.tag_name().name() == "extent");
        let (w, h) = match ex.and_then(|e| Some((num(e, "cx")? * EMU, num(e, "cy")? * EMU))) {
            Some(x) if x.0 > 0.0 && x.1 > 0.0 => x,
            _ => (im.fw as f32, im.fh as f32),
        };
        extra.push(Block::Image(im, w, h, Para::default()));
    }

    fn table(&mut self, n: Node, w: f32) -> Block {
        let mut cols: Vec<f32> =
            kid(n, "tblGrid").into_iter().flat_map(|g| g.children()).filter(|c| c.tag_name().name() == "gridCol").map(|c| num(c, "w").unwrap_or(0.0) * TW).collect();
        let sum: f32 = cols.iter().sum();
        if sum > w {
            cols.iter_mut().for_each(|c| *c *= w / sum);
        }
        let pr = kid(n, "tblPr");
        let styled = pr.and_then(|p| kid(p, "tblStyle")).and_then(|s| attr(s, "val")).is_some_and(|s| !s.contains("Normal"));
        let lines = match pr.and_then(|p| kid(p, "tblBorders")) {
            Some(b) => b.children().filter(|x| x.is_element()).any(|x| !matches!(attr(x, "val"), Some("nil" | "none"))),
            None => styled,
        };
        let mut rows = vec![];
        for tr in n.children().filter(|c| c.tag_name().name() == "tr") {
            let mut cells = vec![];
            let mut i = 0;
            for tc in tr.children().filter(|c| c.tag_name().name() == "tc") {
                let tp = kid(tc, "tcPr");
                let span = tp.and_then(|p| kid(p, "gridSpan")).and_then(|x| num(x, "val")).unwrap_or(1.0).max(1.0) as usize;
                let cw: f32 = cols.iter().skip(i).take(span).sum();
                let cw = if cw > 1.0 { cw } else { tp.and_then(|p| kid(p, "tcW")).and_then(|x| num(x, "w")).map(|x| x * TW).unwrap_or(100.0).min(w) };
                i += span;
                let fill = tp.and_then(|p| kid(p, "shd")).and_then(|x| attr(x, "fill")).and_then(hex);
                cells.push((cw, fill, self.blocks(tc, cw)));
            }
            let height = kid(tr, "trPr").and_then(|p| kid(p, "trHeight")).and_then(|x| num(x, "val")).unwrap_or(0.0) * TW;
            rows.push(Row { cells, height });
        }
        Block::Table(rows, lines)
    }
}

fn number(n: u32, fmt: &str) -> String {
    match fmt {
        "lowerLetter" | "upperLetter" => {
            let c = (b'a' + ((n.max(1) - 1) % 26) as u8) as char;
            if fmt.starts_with('u') { c.to_ascii_uppercase().to_string() } else { c.to_string() }
        }
        "lowerRoman" | "upperRoman" => {
            let (mut n, mut s) = (n, String::new());
            for (v, t) in [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
                while n >= v {
                    s += t;
                    n -= v;
                }
            }
            if fmt.starts_with('u') { s.to_uppercase() } else { s }
        }
        "none" => String::new(),
        _ => n.to_string(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn numbers() {
        assert_eq!(super::number(14, "upperRoman"), "XIV");
        assert_eq!(super::number(3, "lowerLetter"), "c");
        assert_eq!(super::number(7, "decimal"), "7");
    }
}
