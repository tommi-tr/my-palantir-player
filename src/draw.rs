//! Tutto ciò che si vede.
use crate::app::*;
use crate::formats::Kind;
use crate::gfx::*;
use crate::info::Rows;
use crate::loader::Key;
use crate::office::{DocPage, Seg, Shape, What};
use crate::settings::{Backdrop, Sort, Tint};
use crate::ui::*;
use crate::update;
use crate::util::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows_numerics::{Matrix3x2, Vector2};

const GEAR: char = '\u{E713}';
const CHECK: char = '\u{E73A}';
const UNCHECK: char = '\u{E739}';

fn id(s: &str, n: usize) -> u32 {
    // FNV-1a: basta che ogni controllo abbia un numero stabile e diverso.
    let h = s.bytes().chain(n.to_le_bytes()).fold(0x811c9dc5u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
    h & 0x7fff_ffff | 1
}

impl App {
    pub fn background(&self) -> Color {
        match self.set.backdrop {
            Backdrop::Dark => NIGHT,
            Backdrop::Black => rgb(0x000000),
            Backdrop::Gray => rgb(0x3a3a3a),
        }
    }

    /// Barre nascoste a schermo intero, finché il mouse non si avvicina.
    fn bars(&mut self) -> (bool, bool) {
        if !self.full {
            return (true, true);
        }
        let h = self.g.view().h;
        let near = self.last_move.elapsed() < Duration::from_millis(2500);
        let open = self.menu.is_some();
        (open || (near && self.ui.my < TOP + 20.0 && self.ui.my >= 0.0), near && self.ui.my > h - BOTTOM - 16.0)
    }

    fn idle(&self) -> bool {
        self.last_move.elapsed() > Duration::from_millis(2500)
    }

    pub fn frame(&mut self) -> windows::core::Result<()> {
        self.ui.begin();
        self.clamp_view();
        self.g.begin(self.background());
        let v = self.g.view();
        let area = self.area();
        let (top, bottom) = self.bars();
        self.g.clip(area);
        self.content(area);
        self.g.unclip();
        self.arrows(area);
        (self.rate_zone, self.volume_zone) = Default::default();
        self.controls(area, bottom);
        if self.set.info_open {
            self.info_panel(rect(area.r(), area.y, v.w - area.w, area.h));
        }
        self.caption_free.clear();
        if top {
            self.top_bar(v.w);
        } else {
            self.min_buttons = Default::default();
        }
        if bottom {
            self.bottom_bar(v);
        }
        self.draw_toast(area);
        self.open_menu(v);
        self.modals(v);
        self.background_input(area);
        self.ui.layer = 9;
        self.ui.draw_tip(&mut self.g, v);
        self.ui.end();
        self.g.end()
    }

    // ------------------------------------------------------------ contenuto

    fn content(&mut self, a: Rect) {
        let Some(e) = self.entry().cloned() else { return self.empty(a) };
        if self.handler_on {
            return;
        }
        if e.kind == Kind::Video {
            if self.media_seen {
                // Ingrandendo servono tutti i pixel.
                let (light, px) = (self.lightened() && self.view.zoom < 1.05, self.screen());
                let g = &self.g;
                if let Some(b) = self.media.as_mut().and_then(|m| m.frame(g, px, !light)) {
                    let n = self.natural().unwrap_or((16.0, 9.0, true));
                    let r = self.place(a, n, &self.view);
                    self.stale = None;
                    self.picture(&b, r, self.view.rot, n);
                    return self.play_badge(a);
                }
            }
            if let Some(err) = self.media_err.clone() {
                return self.message(a, '\u{E714}', &e.name, &err);
            }
        }
        let Some(item) = self.slot().map(|s| s.item.clone()) else {
            // Ancora in arrivo: resta il contenuto precedente, poi un indicatore discreto.
            if let Some((it, view, t)) = self.stale.clone() {
                if t.elapsed() < Duration::from_millis(250) {
                    if let Item::Img { bmp, fw, fh, .. } = &*it {
                        let n = (*fw as f32, *fh as f32, self.set.upscale || matches!(e.kind, Kind::Pdf));
                        let r = self.place(a, n, &view);
                        self.picture(bmp, r, view.rot, n);
                    }
                    return;
                }
                self.stale = None;
            }
            if self.nav_at.elapsed() > Duration::from_millis(200) {
                self.spinner(a.cx(), a.cy());
            }
            return;
        };
        match &*item {
            Item::Img { bmp, .. } if matches!(e.kind, Kind::Other | Kind::Handler) => {
                let r = rect(a.cx() - 48.0, a.cy() - 110.0, 96.0, 96.0);
                self.g.image(bmp, r, 1.0, true);
                self.caption(a, &e.name, "Nessuna anteprima per questo tipo di file.\nUsa \"Apri con\" per aprirlo con un altro programma.", a.cy() + 4.0);
            }
            Item::Img { bmp, .. } => {
                self.stale = None;
                let n = self.natural().unwrap_or((1.0, 1.0, false));
                let r = self.place(a, n, &self.view);
                let b = self.anim.as_ref().and_then(|x| x.bmp.clone()).unwrap_or(bmp.clone());
                if e.kind == Kind::Pdf {
                    self.g.fill(r, rgb(0xffffff));
                }
                self.picture(&b, r, self.view.rot, n);
                let s = self.g.scale;
                let (dw, dh) = if self.view.rot % 2 == 1 { (r.h, r.w) } else { (r.w, r.h) };
                self.detail((dw * s, dh * s));
                if e.kind == Kind::Video {
                    self.play_badge(a);
                }
            }
            Item::Doc { pages, imgs } => {
                self.stale = None;
                if let Some(p) = pages.get(self.page as usize) {
                    let r = self.place(a, (p.w, p.h, true), &self.view);
                    self.doc_page(p, imgs, r);
                }
            }
            Item::Text(t) => self.text_page(a, t),
            Item::Audio { cover, title, artist, album } => {
                let side = (a.h - 230.0).clamp(80.0, 340.0);
                let r = rect(a.cx() - side / 2.0, a.cy() - side / 2.0 - 70.0, side, side);
                match cover {
                    Some((b, w, h)) => {
                        let k = (side / *w as f32).min(side / *h as f32);
                        let (w, h) = (*w as f32 * k, *h as f32 * k);
                        self.g.image(b, rect(r.cx() - w / 2.0, r.cy() - h / 2.0, w, h), 1.0, true);
                    }
                    None => {
                        self.g.round(r, 12.0, rgba(0xffffff, 0.05));
                        self.g.icon(r, '\u{E8D6}', side * 0.34, self.ui.accent);
                    }
                }
                let t = if title.is_empty() { e.name.clone() } else { title.clone() };
                self.g.text(rect(a.x + 30.0, r.b() + 14.0, a.w - 60.0, 30.0), &t, TITLE, Al::C, TEXT);
                let s = [artist.as_str(), album.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  ");
                self.g.text(rect(a.x + 30.0, r.b() + 44.0, a.w - 60.0, 22.0), &s, BODY, Al::C, DIM);
                if let Some(err) = self.media_err.clone() {
                    self.g.text(rect(a.x + 30.0, r.b() + 72.0, a.w - 60.0, 22.0), &err, BODY, Al::C, DIM);
                }
            }
            // La miniatura di un video può mancare: si aspetta il primo fotogramma vero.
            Item::Fail(_) if e.kind == Kind::Video => {
                if self.media.is_none() || self.nav_at.elapsed() > Duration::from_millis(1500) {
                    self.spinner(a.cx(), a.cy());
                }
            }
            Item::Fail(m) => self.message(a, '\u{E7BA}', &e.name, m),
        }
    }

    fn picture(&self, b: &ID2D1Bitmap1, r: Rect, rot: u8, n: (f32, f32, bool)) {
        let w = if rot % 2 == 1 { r.h } else { r.w };
        // Oltre il 300% i pixel restano netti, per vedere il dettaglio vero.
        let smooth = w * self.g.scale / n.0 < 3.0 || n.2;
        if rot == 0 {
            return self.g.image(b, r, 1.0, smooth);
        }
        let (w, h) = if rot % 2 == 1 { (r.h, r.w) } else { (r.w, r.h) };
        unsafe {
            self.g.dc.SetTransform(&Matrix3x2::rotation_around(rot as f32 * 90.0, Vector2::new(r.cx(), r.cy())));
            self.g.image(b, rect(r.cx() - w / 2.0, r.cy() - h / 2.0, w, h), 1.0, smooth);
            self.g.dc.SetTransform(&Matrix3x2::identity());
        }
    }

    fn play_badge(&mut self, a: Rect) {
        if self.playing() || self.media_err.is_some() || (self.started && !self.media.as_ref().is_some_and(|m| m.ended())) {
            return;
        }
        let (x, y) = (a.cx(), a.cy());
        // La sfera dell'icona: notte dentro, vetro sul bordo.
        self.g.circle(x, y, 36.0, NIGHT.a(0.72));
        self.g.border(rect(x - 36.0, y - 36.0, 72.0, 72.0), 36.0, GLASS.a(0.55));
        self.g.polygon(&[(x - 9.0, y - 14.0), (x + 16.0, y), (x - 9.0, y + 14.0)], TEXT);
    }

    fn spinner(&mut self, x: f32, y: f32) {
        self.ui.animating = true;
        let t = self.nav_at.elapsed().as_secs_f32() * 5.0;
        for i in 0..8 {
            let k = i as f32 / 8.0;
            let an = t + k * 4.4;
            let c = if self.set.tint == Tint::Fire { fire(k) } else { self.ui.accent };
            self.g.circle(x + an.cos() * 16.0, y + an.sin() * 16.0, 2.2, c.a(0.15 + 0.85 * k));
        }
    }

    fn caption(&mut self, a: Rect, title: &str, text: &str, y: f32) {
        self.g.text(rect(a.x + 40.0, y, a.w - 80.0, 28.0), title, Ts(170, 600), Al::C, TEXT);
        self.g.para(rect(a.x + 40.0, y + 34.0, a.w - 80.0, 80.0), text, BODY, Al::C, DIM);
    }

    fn message(&mut self, a: Rect, glyph: char, title: &str, text: &str) {
        self.stale = None;
        self.g.icon(rect(a.cx() - 40.0, a.cy() - 96.0, 80.0, 60.0), glyph, 44.0, FAINT);
        self.caption(a, title, &format!("{text}\nPuoi provare ad aprirlo con un altro programma da \"Apri con\"."), a.cy() - 24.0);
    }

    fn empty(&mut self, a: Rect) {
        if self.scanning {
            return;
        }
        let y = a.cy() - 110.0;
        if let Some(i) = self.icon.clone() {
            self.g.image(&i, rect(a.cx() - 48.0, y, 96.0, 96.0), 1.0, true);
        }
        let (t, s) = if !self.all.is_empty() {
            ("Nessun tipo di file selezionato", "Riaccendi almeno un formato dai riquadri in alto.")
        } else if self.dir.is_some() {
            ("Questa cartella è vuota", "Non ci sono file che Palantir sappia mostrare.")
        } else {
            ("Palantir", "Apri un file, oppure trascinalo qui.")
        };
        self.caption(a, t, s, y + 108.0);
        let b = rect(a.cx() - 80.0, y + 186.0, 160.0, 34.0);
        if self.all.is_empty() {
            if self.ui.button(&mut self.g, id("apri", 0), b, "Apri un file", true) {
                self.act(Act::OpenDialog);
            }
        } else if self.ui.button(&mut self.g, id("tutti", 0), b, "Mostra tutto", true) {
            self.filter(|o, _| o.clear());
        }
    }

    fn text_page(&mut self, a: Rect, t: &crate::text::TextDoc) {
        let (r, ts) = self.text_metrics(a);
        self.g.fill(rect(r.x - 28.0, a.y, r.w + 56.0, a.h), rgba(0xffffff, 0.03));
        let (mut i, o) = self.text_pos;
        i = i.min(t.lines.len() - 1);
        let first = i;
        let mut y = r.y - o;
        while y < a.b() && i < t.lines.len() {
            let Some(l) = self.g.layout(&t.lines[i], ts, true, r.w) else { break };
            self.g.draw_layout(&l, r.x, y, rgb(0xe6e6e6));
            y += metrics(&l).1;
            i += 1;
        }
        if t.truncated && i >= t.lines.len() {
            self.g.text(rect(r.x, y + 8.0, r.w, 24.0), "[…] Il file continua: qui ne è mostrata la prima parte.", BODY, Al::L, DIM);
        }
        // Barra di scorrimento
        let shown = (i - first).max(1);
        if t.lines.len() > shown || first > 0 {
            let track = rect(a.r() - 16.0, a.y + 4.0, 12.0, a.h - 8.0);
            let h = (track.h * shown as f32 / t.lines.len() as f32).max(30.0);
            let h = h.min(track.h);
            let max = (t.lines.len() - 1).max(1) as f32;
            let s = self.ui.hit(id("scorri", 0), track);
            if s.held {
                let k = ((self.ui.my - track.y - h / 2.0) / (track.h - h).max(1.0)).clamp(0.0, 1.0);
                self.text_pos = ((k * max) as usize, 0.0);
                self.ui.animating = true;
            }
            let w = 4.0 + 4.0 * s.t;
            let y = track.y + (track.h - h) * (first as f32 / max);
            self.g.round(rect(track.r() - w - 2.0, y, w, h), w / 2.0, rgba(0xffffff, 0.3 + 0.2 * s.t));
        }
    }

    fn doc_page(&mut self, p: &DocPage, imgs: &RefCell<HashMap<usize, Option<ID2D1Bitmap1>>>, r: Rect) {
        let k = r.w / p.w;
        self.g.fill(r, rgb(p.bg));
        self.g.clip(r);
        let base = Matrix3x2::translation(r.x / k, r.y / k) * Matrix3x2::scale(k, k);
        let g = &self.g;
        for it in &p.items {
            let m = if it.rot != 0.0 { Matrix3x2::rotation_around(it.rot, Vector2::new(it.r.cx(), it.r.cy())) * base } else { base };
            unsafe { g.dc.SetTransform(&m) };
            match &it.what {
                What::Shape { shape, fill, stroke } => shape_item(g, it.r, shape, *fill, *stroke),
                What::Image(im, crop) => {
                    let mut c = imgs.borrow_mut();
                    let b = c.entry(Arc::as_ptr(im) as usize).or_insert_with(|| g.upload(im).ok());
                    if let Some(b) = b {
                        let (w, h) = (im.w as f32, im.h as f32);
                        let src = D2D_RECT_F { left: w * crop[0], top: h * crop[1], right: w * (1.0 - crop[2]), bottom: h * (1.0 - crop[3]) };
                        unsafe { g.dc.DrawBitmap(&*b, Some(&it.r.d2d()), 1.0, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, Some(&src), None) };
                    }
                }
                What::Text { layout, colors, color } => {
                    for (a, n, c) in colors {
                        if let Ok(b) = g.brush(rgb(*c)) {
                            unsafe {
                                let _ = layout.0.SetDrawingEffect(&b, DWRITE_TEXT_RANGE { startPosition: *a, length: *n });
                            }
                        }
                    }
                    g.draw_layout(&layout.0, it.r.x, it.r.y, rgb(*color));
                }
            }
        }
        unsafe { g.dc.SetTransform(&Matrix3x2::identity()) };
        self.g.unclip();
    }

    // ------------------------------------------------------------ frecce e comandi

    fn arrows(&mut self, a: Rect) {
        if self.vis.len() < 2 || (self.full && self.idle()) {
            return;
        }
        let p = self.position().unwrap_or(0);
        for (n, on) in [(0usize, p > 0 || self.set.wrap), (1, p + 1 < self.vis.len() || self.set.wrap)] {
            if !on {
                continue;
            }
            let x = if n == 0 { a.x } else { a.r() - 64.0 };
            // Con un documento di testo la barra di scorrimento resta libera.
            let x = if n == 1 && self.is_text() { x - 18.0 } else { x };
            let zone = rect(x, a.cy() - 80.0, 64.0, 160.0);
            let h = self.ui.hit(id("freccia", n), zone);
            let near = self.ui.over(a) && !self.idle();
            let t = self.ui.anim(id("freccia-vicino", n), if near { 1.0 } else { 0.0 });
            let b = rect(zone.cx() - 20.0, zone.cy() - 34.0, 40.0, 68.0);
            self.g.round(b, 8.0, rgba(0x000000, 0.22 + 0.18 * t + 0.2 * h.t));
            let (cx, cy, d) = (b.cx(), b.cy(), if n == 0 { -1.0 } else { 1.0 });
            let c = rgba(0xffffff, 0.45 + 0.25 * t + 0.3 * h.t);
            self.g.polygon(&[(cx - 5.0 * d, cy - 11.0), (cx + 7.0 * d, cy), (cx - 5.0 * d, cy + 11.0)], c);
            if h.clicked {
                self.step(if n == 0 { -1 } else { 1 });
            }
        }
    }

    fn controls(&mut self, a: Rect, bottom_shown: bool) {
        let lift = if self.full && bottom_shown { BOTTOM } else { 0.0 };
        if self.media.is_some() && self.media_seen {
            let audio = self.entry().is_some_and(|e| e.kind == Kind::Audio);
            let w = (a.w - 40.0).min(860.0);
            let bar = rect(a.cx() - w / 2.0, a.b() - 74.0 - lift, w, 54.0);
            let show = audio || !self.playing() || !self.set.autohide || !self.idle() || self.rate_menu || bar.has(self.ui.mx, self.ui.my);
            let t = self.ui.anim(id("barra", 0), if show { 1.0 } else { 0.0 });
            if t > 0.02 {
                self.media_bar(bar, t);
            }
            return;
        }
        let n = self.pages();
        if n > 1 && !self.handler_on && !(self.full && self.idle()) {
            let s = format!("{} / {}", self.page + 1, n);
            let w = self.g.measure(&s, BODY).max(56.0) + 88.0;
            let r = rect(a.cx() - w / 2.0, a.b() - 54.0 - lift, w, 38.0);
            self.ui.layer = 1;
            self.ui.cover(r);
            self.g.round(r, 8.0, PANEL.a(0.94));
            self.g.border(r, 8.0, LINE);
            if self.ui.icon(&mut self.g, id("pag", 0), rect(r.x + 4.0, r.y + 4.0, 34.0, 30.0), '\u{E76B}', 12.0, false, "Pagina precedente (Pag↑)") {
                self.turn(-1);
            }
            if self.ui.icon(&mut self.g, id("pag", 1), rect(r.r() - 38.0, r.y + 4.0, 34.0, 30.0), '\u{E76C}', 12.0, false, "Pagina successiva (Pag↓)") {
                self.turn(1);
            }
            self.g.text(rect(r.x + 40.0, r.y, r.w - 80.0, r.h), &s, BODY, Al::C, TEXT);
            self.ui.layer = 0;
        }
    }

    fn media_bar(&mut self, r: Rect, t: f32) {
        self.ui.layer = 1;
        self.ui.cover(r);
        let r = rect(r.x, r.y + (1.0 - t) * 14.0, r.w, r.h);
        self.g.round(r, 9.0, PANEL.a(0.94 * t));
        self.g.border(r, 9.0, LINE.a(t));
        if t < 0.5 {
            self.ui.layer = 0;
            return;
        }
        let Some(m) = &self.media else { return };
        let (pos, dur, playing) = (m.pos(), m.dur(), self.playing());
        let (cy, narrow) = (r.cy(), r.w < 560.0);
        let btn = |x: f32| rect(x, cy - 18.0, 36.0, 36.0);
        let mut x = r.x + 9.0;
        if self.ui.icon(&mut self.g, id("play", 0), btn(x), if playing { '\u{E769}' } else { '\u{E768}' }, 18.0, false, if playing { "Pausa (Spazio)" } else { "Riproduci (Spazio)" }) {
            self.toggle_play();
        }
        x += 44.0;
        let mut right = r.r() - 9.0;
        if !narrow {
            right -= 36.0;
            if self.ui.icon(&mut self.g, id("ripeti", 0), btn(right), '\u{E8EE}', 15.0, self.set.loop_media, "Ripeti (L)") {
                self.toggle_loop();
            }
            // Volume
            right -= 92.0;
            self.volume_zone = rect(right - 40.0, r.y, 132.0, r.h);
            let v = if self.set.muted { 0.0 } else { self.set.volume };
            if let (Some(n), _) = self.ui.slider(&mut self.g, id("volume", 0), rect(right, cy - 14.0, 80.0, 28.0), v) {
                if (n - v).abs() > 0.004 {
                    self.set_volume(n, false);
                }
            }
        }
        right -= 40.0;
        if narrow {
            self.volume_zone = btn(right);
        }
        let g = match self.set.volume {
            _ if self.set.muted => '\u{E74F}',
            v if v < 0.01 => '\u{E992}',
            v if v < 0.34 => '\u{E993}',
            v if v < 0.67 => '\u{E994}',
            _ => '\u{E767}',
        };
        if self.ui.icon(&mut self.g, id("muto", 0), btn(right), g, 16.0, false, "Volume (rotella, ↑ ↓), muto (M)") {
            self.set_volume(self.set.volume, !self.set.muted);
        }
        // Velocità
        right -= 56.0;
        let b = rect(right, cy - 15.0, 50.0, 30.0);
        self.rate_zone = rect(b.x, r.y, b.w, r.h);
        let h = self.ui.hit(id("velocita", 0), b);
        self.g.round(b, 5.0, if self.rate_menu { HOVER } else { HOVER.a(h.t) });
        let c = if self.rate != 1.0 { self.ui.accent } else { TEXT };
        self.g.text(b, &format!("{}×", self.rate.to_string().replace('.', ",")), STRONG, Al::C, c);
        if !self.rate_menu {
            self.ui.tip(id("velocita", 0), b, h.hover, "Velocità (rotella, oppure , e .)");
        }
        if h.clicked {
            self.rate_menu = !self.rate_menu;
        }
        // Tempo e avanzamento
        let tw = if dur >= 3600.0 { 62.0 } else { 44.0 };
        self.g.text(rect(x, r.y, tw, r.h), &fmt_time(pos), SMALL, Al::C, TEXT);
        x += tw + 8.0;
        right -= tw + 10.0;
        self.g.text(rect(right, r.y, tw, r.h), &fmt_time(dur), SMALL, Al::C, DIM);
        let s = rect(x, cy - 14.0, right - x - 8.0, 28.0);
        if s.w > 30.0 && dur > 0.0 {
            let (n, h) = self.ui.slider(&mut self.g, id("tempo", 0), s, (pos / dur) as f32);
            if h.hover {
                let at = ((self.ui.mx - s.x) / s.w).clamp(0.0, 1.0) as f64 * dur;
                let l = fmt_time(at);
                let b = rect(self.ui.mx - 30.0, r.y - 32.0, 60.0, 26.0);
                self.g.round(b, 5.0, PANEL);
                self.g.text(b, &l, SMALL, Al::C, TEXT);
            }
            if let Some(n) = n {
                let to = n as f64 * dur;
                if (to - pos).abs() > 0.05 {
                    self.media.as_mut().unwrap().seek(to);
                }
            }
        }
        if self.rate_menu {
            self.ui.layer = 2;
            let m = rect(b.cx() - 45.0, r.y - 8.0 - RATES.len() as f32 * 30.0 - 8.0, 90.0, RATES.len() as f32 * 30.0 + 8.0);
            self.ui.cover(m);
            self.rate_zone = rect(m.x, m.y, m.w, r.b() - m.y);
            self.g.shadow(m, 7.0);
            self.g.round(m, 7.0, PANEL);
            self.g.border(m, 7.0, LINE);
            for (i, v) in RATES.iter().rev().enumerate() {
                let r = rect(m.x + 4.0, m.y + 4.0 + i as f32 * 30.0, m.w - 8.0, 30.0);
                let h = self.ui.hit(id("vel", i), r);
                self.g.round(r, 4.0, HOVER.a(h.t));
                let on = *v == self.rate;
                self.g.text(r, &format!("{}×", v.to_string().replace('.', ",")), if on { STRONG } else { BODY }, Al::C, if on { self.ui.accent } else { TEXT });
                if h.clicked {
                    self.set_rate(*v);
                    self.rate_menu = false;
                }
            }
            if self.ui.pressed && !m.has(self.ui.mx, self.ui.my) && !b.has(self.ui.mx, self.ui.my) {
                self.rate_menu = false;
            }
        }
        self.ui.layer = 0;
    }

    /// Clic e trascinamento sullo sfondo: sposta l'immagine ingrandita, avvia il video.
    fn background_input(&mut self, a: Rect) {
        self.ui.layer = 0;
        let bid = id("sfondo", 0);
        let playable = self.entry().is_some_and(|e| e.kind == Kind::Video) || (self.anim.is_some());
        let h = if self.modal == Modal::None && self.cur.is_some() { self.ui.hit(bid, a) } else { Resp::default() };
        if h.held {
            let (mx, my) = (self.ui.mx, self.ui.my);
            let (x, y, v) = *self.press.get_or_insert((mx, my, self.view));
            if (mx - x).abs() + (my - y).abs() > 5.0 {
                self.dragged = true;
            }
            if self.dragged {
                (self.view.x, self.view.y) = (v.x + mx - x, v.y + my - y);
                self.clamp_view();
            }
        } else {
            if h.clicked && !self.dragged && playable && !self.rate_menu {
                self.toggle_play();
            }
            self.press = None;
            self.dragged = false;
        }
    }

    pub fn double_click(&mut self) {
        let a = self.area();
        self.ui.layer = 0;
        if !self.ui.over(a) || self.modal != Modal::None || self.ui.active != id("sfondo", 0) && self.ui.active != 0 {
            return;
        }
        if self.entry().is_some_and(|e| e.kind == Kind::Video) {
            self.act(Act::Fullscreen);
        } else if (self.view.zoom - 1.0).abs() > 0.01 {
            self.fit();
        } else {
            let p = self.percent().unwrap_or(100.0);
            let at = Some((self.ui.mx, self.ui.my));
            if p < 95.0 { self.actual_size(at) } else { self.zoom_by(2.0, at) }
        }
    }

    // ------------------------------------------------------------ barra in alto

    fn top_bar(&mut self, w: f32) {
        self.ui.layer = 2;
        let bar = rect(0.0, 0.0, w, TOP);
        self.ui.cover(bar);
        self.g.fill(bar, BAR);
        // Finestra: riduci, ingrandisci, chiudi
        let bw = 46.0;
        let names = ["Riduci a icona", if self.max || self.full { "Ripristina" } else { "Ingrandisci" }, "Chiudi"];
        let glyphs = ['\u{E921}', if self.max || self.full { '\u{E923}' } else { '\u{E922}' }, '\u{E8BB}'];
        for i in 0..3 {
            let r = rect(w - bw * (3 - i) as f32, 0.0, bw, TOP);
            self.min_buttons[i] = r;
            let h = self.ui.hit(id("finestra", i), r);
            let c = if i == 2 { rgb(0xc42b1c).a(h.t) } else { HOVER.a(h.t) };
            self.g.fill(r, c);
            self.g.icon(r, glyphs[i], 10.0, TEXT);
            self.ui.tip(id("finestra", i), r, h.hover, names[i]);
            if h.clicked {
                self.act([Act::Minimize, if self.full { Act::Fullscreen } else { Act::Maximize }, Act::Close][i].clone());
            }
        }
        let mut right = w - bw * 3.0 - 44.0;
        let gear = rect(right, 5.0, 38.0, TOP - 10.0);
        if self.ui.icon(&mut self.g, id("impostazioni", 0), gear, GEAR, 15.0, self.modal == Modal::Settings, "Impostazioni") {
            self.modal = if self.modal == Modal::Settings { Modal::None } else { Modal::Settings };
            self.set_scroll = Scroll::default();
        }
        if matches!(self.upd, crate::app::Upd::Available(_)) {
            self.g.circle(gear.r() - 9.0, gear.y + 8.0, 4.0, self.ui.accent);
        }
        // Apri con
        let ow = 116.0;
        let b = rect(6.0, 6.0, ow, TOP - 12.0);
        let have = self.entry().is_some();
        let h = self.ui.hit(id("apricon", 0), b);
        let on = self.menu.is_some();
        self.g.round(b, 5.0, if on { rgba(0xffffff, 0.1) } else { HOVER.a(if have { h.t } else { 0.0 }) });
        let c = if have { TEXT } else { FAINT };
        self.g.icon(rect(b.x + 6.0, b.y, 24.0, b.h), '\u{E7AC}', 15.0, c);
        self.g.text(rect(b.x + 33.0, b.y, 60.0, b.h), "Apri con", BODY, Al::L, c);
        self.g.icon(rect(b.r() - 23.0, b.y, 16.0, b.h), '\u{E70D}', 9.0, c.a(0.7));
        if have && h.hover && !self.ui.down && self.menu.is_none() && self.modal == Modal::None {
            self.menu = Some(Instant::now());
            self.menu_scroll = Scroll::default();
        }
        // Pallini dei formati, con i simboli "tutti", "nessuno" e "solo foto e video" staccati a destra
        let left = b.r() + 14.0;
        right -= 8.0;
        let tools = 106.0;
        let room = (right - left - tools - 14.0).max(0.0);
        let labels: Vec<(String, usize, f32)> =
            self.labels.iter().map(|l| (l.name.clone(), l.count)).collect::<Vec<_>>().into_iter().map(|(n, c)| { let w = self.g.measure(&n, Ts(115, 600)) + 20.0; (n, c, w) }).collect();
        let total: f32 = labels.iter().map(|l| l.2 + 6.0).sum();
        let used = total.min(room);
        let start = left + (room - used) / 2.0;
        self.chip_scroll = self.chip_scroll.clamp(0.0, (total - room).max(0.0));
        let clip = rect(start, 0.0, used, TOP);
        let mut toggle = None;
        self.g.clip(clip);
        let mut x = start - self.chip_scroll;
        for (i, (n, c, cw)) in labels.iter().enumerate() {
            let r = rect(x, TOP / 2.0 - 12.0, *cw, 24.0);
            x += cw + 6.0;
            if r.r() < clip.x || r.x > clip.r() {
                continue;
            }
            let on = !self.off.contains(n);
            let h = self.ui.hit(id("pallino", i), r);
            let over = h.hover && clip.has(self.ui.mx, self.ui.my);
            if on {
                self.g.round(r, 7.0, self.ui.accent.a(0.2 + 0.1 * h.t));
                self.g.border(r, 7.0, self.ui.accent.a(0.55));
                self.g.text(r, n, Ts(115, 600), Al::C, TEXT);
            } else {
                self.g.round(r, 7.0, rgba(0xffffff, 0.06 * h.t));
                self.g.border(r, 7.0, rgba(0xffffff, 0.12));
                self.g.text(r, n, Ts(115, 600), Al::C, FAINT);
            }
            self.ui.tip(id("pallino", i), r, over, &format!("{} file. Clic: {}. Doppio clic: solo questo", fmt_int(*c as u64), if on { "nascondi" } else { "mostra" }));
            if h.clicked && clip.has(self.ui.mx, self.ui.my) {
                toggle = Some(n.clone());
            }
        }
        self.g.unclip();
        if let Some(n) = toggle {
            // Secondo clic ravvicinato sullo stesso pallino: resta solo quello.
            let solo = self.chip_click.as_ref().is_some_and(|(m, t)| *m == n && t.elapsed() < Duration::from_millis(350));
            self.chip_click = Some((n.clone(), Instant::now()));
            self.filter(|o, all| {
                if solo {
                    *o = all.iter().map(|l| l.name.clone()).filter(|l| *l != n).collect();
                } else if !o.remove(&n) {
                    o.insert(n);
                }
            });
        }
        if !labels.is_empty() {
            let sx = start + used + 12.0;
            self.g.fill(rect(sx - 5.0, TOP / 2.0 - 9.0, 1.0, 18.0), LINE);
            if self.ui.icon(&mut self.g, id("tutti", 1), rect(sx + 2.0, 8.0, 30.0, TOP - 16.0), CHECK, 15.0, false, "Seleziona tutti (A)") {
                self.filter(|o, _| o.clear());
            }
            if self.ui.icon(&mut self.g, id("nessuno", 1), rect(sx + 34.0, 8.0, 30.0, TOP - 16.0), UNCHECK, 15.0, false, "Deseleziona tutti") {
                self.filter(|o, all| *o = all.iter().map(|l| l.name.clone()).collect());
            }
            let m = rect(sx + 66.0, 8.0, 32.0, TOP - 16.0);
            let on = self.only_media();
            if self.ui.icon(&mut self.g, id("media", 1), m, '\u{E8B9}', 15.0, on, if on { "Mostra di nuovo tutto (V)" } else { "Solo foto e video (V)" }) {
                self.toggle_media();
            }
            // Un triangolino "play" sull'angolo: foto, ma anche video.
            let (x, y) = (m.cx() + 7.0, m.cy() + 6.0);
            self.g.circle(x, y, 6.0, if on { BAR.mix(self.ui.accent, 0.22) } else { BAR });
            self.g.polygon(&[(x - 2.5, y - 4.0), (x + 4.0, y), (x - 2.5, y + 4.0)], if on { self.ui.accent } else { TEXT });
            self.caption_free = vec![b, rect(start, 0.0, used + 112.0, TOP), rect(gear.x, 0.0, w - gear.x, TOP)];
        } else {
            self.caption_free = vec![b, rect(gear.x, 0.0, w - gear.x, TOP)];
        }
        self.chips = clip;
        self.ui.layer = 0;
    }

    // ------------------------------------------------------------ barra in basso

    fn bottom_bar(&mut self, v: Rect) {
        self.ui.layer = 2;
        let bar = rect(0.0, v.h - BOTTOM, v.w, BOTTOM);
        self.ui.cover(bar);
        self.g.fill(bar, BAR);
        let btn = |x: f32| rect(x, bar.y + 3.0, 34.0, BOTTOM - 6.0);
        // Ogni cosa ha il suo posto fisso, che ci sia o no: passando da un file all'altro nulla si sposta.
        let mut x = v.w - 40.0;
        if self.ui.icon(&mut self.g, id("schermo", 0), btn(x), if self.full { '\u{E73F}' } else { '\u{E740}' }, 14.0, self.full, "Schermo intero (F)") {
            self.act(Act::Fullscreen);
        }
        x -= 36.0;
        if self.ui.icon(&mut self.g, id("info", 0), btn(x), '\u{E946}', 15.0, self.set.info_open, "Informazioni (I)") {
            self.toggle_info();
        }
        let Some(e) = self.entry().cloned() else {
            self.ui.layer = 0;
            return;
        };
        x -= 36.0;
        if matches!(e.kind, Kind::Image | Kind::Video | Kind::Pdf) && self.ui.icon(&mut self.g, id("ruota", 0), btn(x), '\u{E7AD}', 14.0, false, "Ruota (R)") {
            self.rotate(1);
        }
        x -= 58.0;
        let p = self.percent().filter(|_| !self.handler_on).map(|p| format!("{}%", p.round()));
        if let Some(p) = self.hold("zoom", e.kind, p) {
            let r = rect(x, bar.y + 3.0, 54.0, BOTTOM - 6.0);
            let h = self.ui.hit(id("zoom", 0), r);
            self.g.round(r, 5.0, HOVER.a(h.t));
            self.g.text(r, &p, SMALL, Al::C, TEXT);
            self.ui.tip(id("zoom", 0), r, h.hover, "Adatta (0), dimensioni reali (1), Ctrl + rotella");
            if h.clicked {
                if (self.view.zoom - 1.0).abs() > 0.01 { self.fit() } else { self.actual_size(None) }
            }
        }
        x -= 8.0;
        // Colonne da destra: posizione, peso, dimensioni, durata. La larghezza è quella del caso più lungo.
        let total = fmt_int(self.vis.len() as u64);
        let dims = self.pixels().map(|(w, h)| format!("{w} × {h}"));
        let time = self.media.as_ref().map(|m| m.dur()).filter(|d| *d > 0.0).map(fmt_time);
        let mut cols = [
            (format!("{total} di {total}").replace(|c: char| c.is_ascii_digit(), "0"), self.position().map(|p| format!("{} di {total}", fmt_int(p as u64 + 1))), 0.0),
            ("0000 MB".into(), Some(fmt_size(e.size)), 0.0),
            ("00000 × 00000".into(), self.hold("dimensioni", e.kind, dims), 20.0),
            ("0:00:00".into(), self.hold("durata", e.kind, time), 0.0),
        ]
        .map(|(s, v, extra)| (self.g.measure(&s, SMALL) + extra + 22.0, v, extra));
        // In una finestra stretta il percorso conta più di posizione, peso e durata, in quest'ordine.
        for i in [0, 1, 3, 2] {
            if cols.iter().map(|c| c.0).sum::<f32>() > x - 200.0 {
                cols[i].0 = 0.0;
            }
        }
        for (i, (w, s, extra)) in cols.iter().enumerate() {
            x -= w;
            let Some(s) = s.as_ref().filter(|_| *w > 0.0) else { continue };
            self.g.fill(rect(x, bar.y + 11.0, 1.0, bar.h - 22.0), LINE);
            let mut c = DIM;
            if let (0, Some(t)) = (i, self.edge) {
                // Primo o ultimo file: il numero si accende un attimo.
                let k = 1.0 - t.elapsed().as_secs_f32() / 0.7;
                if k > 0.0 {
                    c = DIM.mix(self.ui.accent, k);
                    self.ui.animating = true;
                } else {
                    self.edge = None;
                }
            }
            self.g.text(rect(x + 11.0, bar.y, w - extra - 11.0, bar.h), s, SMALL, Al::L, c);
            if i == 2 && self.oversize() {
                self.light_mark(rect(x + w - extra - 6.0, bar.y + 5.0, 22.0, bar.h - 10.0));
            }
        }
        let p = e.path.to_string_lossy().to_string();
        let r = rect(8.0, bar.y + 3.0, (x - 20.0).max(20.0), bar.h - 6.0);
        let s = ellipsize_path(&mut self.g, &p, SMALL, r.w - 12.0);
        let r = rect(r.x, r.y, (self.g.measure(&s, SMALL) + 14.0).min(r.w), r.h);
        let h = self.ui.hit(id("percorso", 0), r);
        self.g.round(r, 5.0, HOVER.a(h.t));
        self.g.text(rect(r.x + 6.0, r.y, r.w, r.h), &s, SMALL, Al::L, TEXT);
        self.ui.tip(id("percorso", 0), r, h.hover, "Mostra nella cartella (Ctrl+E)");
        if h.clicked {
            self.reveal();
        }
        self.ui.layer = 0;
    }

    /// Mentre il file nuovo si carica, conserva per un istante il dato del precedente (se dello stesso tipo).
    fn hold(&mut self, what: &'static str, kind: Kind, v: Option<String>) -> Option<String> {
        match v {
            Some(v) => {
                self.held.insert(what, (kind, v.clone()));
                Some(v)
            }
            None if self.nav_at.elapsed() < HOLD => self.held.get(what).filter(|h| h.0 == kind).map(|h| h.1.clone()),
            None => None,
        }
    }

    /// Segnalino accanto alla risoluzione di un video più grande dello schermo.
    fn light_mark(&mut self, r: Rect) {
        let Some(d) = self.pixels() else { return };
        let light = self.lightened();
        let s = self.shown_size(d);
        let tip = if light {
            format!("Versione leggera: mostrato a {} × {}. Clic: piena risoluzione", s.0, s.1)
        } else {
            "Piena risoluzione. Clic: versione leggera".to_string()
        };
        let h = self.ui.hit(id("leggero", 0), r);
        self.g.round(r, 5.0, if light { self.ui.accent.a(0.2 + 0.1 * h.t) } else { HOVER.a(h.t) });
        self.g.icon(r, '\u{E945}', 12.0, if light { self.ui.accent } else { FAINT });
        self.ui.tip(id("leggero", 0), r, h.hover, &tip);
        if h.clicked {
            if self.full_video || !self.set.light_video {
                self.full_video = false;
                self.set.light_video = true;
            } else {
                self.full_video = true;
            }
        }
    }

    /// Dimensioni in pixel, dove hanno senso.
    fn pixels(&self) -> Option<(u32, u32)> {
        let k = self.entry()?.kind;
        if let (Kind::Video, crate::media::Status::Ready(Some(d))) = (k, self.media_dims.get()) {
            return Some(d);
        }
        match &*self.slot()?.item {
            Item::Img { fw, fh, .. } if k == Kind::Image => Some((*fw, *fh)),
            _ => None,
        }
    }

    /// Finché i dati del file nuovo non ci sono tutti restano quelli di prima: niente sfarfallio.
    fn info_rows(&mut self) -> Rows {
        let Some(e) = self.entry().cloned() else { return vec![] };
        let key = Key::of(&e, 0);
        if !self.info_ready() && self.info_at.elapsed() < Self::INFO_WAIT {
            return self.panel.as_ref().map(|p| p.1.clone()).unwrap_or_default();
        }
        let mut rows = vec![("Nome".to_string(), e.name.clone()), ("Tipo".into(), e.label.clone())];
        if let Some((w, h)) = self.pixels() {
            let mp = format!("{:.1}", w as f64 * h as f64 / 1e6).replace('.', ",");
            let mp = if e.kind == Kind::Image { format!("  ({mp} MP)") } else { String::new() };
            rows.push(("Dimensioni".into(), format!("{} × {} pixel{mp}", fmt_int(w as u64), fmt_int(h as u64))));
        }
        if self.pages() > 1 {
            rows.push(("Pagine".into(), self.pages().to_string()));
        }
        if let Some(Item::Text(t)) = self.slot().map(|s| &*s.item) {
            rows.push(("Righe".into(), fmt_int(t.lines.len() as u64)));
            rows.push(("Codifica".into(), t.encoding.into()));
        }
        rows.push(("Peso".into(), format!("{} ({} byte)", fmt_size(e.size), fmt_int(e.size))));
        if let Some(t) = e.mtime {
            rows.push(("Modificato".into(), fmt_date(t)));
        }
        if let Some(v) = self.infos.get(&key) {
            rows.extend(v.iter().filter(|(k, _)| k != "Pagine" || self.pages() < 2).cloned());
        }
        if let Some(m) = &self.media {
            rows.push(("Riproduzione".into(), m.name().into()));
        }
        rows.push(("Cartella".into(), e.path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()));
        self.panel = Some((key, rows.clone()));
        rows
    }

    fn info_panel(&mut self, r: Rect) {
        self.ui.layer = 1;
        self.ui.cover(r);
        self.g.fill(r, SIDE);
        self.g.fill(rect(r.x, r.y, 1.0, r.h), LINE);
        self.g.text(rect(r.x + 18.0, r.y + 12.0, 200.0, 28.0), "Informazioni", Ts(160, 600), Al::L, TEXT);
        if self.ui.icon(&mut self.g, id("chiudi-info", 0), rect(r.r() - 42.0, r.y + 10.0, 32.0, 30.0), '\u{E8BB}', 10.0, false, "Chiudi (I)") {
            self.toggle_info();
        }
        let rows = self.info_rows();
        let body = rect(r.x + 1.0, r.y + 50.0, r.w - 1.0, r.h - 50.0);
        self.g.clip(body);
        let y0 = body.y - self.info_scroll.step(&mut self.ui);
        let mut y = y0;
        for (k, v) in &rows {
            let h = self.g.para_height(v, BODY, r.w - 36.0);
            self.g.text(rect(r.x + 18.0, y, r.w - 36.0, 18.0), k, SMALL, Al::L, DIM);
            self.g.para(rect(r.x + 18.0, y + 18.0, r.w - 36.0, h + 4.0), v, BODY, Al::L, TEXT);
            y += h + 32.0;
        }
        self.g.unclip();
        self.info_scroll.fit(y - y0, body.h);
        self.info_scroll.bar(&self.g, rect(r.r() - 8.0, body.y, 4.0, body.h - 6.0));
        self.ui.layer = 0;
    }

    // ------------------------------------------------------------ menu "Apri con"

    fn open_menu(&mut self, v: Rect) {
        let Some(since) = self.menu else { return };
        let Some(e) = self.entry().cloned() else {
            self.menu = None;
            return;
        };
        self.ui.layer = 4;
        let apps = self.apps.get(&e.ext).cloned();
        let (cw, rh, head) = (250.0, 36.0, 34.0);
        let empty = crate::openwith::Apps::default();
        let (loading, a) = match &apps {
            Some(Some(a)) => (false, a),
            Some(None) => (true, &empty),
            None => (false, &empty),
        };
        let rows = a.view.len().max(a.edit.len()).max(1) as f32;
        let foot = 84.0;
        let max_h = (v.h - TOP - 20.0 - head - foot).max(rh);
        let list_h = (rows * rh).min(max_h);
        let m = rect(6.0, TOP - 2.0, cw * 2.0 + 13.0, head + list_h + foot);
        self.ui.cover(m);
        self.ui.cover(rect(6.0, 6.0, 116.0, TOP));
        self.g.shadow(m, 8.0);
        self.g.round(m, 8.0, PANEL);
        self.g.border(m, 8.0, LINE);
        self.menu_scroll.fit(rows * rh, list_h);
        let scroll = self.menu_scroll.step(&mut self.ui);
        let mut go = None;
        for (c, (title, list)) in [("Visualizza", &a.view), ("Modifica", &a.edit)].into_iter().enumerate() {
            let x = m.x + 6.0 + c as f32 * (cw + 1.0);
            self.g.text(rect(x + 10.0, m.y + 4.0, cw - 20.0, head - 4.0), title, Ts(120, 600), Al::L, DIM);
            let body = rect(x, m.y + head, cw, list_h);
            if list.is_empty() {
                let s = if loading { "Cerco i programmi…" } else { "Nessun programma trovato" };
                self.g.text(rect(x + 10.0, body.y, cw - 20.0, rh), s, BODY, Al::L, FAINT);
            }
            self.g.clip(body);
            for (i, it) in list.iter().enumerate() {
                let r = rect(x, body.y + i as f32 * rh - scroll, cw - 2.0, rh);
                if r.b() < body.y || r.y > body.b() {
                    continue;
                }
                let h = self.ui.hit(id(title, i), r);
                let inside = body.has(self.ui.mx, self.ui.my);
                self.g.round(r.inset(2.0, 1.0), 5.0, HOVER.a(if inside { h.t } else { 0.0 }));
                let key = (e.ext.clone(), format!("{c}{i}"));
                let g = &self.g;
                let ic = self.app_icons.entry(key).or_insert_with(|| it.icon.as_ref().and_then(|i| g.upload(i).ok())).clone();
                let ir = rect(r.x + 10.0, r.cy() - 10.0, 20.0, 20.0);
                match ic {
                    Some(b) => self.g.image(&b, ir, 1.0, true),
                    None => self.g.icon(ir, '\u{E8A5}', 15.0, DIM),
                }
                self.g.text(rect(r.x + 40.0, r.y, r.w - 46.0, r.h), &it.name, BODY, Al::L, TEXT);
                if h.clicked && inside {
                    go = Some((it.launch.clone(), it.name.clone()));
                }
            }
            self.g.unclip();
        }
        self.menu_scroll.bar(&self.g, rect(m.r() - 7.0, m.y + head, 4.0, list_h));
        self.g.fill(rect(m.x + 6.0 + cw, m.y + 8.0, 1.0, head + list_h - 8.0), LINE);
        let fy = m.y + head + list_h + 6.0;
        self.g.fill(rect(m.x + 8.0, fy - 3.0, m.w - 16.0, 1.0), LINE);
        for (i, (glyph, s)) in [('\u{E712}', "Scegli un altro programma…"), ('\u{E838}', "Mostra nella cartella")].into_iter().enumerate() {
            let r = rect(m.x + 6.0, fy + i as f32 * 36.0, m.w - 12.0, 36.0);
            let h = self.ui.hit(id("menu-fondo", i), r);
            self.g.round(r.inset(2.0, 1.0), 5.0, HOVER.a(h.t));
            self.g.icon(rect(r.x + 10.0, r.y, 20.0, r.h), glyph, 14.0, DIM);
            self.g.text(rect(r.x + 40.0, r.y, r.w - 50.0, r.h), s, BODY, Al::L, TEXT);
            if h.clicked {
                self.menu = None;
                if i == 0 {
                    self.act(Act::OpenWithDialog(e.path.clone()));
                } else {
                    self.reveal();
                }
            }
        }
        if let Some((l, n)) = go {
            self.launch(l, n);
        }
        // Si chiude quando il mouse esce, con un attimo di tolleranza.
        let (x, y) = (self.ui.mx, self.ui.my);
        let keep = rect(m.x - 12.0, 0.0, m.w + 24.0, m.b() + 14.0);
        let inside = keep.has(x, y) && (y > TOP - 4.0 || x < 130.0);
        if self.menu.is_some() {
            if inside {
                self.menu = Some(Instant::now());
            } else if since.elapsed() > Duration::from_millis(280) || self.ui.pressed {
                self.menu = None;
            }
            self.ui.animating |= !inside;
        }
        self.ui.layer = 0;
    }

    // ------------------------------------------------------------ pannelli

    fn modals(&mut self, v: Rect) {
        if self.modal == Modal::None {
            return;
        }
        self.ui.layer = 6;
        self.ui.cover(rect(0.0, TOP, v.w, v.h));
        self.g.fill(rect(0.0, TOP, v.w, v.h - TOP), rgba(0x000000, 0.5));
        let (w, h) = (640f32.min(v.w - 24.0), (v.h - TOP - 32.0).min(660.0));
        let r = rect(v.w / 2.0 - w / 2.0, TOP + (v.h - TOP - h) / 2.0, w, h);
        self.g.shadow(r, 9.0);
        self.g.round(r, 9.0, SHEET);
        self.g.border(r, 9.0, LINE);
        let keys = self.modal == Modal::Keys;
        let mut left = r.x + 24.0;
        if keys {
            if self.ui.icon(&mut self.g, id("indietro", 0), rect(r.x + 14.0, r.y + 14.0, 34.0, 32.0), '\u{E72B}', 13.0, false, "Torna alle impostazioni") {
                self.modal = Modal::Settings;
            }
            left += 32.0;
        }
        let title = if keys { "Scorciatoie da tastiera" } else { "Impostazioni" };
        self.g.text(rect(left, r.y + 14.0, 400.0, 32.0), title, TITLE, Al::L, TEXT);
        let mut close = self.ui.icon(&mut self.g, id("chiudi", 0), rect(r.r() - 48.0, r.y + 14.0, 34.0, 32.0), '\u{E8BB}', 11.0, false, "Chiudi (Esc)");
        close |= self.ui.pressed && !r.has(self.ui.mx, self.ui.my) && self.ui.my > TOP;
        let body = rect(r.x + 1.0, r.y + 58.0, r.w - 2.0, r.h - 66.0);
        self.g.clip(body);
        let mut scroll = if keys { self.keys_scroll } else { self.set_scroll };
        let y0 = body.y - scroll.step(&mut self.ui);
        let y = if keys { self.key_rows(body, y0) } else { self.settings_rows(body, y0) };
        self.g.unclip();
        scroll.fit(y - y0, body.h);
        scroll.bar(&self.g, rect(r.r() - 9.0, body.y, 4.0, body.h));
        if keys {
            self.keys_scroll = scroll;
        } else {
            self.set_scroll = scroll;
        }
        if close {
            self.modal = Modal::None;
            self.set.save();
        }
        self.ui.layer = 0;
    }

    fn key_rows(&mut self, b: Rect, mut y: f32) -> f32 {
        const K: [(&str, &str); 28] = [
            ("← →", "File precedente / successivo"),
            ("Rotella", "File precedente / successivo (quanti, si sceglie nelle impostazioni)"),
            ("Ctrl + rotella", "Zoom"),
            ("Rotella sul volume", "Alza / abbassa il volume"),
            ("Rotella su 1×", "Riproduzione più veloce / più lenta"),
            ("Maiusc + rotella", "Pagine di un documento, righe di un testo"),
            ("Spazio", "Riproduci / pausa (video, audio, GIF)"),
            ("Home   Fine", "Primo / ultimo file"),
            ("Pag↑ Pag↓", "Pagina del documento, oppure salto di più file"),
            ("↑ ↓", "Volume, pagina o scorrimento del testo"),
            ("Maiusc + ← →", "Indietro / avanti di 5 secondi"),
            ("Ctrl + ← →", "Indietro / avanti di 30 secondi"),
            (",   .", "Riproduzione più lenta / più veloce"),
            ("M", "Muto"),
            ("L", "Ripeti il video o il brano"),
            ("+   -", "Ingrandisci / riduci"),
            ("0", "Adatta alla finestra"),
            ("1", "Dimensioni reali (100%)"),
            ("Doppio clic", "Dimensioni reali; schermo intero per i video"),
            ("R", "Ruota la visualizzazione (Maiusc: verso opposto)"),
            ("F   F11   Invio", "Schermo intero (Esc per uscire)"),
            ("I", "Informazioni sul file"),
            ("A", "Seleziona tutti i formati"),
            ("V", "Solo foto e video, oppure di nuovo tutto"),
            ("Ctrl + O", "Apri un file"),
            ("Ctrl + C", "Copia il file"),
            ("Ctrl + E", "Mostra nella cartella"),
            ("F1", "Queste scorciatoie"),
        ];
        for (i, (k, s)) in K.iter().enumerate() {
            let r = rect(b.x + 18.0, y, b.w - 36.0, 32.0);
            if i % 2 == 0 {
                self.g.round(r, 5.0, rgba(0xffffff, 0.03));
            }
            self.g.text(rect(r.x + 12.0, r.y, 150.0, r.h), k, STRONG, Al::L, self.ui.accent);
            self.g.text(rect(r.x + 170.0, r.y, r.w - 180.0, r.h), s, BODY, Al::L, TEXT);
            y += 32.0;
        }
        y + 10.0
    }

    fn head(&mut self, b: Rect, y: &mut f32, s: &str) {
        *y += 8.0;
        self.g.text(rect(b.x + 24.0, *y, b.w - 48.0, 28.0), s, STRONG, Al::L, self.ui.accent);
        *y += 32.0;
    }

    fn row(&mut self, b: Rect, y: &mut f32, title: &str, sub: &str) -> Rect {
        let h = if sub.is_empty() { 44.0 } else { 58.0 };
        let r = rect(b.x + 18.0, *y, b.w - 36.0, h);
        *y += h + 4.0;
        self.g.round(r, 6.0, rgba(0xffffff, 0.045));
        if sub.is_empty() {
            self.g.text(rect(r.x + 14.0, r.y, r.w - 28.0, r.h), title, BODY, Al::L, TEXT);
        } else {
            self.g.text(rect(r.x + 14.0, r.y + 9.0, r.w - 28.0, 20.0), title, BODY, Al::L, TEXT);
            self.g.text(rect(r.x + 14.0, r.y + 29.0, r.w - 28.0, 18.0), sub, SMALL, Al::L, DIM);
        }
        rect(r.x + 14.0, r.y, r.w - 28.0, r.h)
    }

    /// Scelta fra poche opzioni; restituisce l'indice premuto.
    fn choice(&mut self, r: Rect, key: &str, opts: &[&str], cur: usize) -> Option<usize> {
        let ws: Vec<f32> = opts.iter().map(|o| self.g.measure(o, BODY) + 22.0).collect();
        let w: f32 = ws.iter().sum();
        let mut x = r.r() - w - 4.0;
        let bg = rect(x - 2.0, r.cy() - 15.0, w + 4.0, 30.0);
        self.g.round(bg, 6.0, rgba(0x000000, 0.3));
        let mut out = None;
        for (i, (o, w)) in opts.iter().zip(&ws).enumerate() {
            let q = rect(x, r.cy() - 13.0, *w, 26.0);
            x += w;
            let h = self.ui.hit(id(key, i), q);
            if i == cur {
                self.g.round(q, 5.0, self.ui.accent);
            } else {
                self.g.round(q, 5.0, HOVER.a(h.t));
            }
            self.g.text(q, o, BODY, Al::C, if i == cur { INK } else { TEXT });
            if h.clicked && i != cur {
                out = Some(i);
            }
        }
        out
    }

    fn switch(&mut self, b: Rect, y: &mut f32, title: &str, sub: &str, get: fn(&mut crate::settings::Settings) -> &mut bool) -> bool {
        let r = self.row(b, y, title, sub);
        self.ui.toggle(&mut self.g, id(title, 0), r, get(&mut self.set))
    }

    fn settings_rows(&mut self, b: Rect, mut y: f32) -> f32 {
        let y = &mut y;
        // Il titolo del pannello copre le righe che scorrono sotto.
        let hidden = !b.has(self.ui.mx, self.ui.my);
        let save = (self.ui.mx, self.ui.my);
        if hidden && self.ui.active == 0 {
            (self.ui.mx, self.ui.my) = (-1e4, -1e4);
        }

        self.head(b, y, "Navigazione");
        let r = self.row(b, y, "File per ogni scatto della rotella", "Le frecce e i triangolini si spostano sempre di uno");
        const ST: [u32; 5] = [1, 2, 3, 5, 10];
        if let Some(i) = self.choice(r, "rotella", &["1", "2", "3", "5", "10"], ST.iter().position(|s| *s == self.set.wheel_step).unwrap_or(9)) {
            self.set.wheel_step = ST[i];
        }
        let r = self.row(b, y, "Ordina per", "");
        const SO: [Sort; 4] = [Sort::Name, Sort::Date, Sort::Size, Sort::Type];
        if let Some(i) = self.choice(r, "ordine", &["Nome", "Data", "Peso", "Tipo"], SO.iter().position(|s| *s == self.set.sort).unwrap_or(0)) {
            self.set.sort = SO[i];
            self.rescan();
        }
        let mut re = self.switch(b, y, "Ordine inverso", "", |s| &mut s.descending);
        self.switch(b, y, "Dall'ultimo file torna al primo", "", |s| &mut s.wrap);
        re |= self.switch(b, y, "Mostra i file nascosti", "", |s| &mut s.show_hidden);
        re |= self.switch(b, y, "Mostra anche i file senza anteprima", "Archivi, programmi e altri formati: si vedono icona e dati", |s| &mut s.show_other);
        if re {
            self.rescan();
        }

        self.head(b, y, "Visualizzazione");
        let r = self.row(b, y, "Sfondo", "");
        const BG: [Backdrop; 3] = [Backdrop::Dark, Backdrop::Black, Backdrop::Gray];
        if let Some(i) = self.choice(r, "sfondo", &["Scuro", "Nero", "Grigio"], BG.iter().position(|s| *s == self.set.backdrop).unwrap_or(0)) {
            self.set.backdrop = BG[i];
        }
        let r = self.row(b, y, "Colore", "Il fuoco dell'icona, oppure il colore scelto in Windows");
        if let Some(i) = self.choice(r, "colore", &["Fuoco", "Windows"], (self.set.tint == Tint::Windows) as usize) {
            self.set.tint = [Tint::Fire, Tint::Windows][i];
            self.retint();
        }
        self.switch(b, y, "Ingrandisci le immagini piccole", "Riempiono la finestra anche se perdono nitidezza", |s| &mut s.upscale);
        self.switch(b, y, "Mantieni lo zoom cambiando file", "Utile per confrontare scatti simili", |s| &mut s.keep_zoom);

        self.head(b, y, "Video e audio");
        let r = self.row(b, y, "Video più grandi dello schermo (4K…)", "Leggera: alla risoluzione dello schermo, più fluida");
        if let Some(i) = self.choice(r, "leggeri", &["Leggera", "Piena"], !self.set.light_video as usize) {
            self.set.light_video = i == 0;
            self.full_video = false;
        }
        self.switch(b, y, "Avvia subito i video", "", |s| &mut s.autoplay_video);
        self.switch(b, y, "Avvia subito l'audio", "", |s| &mut s.autoplay_audio);
        self.switch(b, y, "Nascondi i comandi durante il video", "", |s| &mut s.autohide);

        self.head(b, y, "Documenti");
        if self.switch(b, y, "Usa l'anteprima di Microsoft Office", "Più fedele ma più lenta; richiede Office installato", |s| &mut s.office_handler) {
            let p = self.entry().filter(|e| e.kind == Kind::Office).map(|e| e.path.clone());
            if let Some(p) = p {
                self.open(&p);
            }
        }

        self.head(b, y, "Programma");
        let r = self.row(b, y, &format!("Palantir {}", update::VERSION), "");
        let (s, label): (String, Option<&str>) = match &self.upd {
            Upd::Idle => (String::new(), Some("Cerca aggiornamenti")),
            Upd::Checking => ("Controllo in corso…".into(), None),
            Upd::Latest => ("Hai l'ultima versione".into(), Some("Ricontrolla")),
            Upd::Available(r) => (format!("Disponibile la {}", r.version), Some("Aggiorna")),
            Upd::Downloading(p) => (format!("Scarico l'aggiornamento: {:.0}%", p * 100.0), None),
            Upd::Failed(_) => (String::new(), Some("Riprova")),
            Upd::Installing => ("Avvio l'installazione…".into(), None),
        };
        let mut right = r.r();
        if let Some(l) = label {
            let w = self.g.measure(l, STRONG) + 28.0;
            right -= w;
            let ready = matches!(self.upd, Upd::Available(_));
            if self.ui.button(&mut self.g, id("aggiorna", 0), rect(right, r.cy() - 15.0, w, 30.0), l, ready) {
                match self.upd.clone() {
                    Upd::Available(rel) => self.install_update(rel),
                    _ => self.check_updates(false),
                }
            }
        }
        self.g.text(rect(r.x + 150.0, r.y, right - r.x - 162.0, r.h), &s, BODY, Al::R, DIM);
        if let Upd::Failed(e) = self.upd.clone() {
            let h = self.g.para_height(&e, SMALL, b.w - 64.0);
            self.g.para(rect(b.x + 32.0, *y, b.w - 64.0, h + 4.0), &e, SMALL, Al::L, rgb(0xff99a4));
            *y += h + 10.0;
        }
        self.switch(b, y, "Controlla gli aggiornamenti all'avvio", "", |s| &mut s.check_updates);
        let r = self.row(b, y, "Programma predefinito", "Windows chiede di sceglierlo dalle sue impostazioni");
        if self.ui.button(&mut self.g, id("predefinito", 0), rect(r.r() - 120.0, r.cy() - 15.0, 120.0, 30.0), "Imposta", false) {
            crate::openwith::open_uri("ms-settings:defaultapps?registeredAppUser=Palantir");
        }
        let r = self.row(b, y, "Scorciatoie da tastiera", "");
        if self.ui.button(&mut self.g, id("tasti", 0), rect(r.r() - 120.0, r.cy() - 15.0, 120.0, 30.0), "Mostra", false) {
            self.modal = Modal::Keys;
            self.keys_scroll = Scroll::default();
        }
        (self.ui.mx, self.ui.my) = save;
        *y + 10.0
    }

    fn draw_toast(&mut self, a: Rect) {
        let Some((s, t)) = self.toast.clone() else { return };
        let ms = t.elapsed().as_millis() as f32;
        if ms > 1300.0 {
            self.toast = None;
            return;
        }
        let k = ((1300.0 - ms) / 180.0).clamp(0.0, 1.0);
        if k < 1.0 {
            self.ui.animating = true;
        }
        let w = (self.g.measure(&s, STRONG) + 36.0).min(a.w - 40.0);
        let r = rect(a.cx() - w / 2.0, a.y + 18.0, w, 34.0);
        self.g.round(r, 8.0, PANEL.a(0.94 * k));
        self.g.border(r, 8.0, LINE.a(k));
        self.g.text(r, &s, STRONG, Al::C, TEXT.a(k));
    }
}

fn shape_item(g: &Gfx, r: Rect, shape: &Shape, fill: Option<(u32, f32)>, stroke: Option<(u32, f32)>) {
    let dc = &g.dc;
    let f = fill.and_then(|c| g.brush(rgba(c.0, c.1)).ok());
    let s = stroke.and_then(|c| g.brush(rgb(c.0)).ok().map(|b| (b, c.1)));
    unsafe {
        match shape {
            Shape::Rect | Shape::Round(_) => {
                let rad = if let Shape::Round(k) = shape { *k } else { 0.0 };
                let q = D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: rad, radiusY: rad };
                if let Some(b) = &f {
                    if rad == 0.0 { dc.FillRectangle(&r.d2d(), b) } else { dc.FillRoundedRectangle(&q, b) }
                }
                if let Some((b, w)) = &s {
                    if rad == 0.0 { dc.DrawRectangle(&r.d2d(), b, *w, None) } else { dc.DrawRoundedRectangle(&q, b, *w, None) }
                }
            }
            Shape::Ellipse => {
                let e = D2D1_ELLIPSE { point: Vector2::new(r.cx(), r.cy()), radiusX: r.w / 2.0, radiusY: r.h / 2.0 };
                if let Some(b) = &f {
                    dc.FillEllipse(&e, b);
                }
                if let Some((b, w)) = &s {
                    dc.DrawEllipse(&e, b, *w, None);
                }
            }
            Shape::Path(v) => {
                let Ok(fac) = dc.GetFactory() else { return };
                let Ok(geo) = fac.CreatePathGeometry() else { return };
                let Ok(k) = geo.Open() else { return };
                let mut open = false;
                for seg in v {
                    match *seg {
                        Seg::Move(x, y) => {
                            if open {
                                k.EndFigure(D2D1_FIGURE_END_OPEN);
                            }
                            k.BeginFigure(Vector2::new(x, y), D2D1_FIGURE_BEGIN_FILLED);
                            open = true;
                        }
                        Seg::Line(x, y) if open => k.AddLine(Vector2::new(x, y)),
                        Seg::Cubic(a, b, c, d, x, y) if open => k.AddBezier(&D2D1_BEZIER_SEGMENT { point1: Vector2::new(a, b), point2: Vector2::new(c, d), point3: Vector2::new(x, y) }),
                        Seg::Close if open => {
                            k.EndFigure(D2D1_FIGURE_END_CLOSED);
                            open = false;
                        }
                        _ => {}
                    }
                }
                if open {
                    k.EndFigure(D2D1_FIGURE_END_OPEN);
                }
                if k.Close().is_ok() {
                    if let Some(b) = &f {
                        dc.FillGeometry(&geo, b, None);
                    }
                    if let Some((b, w)) = &s {
                        dc.DrawGeometry(&geo, b, *w, None);
                    }
                }
            }
        }
    }
}
