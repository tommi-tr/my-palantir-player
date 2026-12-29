//! PowerPoint: ogni diapositiva con sfondi, forme, testi, immagini e tabelle,
//! ereditando posizioni e stili da layout e master.
use super::*;
use crate::gfx::{dwrite, metrics};
use std::collections::HashMap;

const EMU: f32 = 96.0 / 914400.0;
const PT: f32 = 96.0 / 72.0;

pub(super) fn load(path: &Path) -> Result<Vec<DocPage>, String> {
    let bad = || "Presentazione non leggibile.".to_string();
    let mut pack = Pack::open(path)?;
    let main = pack.rels("").into_iter().find(|r| r.1 == "officeDocument").map(|r| r.2).unwrap_or("ppt/presentation.xml".into());
    let x = pack.text(&main).ok_or_else(bad)?;
    let d = roxmltree::Document::parse(&x).map_err(|_| bad())?;
    let rels: HashMap<_, _> = pack.rels(&main).into_iter().map(|r| (r.0, r.2)).collect();
    let sz = kid(d.root_element(), "sldSz").ok_or_else(bad)?;
    let (w, h) = (num(sz, "cx").unwrap_or(12192000.0) * EMU, num(sz, "cy").unwrap_or(6858000.0) * EMU);
    let dw = dwrite().map_err(|e| e.to_string())?;
    let ids: Vec<String> = kid(d.root_element(), "sldIdLst")
        .into_iter()
        .flat_map(|l| l.children())
        // Tra "id" e "r:id" serve quello con lo spazio dei nomi.
        .filter_map(|s| s.attributes().find(|a| a.name() == "id" && a.namespace().is_some()).map(|a| a.value().to_string()))
        .collect();
    let mut pages = vec![];
    let mut images = HashMap::new();
    for id in ids.iter().take(400) {
        let Some(part) = rels.get(id) else { continue };
        pages.push(slide(&mut pack, &dw, part, (w, h), &mut images).unwrap_or(DocPage { w, h, bg: 0xffffff, items: vec![] }));
    }
    if pages.is_empty() {
        return Err("La presentazione è vuota.".into());
    }
    Ok(pages)
}

type Images = HashMap<String, Option<Arc<ImageData>>>;

struct Part<'a, 'b> {
    root: Node<'a, 'b>,
    rels: &'a [(String, String, String)],
}

struct Cx<'a> {
    pack: &'a mut Pack,
    images: &'a mut Images,
    dw: &'a IDWriteFactory,
    scheme: HashMap<String, u32>,
    fonts: (String, String),
    out: Vec<Item>,
}

