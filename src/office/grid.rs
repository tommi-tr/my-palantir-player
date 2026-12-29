//! Fogli di calcolo e CSV come griglia impaginata.
use super::*;
use crate::gfx::{dwrite, metrics};
use calamine::{Data, Reader};

const ROW_H: f32 = 22.0;
const ROWS: usize = 42;
const MAX_ROWS: usize = 8000;
const MAX_COLS: usize = 60;

pub(super) fn workbook(path: &Path) -> Result<Vec<DocPage>, String> {
    let mut wb = calamine::open_workbook_auto(path).map_err(|_| String::from(tx::E_SHEET_BAD))?;
    let mut pages = vec![];
    for name in wb.sheet_names() {
        let Ok(r) = wb.worksheet_range(&name) else { continue };
        let (r0, c0) = r.start().map(|s| (s.0 as usize, s.1 as usize)).unwrap_or((0, 0));
        let mut rows: Vec<Vec<(String, bool)>> = vec![vec![]; r0.min(200)];
        for row in r.rows().take(MAX_ROWS) {
            let mut v = vec![(String::new(), false); c0.min(MAX_COLS)];
            v.extend(row.iter().take(MAX_COLS).map(cell));
            rows.push(v);
        }
        sheet(&name, rows, &mut pages)?;
    }
    if pages.is_empty() {
        return Err(tx::E_SHEET_EMPTY.into());
    }
    Ok(pages)
}

fn cell(d: &Data) -> (String, bool) {
    match d {
        Data::Empty => (String::new(), false),
        Data::String(s) => (s.clone(), false),
        Data::Int(i) => (i.to_string(), true),
        Data::Float(f) => (number(*f), true),
        Data::Bool(b) => ((if *b { tx::TRUE } else { tx::FALSE }).into(), false),
        Data::DateTime(t) => {
            let s = t.as_datetime().map(|d| {
                use chrono::{Datelike, Timelike};
                let day = tx::date(d.day() as u16, d.month() as u16, d.year() as u16);
                if (d.hour(), d.minute()) == (0, 0) { day } else { format!("{day} {:02}:{:02}", d.hour(), d.minute()) }
            });
            (s.unwrap_or_default(), true)
        }
        Data::DateTimeIso(s) | Data::DurationIso(s) => (s.clone(), true),
        Data::Error(e) => (e.to_string(), false),
    }
}

/// Massimo sei decimali, con il segno della lingua scelta.
fn number(f: f64) -> String {
    if f.abs() >= 1e15 || (f != 0.0 && f.abs() < 1e-6) {
        return tx::decimal(&format!("{f:e}"));
    }
    tx::num(f, 6)
}

pub(super) fn csv(path: &Path) -> Result<Vec<DocPage>, String> {
    let t = crate::text::load(path)?;
    let s = t.lines.join("\n");
    let head: String = s.lines().take(5).collect();
    let sep = [';', '\t', ',', '|'].into_iter().max_by_key(|c| head.matches(*c).count()).unwrap_or(',');
    let mut pages = vec![];
    sheet("", parse_csv(&s, sep), &mut pages)?;
    Ok(pages)
}