fn slide(pack: &mut Pack, dw: &IDWriteFactory, part: &str, (w, h): (f32, f32), images: &mut Images) -> Option<DocPage> {
    let next = |pack: &mut Pack, p: &str, ty: &str| {
        let r = pack.rels(p);
        let t = r.iter().find(|x| x.1 == ty).map(|x| x.2.clone());
        (r, t)
    };
    let sx = pack.text(part)?;
    let (srel, lp) = next(pack, part, "slideLayout");
    let lx = lp.as_ref().and_then(|p| pack.text(p)).unwrap_or("<x/>".into());
    let (lrel, mp) = lp.map(|p| next(pack, &p, "slideMaster")).unwrap_or_default();
    let mx = mp.as_ref().and_then(|p| pack.text(p)).unwrap_or("<x/>".into());
    let (mrel, tp) = mp.map(|p| next(pack, &p, "theme")).unwrap_or_default();
    let tx = tp.and_then(|p| pack.text(&p)).unwrap_or("<x/>".into());
    let (sd, ld, md, td) = (parse(&sx)?, parse(&lx)?, parse(&mx)?, parse(&tx)?);

    let mut scheme = HashMap::new();
    if let Some(c) = td.descendants().find(|n| n.tag_name().name() == "clrScheme") {
        for n in c.children().filter(|n| n.is_element()) {
            if let Some(v) = n.first_element_child().and_then(|x| attr(x, "lastClr").or(attr(x, "val"))).and_then(hex) {
                scheme.insert(n.tag_name().name().to_string(), v);
            }
        }
    }
    let map = md.descendants().find(|n| n.tag_name().name() == "clrMap");
    for (k, d) in [("bg1", "lt1"), ("tx1", "dk1"), ("bg2", "lt2"), ("tx2", "dk2")] {
        let t = map.and_then(|m| attr(m, k)).unwrap_or(d);
        let dflt = if k.starts_with("bg") { 0xffffff } else { 0 };
        let v = scheme.get(t).copied().unwrap_or(dflt);
        scheme.insert(k.into(), v);
    }
    let font = |t: &str| {
        let n = td.descendants().find(|n| n.tag_name().name() == t).and_then(|n| kid(n, "latin")).and_then(|n| attr(n, "typeface"));
        n.unwrap_or("Calibri").to_string()
    };
    let fonts = (font("minorFont"), font("majorFont"));
    let mut cx = Cx { pack, images, dw, scheme, fonts, out: vec![] };
    let chain = [Part { root: sd.root_element(), rels: &srel }, Part { root: ld.root_element(), rels: &lrel }, Part { root: md.root_element(), rels: &mrel }];

    let mut bg = 0xffffff;
    for p in &chain {
        let Some(b) = kid(p.root, "cSld").and_then(|c| kid(c, "bg")) else { continue };
        if let Some(pr) = kid(b, "bgPr") {
            if let Some(c) = cx.fill(pr, None).flatten() {
                bg = c.0;
            } else if let Some(im) = kid(pr, "blipFill").and_then(|f| cx.blip(f, p.rels)) {
                cx.out.push(Item { r: rect(0.0, 0.0, w, h), rot: 0.0, what: What::Image(im, [0.0; 4]) });
            }
        } else if let Some(c) = kid(b, "bgRef").and_then(|r| cx.color(r, None)) {
            bg = c.0;
        }
        break;
    }
    let shown = |n: Node| attr(n, "showMasterSp") != Some("0");
    let id = Tf::default();
    if shown(chain[0].root) {
        if shown(chain[1].root) {
            cx.tree(&chain, 2, &id);
        }
        cx.tree(&chain, 1, &id);
    }
    cx.tree(&chain, 0, &id);
    Some(DocPage { w, h, bg, items: cx.out })
}

fn parse(s: &str) -> Option<roxmltree::Document<'_>> {
    roxmltree::Document::parse(s).ok()
}

/// Trasformazione dei gruppi: scala e spostamento.
#[derive(Clone, Copy)]
struct Tf {
    sx: f32,
    sy: f32,
    dx: f32,
    dy: f32,
}
impl Default for Tf {
    fn default() -> Self {
        Tf { sx: 1.0, sy: 1.0, dx: 0.0, dy: 0.0 }
    }
}
impl Tf {
    fn ap(&self, r: Rect) -> Rect {
        rect(r.x * self.sx + self.dx, r.y * self.sy + self.dy, r.w * self.sx, r.h * self.sy)
    }
}

fn xfrm(n: Node) -> Option<(Rect, f32, bool, bool)> {
    let (o, e) = (kid(n, "off")?, kid(n, "ext")?);
    let r = rect(num(o, "x")? * EMU, num(o, "y")? * EMU, num(e, "cx")? * EMU, num(e, "cy")? * EMU);
    Some((r, num(n, "rot").unwrap_or(0.0) / 60000.0, attr(n, "flipH") == Some("1"), attr(n, "flipV") == Some("1")))
}

fn sp_xfrm(sp: Node) -> Option<(Rect, f32, bool, bool)> {
    kid(sp, "spPr").and_then(|p| kid(p, "xfrm")).and_then(xfrm)
}

fn ph<'a>(sp: Node<'a, '_>) -> Option<(&'a str, &'a str)> {
    let n = sp.children().find(|c| c.tag_name().name().starts_with("nv"))?;
    let p = kid(kid(n, "nvPr")?, "ph")?;
    Some((attr(p, "type").unwrap_or("body"), attr(p, "idx").unwrap_or("0")))
}

/// Lo stesso segnaposto in un altro livello (layout o master).
fn inherit<'a, 'b>(root: Node<'a, 'b>, key: (&str, &str), master: bool) -> Option<Node<'a, 'b>> {
    let tree = kid(kid(root, "cSld")?, "spTree")?;
    let norm = |t: &str| match t {
        "ctrTitle" => "title".to_string(),
        "subTitle" | "obj" => "body".into(),
        t => t.into(),
    };
    let v: Vec<_> = tree.children().filter_map(|s| ph(s).map(|p| (s, p))).collect();
    if !master {
        if let Some(x) = v.iter().find(|x| x.1 .1 == key.1 && (key.1 != "0" || norm(x.1 .0) == norm(key.0))) {
            return Some(x.0);
        }
    }
    v.iter().find(|x| norm(x.1 .0) == norm(key.0)).map(|x| x.0)
}

#[derive(Clone)]
struct Lvl {
    st: Style,
    al: Align,
    left: f32,
    indent: f32,
    bullet: Option<String>,
    before: f32,
    line: f32,
}

impl Cx<'_> {
    fn tree(&mut self, chain: &[Part], level: usize, tf: &Tf) {
        if let Some(t) = kid(chain[level].root, "cSld").and_then(|c| kid(c, "spTree")) {
            self.shapes(t, chain, level, tf);
        }
    }

    fn shapes(&mut self, t: Node, chain: &[Part], level: usize, tf: &Tf) {
        for n in t.children() {
            // I segnaposto di layout e master servono solo come modello.
            if level > 0 && ph(n).is_some() {
                continue;
            }
            match n.tag_name().name() {
                "sp" | "cxnSp" => self.shape(n, chain, level, tf),
                "pic" => self.pic(n, chain, level, tf),
                "graphicFrame" => self.frame(n, chain, level, tf),
                "grpSp" => {
                    let mut t2 = *tf;
                    if let Some(x) = kid(n, "grpSpPr").and_then(|p| kid(p, "xfrm")) {
                        let g = |a: &str, b: &str| kid(x, a).and_then(|c| num(c, b)).map(|v| v * EMU);
                        if let (Some((r, ..)), Some(cx), Some(cy), Some(cw), Some(ch)) = (xfrm(x), g("chOff", "x"), g("chOff", "y"), g("chExt", "cx"), g("chExt", "cy")) {
                            let r = tf.ap(r);
                            let (sx, sy) = (if cw > 0.0 { r.w / cw } else { 1.0 }, if ch > 0.0 { r.h / ch } else { 1.0 });
                            t2 = Tf { sx, sy, dx: r.x - cx * sx, dy: r.y - cy * sy };
                        }
                    }
                    self.shapes(n, chain, level, &t2);
                }
                "AlternateContent" => {
                    if let Some(c) = kid(n, "Fallback").or(kid(n, "Choice")) {
                        self.shapes(c, chain, level, tf);
                    }
                }
                _ => {}
            }
        }
    }

    fn color(&self, n: Node, ph: Option<u32>) -> Option<(u32, f32)> {
        let c = n.children().find(|c| c.tag_name().name().ends_with("Clr"))?;
        let base = match c.tag_name().name() {
            "srgbClr" => attr(c, "val").and_then(hex)?,
            "sysClr" => attr(c, "lastClr").and_then(hex)?,
            "schemeClr" => match attr(c, "val")? {
                "phClr" => ph?,
                v => *self.scheme.get(v)?,
            },
            "prstClr" => match attr(c, "val")? {
                "white" => 0xffffff,
                "red" => 0xff0000,
                "blue" => 0x0000ff,
                "green" => 0x008000,
                "yellow" => 0xffff00,
                "gray" => 0x808080,
                _ => 0,
            },
            _ => return None,
        };
        let mut v = [(base >> 16 & 255) as f32 / 255.0, (base >> 8 & 255) as f32 / 255.0, (base & 255) as f32 / 255.0];
        let mut a = 1.0;
        for m in c.children().filter(|m| m.is_element()) {
            let k = num(m, "val").unwrap_or(100000.0) / 100000.0;
            match m.tag_name().name() {
                "alpha" => a = k,
                "tint" => v = v.map(|x| x * k + 1.0 - k),
                "shade" => v = v.map(|x| x * k),
                "lumMod" | "lumOff" => {
                    // Luminosità in HSL, come fa Office.
                    let (mx, mn) = (v[0].max(v[1]).max(v[2]), v[0].min(v[1]).min(v[2]));
                    let l = (mx + mn) / 2.0;
                    let nl = if m.tag_name().name() == "lumMod" { l * k } else { l + k }.clamp(0.0, 1.0);
                    let s = |l: f32| 1.0 - (2.0 * l - 1.0).abs();
                    let r = if s(l) > 1e-4 { s(nl) / s(l) } else { 0.0 };
                    v = v.map(|x| ((x - l) * r + nl).clamp(0.0, 1.0));
                }
                _ => {}
            }
        }
        Some((v.iter().fold(0, |t, x| t << 8 | (x * 255.0).round() as u32), a))
    }

    /// None = non specificato, Some(None) = esplicitamente senza riempimento.
    fn fill(&self, n: Node, ph: Option<u32>) -> Option<Option<(u32, f32)>> {
        for c in n.children() {
            match c.tag_name().name() {
                "noFill" => return Some(None),
                "solidFill" => return Some(self.color(c, ph)),
                "gradFill" => {
                    // Sfumatura resa con il colore medio.
                    let v: Vec<_> = kid(c, "gsLst")?.children().filter_map(|g| self.color(g, ph)).collect();
                    let n = v.len().max(1) as u32;
                    let avg = |s: u32| v.iter().map(|x| x.0 >> s & 255).sum::<u32>() / n;
                    return Some(v.first().map(|f| (avg(16) << 16 | avg(8) << 8 | avg(0), f.1)));
                }
                "pattFill" => return Some(kid(c, "fgClr").and_then(|f| self.color(f, ph))),
                _ => {}
            }
        }
        None
    }

    fn blip(&mut self, fill: Node, rels: &[(String, String, String)]) -> Option<Arc<ImageData>> {
        let id = attr(kid(fill, "blip")?, "embed")?;
        let p = &rels.iter().find(|r| r.0 == id)?.2;
        if let Some(i) = self.images.get(p) {
            return i.clone();
        }
        let i = self.pack.image(p);
        self.images.insert(p.clone(), i.clone());
        i
    }

    fn pic(&mut self, n: Node, chain: &[Part], level: usize, tf: &Tf) {
        let key = ph(n);
        let pos = sp_xfrm(n).or_else(|| (level + 1..3).find_map(|l| inherit(chain[l].root, key?, l == 2).and_then(sp_xfrm)));
        let (Some((r, rot, ..)), Some(f)) = (pos, kid(n, "blipFill")) else { return };
        let crop = kid(f, "srcRect").map(|s| ["l", "t", "r", "b"].map(|a| num(s, a).unwrap_or(0.0) / 100000.0)).unwrap_or([0.0; 4]);
        if let Some(im) = self.blip(f, chain[level].rels) {
            self.out.push(Item { r: tf.ap(r), rot, what: What::Image(im, crop) });
        }
    }

    fn frame(&mut self, n: Node, chain: &[Part], level: usize, tf: &Tf) {
        let Some((r, ..)) = kid(n, "xfrm").and_then(xfrm) else { return };
        let r = tf.ap(r);
        if let Some(t) = n.descendants().find(|x| x.tag_name().name() == "tbl") {
            return self.table(t, r, chain);
        }
        // SmartArt: PowerPoint ne salva una copia già disegnata.
        if n.descendants().any(|x| x.tag_name().name() == "relIds") {
            if let Some(x) = chain[level].rels.iter().find(|x| x.1 == "diagramDrawing").map(|x| x.2.clone()).and_then(|p| self.pack.text(&p)) {
                if let Some(d) = parse(&x) {
                    if let Some(t) = d.descendants().find(|x| x.tag_name().name() == "spTree") {
                        return self.shapes(t, chain, level, &Tf { dx: r.x, dy: r.y, ..*tf });
                    }
                }
            }
        }
        let what = if n.descendants().any(|x| x.tag_name().name() == "chart") { "Grafico" } else { "Oggetto" };
        self.out.push(box_item(r, Some(0xf3f4f6), Some((0xc8ccd2, 1.0))));
        let mut t = Rich::default();
        t.push(what, &Style { size: 20.0, color: 0x808890, ..Default::default() });
        if let Some(l) = t.layout(self.dw, r.w, Align::Center, 1.0) {
            let h = metrics(&l).1;
            self.out.push(t.item(l, r.x, r.cy() - h / 2.0));
        }
    }

    fn table(&mut self, t: Node, r: Rect, chain: &[Part]) {
        let cols: Vec<f32> = kid(t, "tblGrid").into_iter().flat_map(|g| g.children()).filter_map(|c| num(c, "w")).map(|w| w * EMU).collect();
        let head = kid(t, "tblPr").is_some_and(|p| attr(p, "firstRow") == Some("1"));
        let accent = self.scheme.get("accent1").copied().unwrap_or(0x4472c4);
        let mut y = r.y;
        for (ri, tr) in t.children().filter(|c| c.tag_name().name() == "tr").enumerate() {
            let mut h = num(tr, "h").unwrap_or(0.0) * EMU;
            let mut x = r.x;
            let mut cells = vec![];
            for (ci, tc) in tr.children().filter(|c| c.tag_name().name() == "tc").enumerate() {
                if attr(tc, "hMerge") == Some("1") {
                    continue;
                }
                let span = num(tc, "gridSpan").unwrap_or(1.0) as usize;
                let w: f32 = cols.iter().skip(ci).take(span.max(1)).sum();
                let hd = head && ri == 0;
                let fill = kid(tc, "tcPr").and_then(|p| self.fill(p, None)).unwrap_or(hd.then_some((accent, 1.0)));
                let base = Lvl {
                    st: Style { font: self.fonts.0.clone(), size: 18.0 * PT, color: if hd { 0xffffff } else { self.scheme["tx1"] }, bold: hd, ..Default::default() },
                    al: Align::Left,
                    left: 0.0,
                    indent: 0.0,
                    bullet: None,
                    before: 0.0,
                    line: 1.0,
                };
                let (items, th) = kid(tc, "txBody").map(|b| self.paras(b, &[], &[base], w - 19.0, 1.0, chain)).unwrap_or_default();
                h = h.max(th + 10.0);
                cells.push((x, w, fill, items));
                x += w;
            }
            for (x, w, fill, mut items) in cells {
                let mut b = box_item(rect(x, y, w, h), None, Some((0xbfc4cc, 0.75)));
                if let What::Shape { fill: f, .. } = &mut b.what {
                    *f = fill;
                }
                self.out.push(b);
                super::docx::shift(&mut items, x + 9.6, y + 5.0);
                self.out.append(&mut items);
            }
            y += h;
        }
    }

    fn shape(&mut self, n: Node, chain: &[Part], level: usize, tf: &Tf) {
        let key = ph(n);
        let parents: Vec<Node> = key.into_iter().flat_map(|k| (level + 1..3).filter_map(move |l| inherit(chain[l].root, k, l == 2))).collect();
        let Some((r, rot, fh, fv)) = sp_xfrm(n).or_else(|| parents.iter().find_map(|p| sp_xfrm(*p))) else { return };
        let r = tf.ap(r);
        let style = kid(n, "style");
        let refc = |t: &str| style.and_then(|s| kid(s, t)).filter(|r| attr(*r, "idx") != Some("0")).and_then(|r| self.color(r, None));
        let prs: Vec<Node> = std::iter::once(n).chain(parents.iter().copied()).filter_map(|s| kid(s, "spPr")).collect();
        let is_line = n.tag_name().name() == "cxnSp";
        let fill = if is_line { None } else { prs.iter().find_map(|p| self.fill(*p, None)).unwrap_or_else(|| refc("fillRef")) };
        let ln = prs.iter().find_map(|p| kid(*p, "ln"));
        let lw = ln.and_then(|l| num(l, "w")).map(|w| w * EMU).unwrap_or(1.0).max(0.75);
        let stroke = match ln.and_then(|l| self.fill(l, None)) {
            Some(x) => x,
            None => refc("lnRef"),
        }
        .map(|c| (c.0, lw));
        let geom = prs.iter().find_map(|p| kid(*p, "prstGeom").or(kid(*p, "custGeom")));
        let kind = geom.and_then(|g| attr(g, "prst")).unwrap_or("rect");
        if fill.is_some() || stroke.is_some() {
            let p = |x: f32, y: f32| (r.x + r.w * if fh { 1.0 - x } else { x }, r.y + r.h * if fv { 1.0 - y } else { y });
            let poly = |v: &[(f32, f32)]| {
                let mut s: Vec<Seg> = v.iter().enumerate().map(|(i, q)| { let q = p(q.0, q.1); if i == 0 { Seg::Move(q.0, q.1) } else { Seg::Line(q.0, q.1) } }).collect();
                s.push(Seg::Close);
                Shape::Path(s)
            };
            let shape = match kind {
                _ if geom.is_some_and(|g| g.tag_name().name() == "custGeom") => custom(geom.unwrap(), &p),
                k if is_line || k == "line" || k.contains("Connector") => {
                    let (a, b) = (p(0.0, 0.0), p(1.0, 1.0));
                    Shape::Path(vec![Seg::Move(a.0, a.1), Seg::Line(b.0, b.1)])
                }
                "ellipse" => Shape::Ellipse,
                "roundRect" | "flowChartAlternateProcess" | "round2SameRect" | "wedgeRoundRectCallout" => Shape::Round(r.w.min(r.h) * 0.1667),
                "triangle" => poly(&[(0.5, 0.0), (1.0, 1.0), (0.0, 1.0)]),
                "rtTriangle" => poly(&[(0.0, 0.0), (1.0, 1.0), (0.0, 1.0)]),
                "diamond" => poly(&[(0.5, 0.0), (1.0, 0.5), (0.5, 1.0), (0.0, 0.5)]),
                "parallelogram" => poly(&[(0.25, 0.0), (1.0, 0.0), (0.75, 1.0), (0.0, 1.0)]),
                "hexagon" => poly(&[(0.25, 0.0), (0.75, 0.0), (1.0, 0.5), (0.75, 1.0), (0.25, 1.0), (0.0, 0.5)]),
                "homePlate" => poly(&[(0.0, 0.0), (0.75, 0.0), (1.0, 0.5), (0.75, 1.0), (0.0, 1.0)]),
                "chevron" => poly(&[(0.0, 0.0), (0.75, 0.0), (1.0, 0.5), (0.75, 1.0), (0.0, 1.0), (0.25, 0.5)]),
                "rightArrow" => poly(&[(0.0, 0.25), (0.6, 0.25), (0.6, 0.0), (1.0, 0.5), (0.6, 1.0), (0.6, 0.75), (0.0, 0.75)]),
                "leftArrow" => poly(&[(1.0, 0.25), (0.4, 0.25), (0.4, 0.0), (0.0, 0.5), (0.4, 1.0), (0.4, 0.75), (1.0, 0.75)]),
                "downArrow" => poly(&[(0.25, 0.0), (0.75, 0.0), (0.75, 0.6), (1.0, 0.6), (0.5, 1.0), (0.0, 0.6), (0.25, 0.6)]),
                "upArrow" => poly(&[(0.25, 1.0), (0.75, 1.0), (0.75, 0.4), (1.0, 0.4), (0.5, 0.0), (0.0, 0.4), (0.25, 0.4)]),
                _ => Shape::Rect,
            };
            self.out.push(Item { r, rot, what: What::Shape { shape, fill, stroke } });
        }
        if let Some(im) = kid(n, "spPr").and_then(|p| kid(p, "blipFill")).and_then(|f| self.blip(f, chain[level].rels)) {
            self.out.push(Item { r, rot, what: What::Image(im, [0.0; 4]) });
        }
        let Some(tb) = kid(n, "txBody") else { return };

        // Catena degli stili di testo, dal più generale al più specifico.
        let mut lists: Vec<Node> = vec![];
        let tys = kid(chain[2].root, "txStyles");
        let class = match key.map(|k| k.0) {
            Some("title" | "ctrTitle") => "titleStyle",
            Some("dt" | "ftr" | "sldNum") | None => "otherStyle",
            _ => "bodyStyle",
        };
        lists.extend(tys.and_then(|t| kid(t, class)));
        lists.extend(parents.iter().rev().chain(Some(&n)).filter_map(|p| kid(*p, "txBody").and_then(|b| kid(b, "lstStyle"))));
        let bodies: Vec<Node> = std::iter::once(n).chain(parents.iter().copied()).filter_map(|p| kid(p, "txBody").and_then(|b| kid(b, "bodyPr"))).collect();
        let ba = |a: &str| bodies.iter().find_map(|b| attr(*b, a));
        let ins = |a: &str, d: f32| ba(a).and_then(|v| v.parse::<f32>().ok()).unwrap_or(d) * EMU;
        let (l, t, rr, b) = (ins("lIns", 91440.0), ins("tIns", 45720.0), ins("rIns", 91440.0), ins("bIns", 45720.0));
        let scale = kid(bodies[0], "normAutofit").and_then(|a| num(a, "fontScale")).map(|v| v / 100000.0).unwrap_or(1.0);
        let color = style.and_then(|s| kid(s, "fontRef")).and_then(|f| self.color(f, None)).map(|c| c.0).unwrap_or(self.scheme["tx1"]);
        let font = if class == "titleStyle" { self.fonts.1.clone() } else { self.fonts.0.clone() };
        let base = Lvl { st: Style { font, size: 18.0 * PT, color, ..Default::default() }, al: Align::Left, left: 0.0, indent: 0.0, bullet: None, before: 0.0, line: 1.0 };
        let wrap = ba("wrap") != Some("none");
        let w = if wrap { r.w - l - rr } else { r.w.max(2000.0) };
        let (mut items, h) = self.paras(tb, &lists, &[base], w, scale, chain);
        let y = match ba("anchor") {
            Some("ctr") => r.y + t + (r.h - t - b - h) / 2.0,
            Some("b") => r.y + r.h - b - h,
            _ => r.y + t,
        };
        super::docx::shift(&mut items, r.x + l, y);
        for i in &mut items {
            if rot != 0.0 {
                // Il testo ruota attorno al centro della forma.
                let (dx, dy) = (i.r.cx() - r.cx(), i.r.cy() - r.cy());
                let (s, c) = rot.to_radians().sin_cos();
                i.r.x += dx * c - dy * s - dx;
                i.r.y += dx * s + dy * c - dy;
                i.rot = rot;
            }
        }
        self.out.append(&mut items);
    }

    fn lvl(&self, p: Node, l: &mut Lvl) {
        if let Some(a) = attr(p, "algn") {
            l.al = align_of(a);
        }
        if let Some(v) = num(p, "marL") {
            l.left = v * EMU;
        }
        if let Some(v) = num(p, "indent") {
            l.indent = v * EMU;
        }
        for c in p.children() {
            match c.tag_name().name() {
                "buNone" => l.bullet = None,
                "buChar" => l.bullet = Some(attr(c, "char").filter(|s| s.chars().all(|c| (c as u32) < 0xe000 && !c.is_ascii_alphanumeric())).unwrap_or("•").into()),
                "buAutoNum" => l.bullet = Some("#".into()),
                "spcBef" => {
                    l.before = match (kid(c, "spcPts"), kid(c, "spcPct")) {
                        (Some(p), _) => num(p, "val").unwrap_or(0.0) / 100.0 * PT,
                        (_, Some(p)) => num(p, "val").unwrap_or(0.0) / 100000.0 * l.st.size,
                        _ => 0.0,
                    }
                }
                "lnSpc" => {
                    if let Some(v) = kid(c, "spcPct").and_then(|p| num(p, "val")) {
                        l.line = (v / 100000.0).clamp(0.5, 3.0);
                    }
                }
                "defRPr" => self.rpr(c, &mut l.st),
                _ => {}
            }
        }
    }

    fn rpr(&self, n: Node, s: &mut Style) {
        if let Some(v) = num(n, "sz") {
            s.size = v / 100.0 * PT;
        }
        if let Some(v) = attr(n, "b") {
            s.bold = v == "1" || v == "true";
        }
        if let Some(v) = attr(n, "i") {
            s.italic = v == "1" || v == "true";
        }
        if let Some(v) = attr(n, "u") {
            s.under = v != "none";
        }
        if let Some(v) = attr(n, "strike") {
            s.strike = v != "noStrike";
        }
        if let Some(Some(c)) = self.fill(n, None) {
            s.color = c.0;
        }
        if let Some(f) = kid(n, "latin").and_then(|l| attr(l, "typeface")) {
            s.font = match f {
                "+mn-lt" => self.fonts.0.clone(),
                "+mj-lt" => self.fonts.1.clone(),
                f => f.into(),
            };
        }
        if kid(n, "hlinkClick").is_some() {
            s.under = true;
            s.color = self.scheme.get("hlink").copied().unwrap_or(s.color);
        }
    }

    fn paras(&mut self, tb: Node, lists: &[Node], base: &[Lvl], w: f32, scale: f32, _c: &[Part]) -> (Vec<Item>, f32) {
        let (mut out, mut y, mut counter) = (vec![], 0.0f32, 0);
        for p in tb.children().filter(|c| c.tag_name().name() == "p") {
            let ppr = kid(p, "pPr");
            let k = ppr.and_then(|p| attr(p, "lvl")).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
            let mut l = base[0].clone();
            let tag = format!("lvl{}pPr", k + 1);
            for s in lists {
                if let Some(x) = kid(*s, &tag) {
                    self.lvl(x, &mut l);
                }
            }
            if let Some(x) = ppr {
                self.lvl(x, &mut l);
            }
            let mut r = Rich::default();
            let scaled = |mut s: Style| {
                s.size *= scale;
                s
            };
            for c in p.children() {
                let mut s = l.st.clone();
                if let Some(x) = kid(c, "rPr") {
                    self.rpr(x, &mut s);
                }
                match c.tag_name().name() {
                    "r" | "fld" => r.push(kid(c, "t").and_then(|t| t.text()).unwrap_or(""), &scaled(s)),
                    "br" => r.push("\n", &scaled(s)),
                    _ => {}
                }
            }
            let blank = r.is_blank();
            if r.text.is_empty() {
                let mut s = l.st.clone();
                if let Some(x) = kid(p, "endParaRPr") {
                    self.rpr(x, &mut s);
                }
                r.push(" ", &scaled(s));
            }
            if y > 0.0 {
                y += l.before * scale;
            }
            let Some(tl) = r.layout(self.dw, w - l.left, l.al, l.line) else { continue };
            let h = metrics(&tl).1;
            if let (Some(b), false) = (&l.bullet, blank) {
                counter += 1;
                let mut m = Rich::default();
                m.push(&if b == "#" { format!("{counter}.") } else { b.clone() }, &Style { under: false, ..r.runs[0].2.clone() });
                if let Some(ml) = m.layout(self.dw, 200.0, Align::Left, l.line) {
                    out.push(m.item(ml, (l.left + l.indent).max(0.0), y));
                }
            } else if !blank {
                counter = 0;
            }
            out.push(r.item(tl, l.left, y));
            y += h;
        }
        (out, y)
    }
}