fn parse_csv(s: &str, sep: char) -> Vec<Vec<(String, bool)>> {
    let (mut rows, mut row, mut cur, mut quoted) = (vec![], vec![], String::new(), false);
    let mut it = s.chars().peekable();
    let done = |c: &mut String| {
        let t = std::mem::take(c);
        let n = !t.trim().is_empty() && t.trim().replace(',', ".").parse::<f64>().is_ok();
        (t, n)
    };
    while let Some(c) = it.next() {
        match c {
            '"' if quoted && it.peek() == Some(&'"') => {
                cur.push('"');
                it.next();
            }
            '"' => quoted = !quoted,
            c if c == sep && !quoted => row.push(done(&mut cur)),
            '\n' if !quoted => {
                row.push(done(&mut cur));
                rows.push(std::mem::take(&mut row));
                if rows.len() >= MAX_ROWS {
                    return rows;
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() || !row.is_empty() {
        row.push(done(&mut cur));
        rows.push(row);
    }
    rows
}

fn col_name(mut i: usize) -> String {
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (i % 26) as u8) as char);
        if i < 26 {
            return s;
        }
        i = i / 26 - 1;
    }
}

fn sheet(name: &str, rows: Vec<Vec<(String, bool)>>, pages: &mut Vec<DocPage>) -> Result<(), String> {
    let dw = dwrite().map_err(|_| tx::E_DOC)?;
    let cols = rows.iter().map(|r| r.iter().rposition(|c| !c.0.is_empty()).map_or(0, |p| p + 1)).max().unwrap_or(0).clamp(1, MAX_COLS);
    let st = Style { font: "Segoe UI".into(), size: 12.5, color: 0x202020, ..Default::default() };
    let dim = Style { size: 11.0, color: 0x707070, ..st.clone() };
    // Larghezza delle colonne in base al contenuto delle prime righe.
    let mut w = vec![64f32; cols];
    for r in rows.iter().take(300) {
        for (c, (s, _)) in r.iter().take(cols).enumerate() {
            w[c] = w[c].max((s.chars().take(60).count() as f32 * 7.0 + 16.0).min(360.0));
        }
    }
    let left = 46.0;
    let total: f32 = left + w.iter().sum::<f32>();
    let top = if name.is_empty() { 0.0 } else { 34.0 };
    let n_pages = rows.len().div_ceil(ROWS).max(1);
    for (pi, chunk) in rows.chunks(ROWS).chain(rows.is_empty().then_some(&[][..])).enumerate() {
        if pages.len() >= 400 {
            break;
        }
        let shown = if n_pages > 1 { ROWS } else { chunk.len().max(12) };
        // Mai troppo stretta e lunga: uno sfondo di griglia vuota come in Excel.
        let h = top + ROW_H * (shown + 1) as f32 + 1.0;
        let pw = total.max(h * 1.1);
        let mut it = vec![];
        let put = |it: &mut Vec<Item>, s: &str, st: &Style, r: Rect, al: Align| {
            if s.is_empty() {
                return;
            }
            let mut t = Rich::default();
            t.push(&s.replace(['\n', '\r'], " "), st);
            if let Some(l) = t.layout(&dw, r.w - 10.0, al, 1.0) {
                unsafe {
                    let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                    let sign = dw.CreateEllipsisTrimmingSign(&l).ok();
                    let tr = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
                    let _ = l.SetTrimming(&tr, sign.as_ref());
                }
                let th = metrics(&l).1;
                it.push(t.item(l, r.x + 5.0, r.y + (r.h - th) / 2.0));
            }
        };
        if top > 0.0 {
            let t = if n_pages > 1 { format!("{name}  ·  {}/{n_pages}", pi + 1) } else { name.to_string() };
            put(&mut it, &t, &Style { bold: true, size: 15.0, ..st.clone() }, rect(4.0, 0.0, pw - 8.0, top), Align::Left);
        }
        it.push(box_item(rect(0.0, top, pw, ROW_H), Some(0xf0f0f0), None));
        it.push(box_item(rect(0.0, top, left, h - top), Some(0xf0f0f0), None));
        // Griglia
        let mut x = left;
        let mut edges = vec![left];
        for cw in &w {
            x += cw;
            edges.push(x);
        }
        while x + 64.0 < pw {
            x += 64.0;
            edges.push(x);
        }
        for x in &edges {
            it.push(box_item(rect(*x, top, 1.0, h - top), Some(0xdcdcdc), None));
        }
        for r in 0..=shown + 1 {
            it.push(box_item(rect(0.0, top + r as f32 * ROW_H, pw, 1.0), Some(0xdcdcdc), None));
        }
        for c in 0..edges.len() - 1 {
            put(&mut it, &col_name(c), &dim, rect(edges[c], top, edges[c + 1] - edges[c], ROW_H), Align::Center);
        }
        for r in 0..shown {
            let y = top + (r + 1) as f32 * ROW_H;
            put(&mut it, &(pi * ROWS + r + 1).to_string(), &dim, rect(0.0, y, left, ROW_H), Align::Center);
            for (c, (s, n)) in chunk.get(r).into_iter().flatten().take(cols).enumerate() {
                put(&mut it, s, &st, rect(edges[c], y, w[c], ROW_H), if *n { Align::Right } else { Align::Left });
            }
        }
        pages.push(DocPage { w: pw, h, bg: 0xffffff, items: it });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn csv_quotes() {
        let r = parse_csv("a;\"b;\"\"c\"\"\";3,5\n1;2", ';');
        assert_eq!(r[0][1].0, "b;\"c\"");
        assert!(r[0][2].1 && !r[0][0].1);
        assert_eq!(r[1].len(), 2);
    }
    #[test]
    fn names_and_numbers() {
        assert_eq!((col_name(0), col_name(25), col_name(26), col_name(701)), ("A".into(), "Z".into(), "AA".into(), "ZZ".into()));
        let _g = tx::testing(tx::Lang::It);
        assert_eq!(number(1234.5), "1234,5");
        assert_eq!(number(10.0), "10");
        assert_eq!(number(0.1 + 0.2), "0,3");
        tx::set(tx::Lang::En);
        assert_eq!(number(1234.5), "1234.5");
    }
}