fn custom(g: Node, p: &dyn Fn(f32, f32) -> (f32, f32)) -> Shape {
    let mut out = vec![];
    for path in kid(g, "pathLst").into_iter().flat_map(|l| l.children()).filter(|c| c.is_element()) {
        let (w, h) = (num(path, "w").unwrap_or(1.0).max(1.0), num(path, "h").unwrap_or(1.0).max(1.0));
        for c in path.children().filter(|c| c.is_element()) {
            let v: Vec<_> = c.children().filter(|q| q.tag_name().name() == "pt").map(|q| p(num(q, "x").unwrap_or(0.0) / w, num(q, "y").unwrap_or(0.0) / h)).collect();
            match (c.tag_name().name(), &v[..]) {
                ("moveTo", [a, ..]) => out.push(Seg::Move(a.0, a.1)),
                ("lnTo", [a, ..]) => out.push(Seg::Line(a.0, a.1)),
                ("cubicBezTo", [a, b, c]) => out.push(Seg::Cubic(a.0, a.1, b.0, b.1, c.0, c.1)),
                ("quadBezTo", [a, b]) => out.push(Seg::Cubic(a.0, a.1, a.0, a.1, b.0, b.1)),
                ("close", _) => out.push(Seg::Close),
                _ => {}
            }
        }
    }
    if out.is_empty() {
        Shape::Rect
    } else {
        Shape::Path(out)
    }
}
