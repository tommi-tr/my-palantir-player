//! Interfaccia "immediata": ogni fotogramma ridisegna i controlli e ne legge subito l'esito.
use crate::gfx::*;
use std::collections::HashMap;
use std::time::Instant;

pub use crate::theme::*;

pub struct Ui {
    pub mx: f32,
    pub my: f32,
    pub down: bool,
    pub pressed: bool,
    pub released: bool,
    pub accent: Color,
    pub animating: bool,
    pub layer: u8,
    pub active: u32,
    anims: HashMap<u32, f32>,
    covers: Vec<(u8, Rect)>,
    next_covers: Vec<(u8, Rect)>,
    tip: Option<(u32, String, Rect)>,
    tip_id: u32,
    tip_at: Instant,
    dt: f32,
    last: Instant,
    /// Pixel per unità, per allineare ciò che scorre.
    scale: f32,
}

/// Scorrimento morbido. La posizione segue la meta come un corpo legato a una molla senza rimbalzi:
/// velocità sempre continua, quindi niente scatti. Oltre i bordi resiste sempre di più, come un elastico,
/// e quando la rotella si ferma torna da sé con una molla più dolce.
#[derive(Clone, Copy, Default)]
pub struct Scroll {
    pub pos: f32,
    vel: f32,
    target: f32,
    /// Quanto si è tirato oltre il bordo (con segno), prima della resistenza.
    pull: f32,
    /// Secondi dall'ultimo movimento della rotella.
    still: f32,
    max: f32,
}

impl Scroll {
    /// Il massimo che l'elastico può cedere.
    const GIVE: f32 = 84.0;
    /// Prontezza della molla che segue la rotella e di quella che riporta al bordo.
    const FOLLOW: f32 = 24.0;
    const RETURN: f32 = 11.0;
    /// Pausa della rotella dopo la quale l'elastico torna.
    const HOLD: f32 = 0.09;

    pub fn wheel(&mut self, d: f32) {
        if self.max <= 0.0 {
            return;
        }
        self.still = 0.0;
        if self.pull * d < 0.0 {
            // Si torna indietro: l'elastico si molla subito.
            self.pull = 0.0;
        }
        let edge = self.target.clamp(0.0, self.max);
        let t = if self.pull != 0.0 { edge } else { edge + d };
        let beyond = if self.pull != 0.0 { d } else { t - t.clamp(0.0, self.max) };
        self.pull = (self.pull + beyond).clamp(-900.0, 900.0);
        let give = Self::GIVE * (1.0 - (-self.pull.abs() / (Self::GIVE * 3.0)).exp()) * self.pull.signum();
        self.target = t.clamp(0.0, self.max) + if self.pull != 0.0 { give } else { 0.0 };
    }

    /// Da chiamare a ogni fotogramma, prima di disegnare: dà la posizione da usare.
    pub fn step(&mut self, ui: &mut Ui) -> f32 {
        let rest = self.target.clamp(0.0, self.max);
        self.still += ui.dt;
        if self.still >= Self::HOLD || self.max <= 0.0 {
            self.target = rest;
            self.pull = 0.0;
        }
        let back = self.target == rest && !(0.0..=self.max).contains(&self.pos);
        let w = if back { Self::RETURN } else { Self::FOLLOW };
        // Molla smorzata al punto giusto, risolta esattamente: vale per qualunque durata del fotogramma.
        let (x, e) = (self.pos - self.target, (-w * ui.dt).exp());
        let c = self.vel + w * x;
        self.pos = self.target + (x + c * ui.dt) * e;
        self.vel = (self.vel - w * c * ui.dt) * e;
        if (self.pos - self.target).abs() < 0.2 && self.vel.abs() < 6.0 {
            self.pos = self.target;
            self.vel = 0.0;
        }
        ui.animating |= self.pos != self.target || self.target != rest;
        // A pixel interi: le scritte si allineano da sole ai pixel, i riquadri no, e insieme tremerebbero.
        (self.pos * ui.scale).round() / ui.scale
    }

    /// Dopo il disegno si conosce l'altezza vera del contenuto.
    pub fn fit(&mut self, content: f32, view: f32) {
        self.max = (content - view).max(0.0);
    }

    /// Cursore laterale. `track` è la guida: la sua altezza è quella visibile.
    pub fn bar(&self, g: &Gfx, track: Rect) {
        if self.max > 0.0 {
            // Contro il bordo il cursore si schiaccia, come il contenuto si tende.
            let over = (self.pos - self.pos.clamp(0.0, self.max)).abs();
            let h = track.h * track.h / (track.h + self.max);
            let h = (h - over * 0.6).max(track.w * 3.0).min(h);
            let y = track.y + (track.h - h) * (self.pos / self.max).clamp(0.0, 1.0);
            g.round(rect(track.x, y, track.w, h), track.w / 2.0, HOVER.a(2.6));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scroll_is_elastic() {
        let mut ui = Ui::new(EMBER);
        ui.dt = 0.016;
        let mut s = Scroll::default();
        s.wheel(500.0);
        assert_eq!(s.step(&mut ui), 0.0);
        s.fit(300.0, 200.0);
        for _ in 0..20 {
            s.wheel(72.0);
            assert!(s.step(&mut ui) <= 100.0 + Scroll::GIVE);
        }
        assert!(s.pos > 100.0);
        for _ in 0..90 {
            s.step(&mut ui);
        }
        assert_eq!(s.pos, 100.0);
    }

    /// Da un fotogramma all'altro la velocità non deve mai cambiare di colpo, nemmeno contro il bordo.
    #[test]
    fn scroll_never_jerks() {
        let mut ui = Ui::new(EMBER);
        ui.dt = 1.0 / 60.0;
        let mut s = Scroll::default();
        s.fit(600.0, 200.0);
        let (mut last, mut speed, mut far) = (0.0, 0.0f32, 0.0f32);
        for i in 0..240 {
            if i < 40 && i % 5 == 0 {
                s.wheel(72.0);
            }
            s.step(&mut ui);
            let v = s.pos - last;
            assert!((v - speed).abs() < 9.0, "scatto di {} al fotogramma {i}", v - speed);
            (last, speed, far) = (s.pos, v, far.max(s.pos));
        }
        assert!(far > 420.0 && far < 400.0 + Scroll::GIVE, "{far}");
        assert_eq!(s.pos, 400.0);
        // Invertendo il verso si torna subito a scorrere.
        s.wheel(72.0);
        s.wheel(-72.0);
        for _ in 0..60 {
            s.step(&mut ui);
        }
        assert_eq!(s.pos, 328.0);
    }
}

#[derive(Clone, Copy, Default)]
pub struct Resp {
    pub hover: bool,
    pub held: bool,
    pub clicked: bool,
    pub t: f32,
}

impl Ui {
    pub fn new(accent: Color) -> Ui {
        Ui {
            mx: -1e4,
            my: -1e4,
            down: false,
            pressed: false,
            released: false,
            accent,
            animating: false,
            layer: 0,
            active: 0,
            anims: HashMap::new(),
            covers: vec![],
            next_covers: vec![],
            tip: None,
            tip_id: 0,
            tip_at: Instant::now(),
            dt: 0.0,
            last: Instant::now(),
            scale: 1.0,
        }
    }

    pub fn begin(&mut self, scale: f32) {
        // Dopo una pausa il primo fotogramma parte piano: il tempo passato da fermi non conta.
        self.dt = self.last.elapsed().as_secs_f32().min(if self.animating { 0.05 } else { 1.0 / 60.0 });
        self.scale = scale;
        self.last = Instant::now();
        self.animating = false;
        self.layer = 0;
        self.covers = std::mem::take(&mut self.next_covers);
        self.tip = None;
    }

    pub fn end(&mut self) {
        if self.released {
            self.active = 0;
        }
        self.pressed = false;
        self.released = false;
    }

    /// Dichiara un'area sovrapposta: i controlli dei livelli inferiori lì sotto non rispondono.
    pub fn cover(&mut self, r: Rect) {
        self.next_covers.push((self.layer, r));
    }

    pub fn over(&self, r: Rect) -> bool {
        r.has(self.mx, self.my) && !self.covers.iter().any(|c| c.0 > self.layer && c.1.has(self.mx, self.my))
    }

    /// Valore che si avvicina dolcemente a `target`.
    pub fn anim(&mut self, id: u32, target: f32) -> f32 {
        let v = self.anims.entry(id).or_insert(target);
        let k = 1.0 - (-self.dt * 18.0).exp();
        *v += (target - *v) * k;
        if (*v - target).abs() < 0.01 {
            *v = target;
        } else {
            self.animating = true;
        }
        *v
    }

    pub fn hit(&mut self, id: u32, r: Rect) -> Resp {
        let hover = self.over(r) && (self.active == 0 || self.active == id);
        if hover && self.pressed && self.active == 0 {
            self.active = id;
        }
        let held = self.active == id && self.down;
        let clicked = self.active == id && self.released && hover;
        let t = self.anim(id, if hover { 1.0 } else { 0.0 });
        Resp { hover, held, clicked, t }
    }

    pub fn tip(&mut self, id: u32, r: Rect, hover: bool, s: &str) {
        if hover && !self.down {
            self.tip = Some((id, s.into(), r));
        }
    }

    /// Pulsante con sola icona.
    #[allow(clippy::too_many_arguments)]
    pub fn icon(&mut self, g: &mut Gfx, id: u32, r: Rect, glyph: char, size: f32, on: bool, tip: &str) -> bool {
        let a = self.hit(id, r);
        let bg = if on { self.accent.a(0.22) } else { HOVER.a(a.t) };
        g.round(r, 5.0, bg);
        let c = if on { self.accent } else { TEXT.a(if a.held { 0.6 } else { 0.75 + 0.25 * a.t }) };
        g.icon(r, glyph, size, c);
        self.tip(id, r, a.hover, tip);
        a.clicked
    }

    pub fn button(&mut self, g: &mut Gfx, id: u32, r: Rect, s: &str, primary: bool) -> bool {
        let a = self.hit(id, r);
        if primary {
            g.round(r, 5.0, self.accent.a(1.0 - 0.12 * a.t - if a.held { 0.15 } else { 0.0 }));
            g.text(r, s, STRONG, Al::C, INK);
        } else {
            g.round(r, 5.0, rgba(0xffffff, 0.07 + 0.05 * a.t - if a.held { 0.05 } else { 0.0 }));
            g.border(r, 5.0, LINE);
            g.text(r, s, BODY, Al::C, TEXT);
        }
        a.clicked
    }

    pub fn toggle(&mut self, g: &mut Gfx, id: u32, r: Rect, on: &mut bool) -> bool {
        let a = self.hit(id, r);
        if a.clicked {
            *on = !*on;
        }
        let t = self.anim(id ^ 0x8000_0000, if *on { 1.0 } else { 0.0 });
        let w = rect(r.r() - 42.0, r.cy() - 10.0, 40.0, 20.0);
        g.round(w, 10.0, if *on { self.accent } else { rgba(0xffffff, 0.06 + 0.04 * a.t) });
        if !*on {
            g.border(w, 10.0, rgba(0xffffff, 0.54));
        }
        let c = if *on { INK } else { rgba(0xffffff, 0.8) };
        g.circle(w.x + 10.0 + 20.0 * t, w.cy(), 6.0 + a.t, c);
        a.clicked
    }

    /// Cursore orizzontale; restituisce il nuovo valore (0-1) mentre lo si trascina.
    pub fn slider(&mut self, g: &mut Gfx, id: u32, r: Rect, v: f32) -> (Option<f32>, Resp) {
        let a = self.hit(id, r);
        let v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
        let x = r.x + r.w * v;
        let h = 4.0 + 1.0 * a.t;
        g.round(rect(r.x, r.cy() - h / 2.0, r.w, h), h / 2.0, rgba(0xffffff, 0.24));
        g.round(rect(r.x, r.cy() - h / 2.0, r.w * v, h), h / 2.0, self.accent);
        g.circle(x, r.cy(), 5.0 + 3.0 * a.t, self.accent);
        // Sotto il mouse il cursore si apre come l'occhio dell'icona.
        if a.t > 0.02 {
            let (w, h) = (1.8 * a.t, 5.5 * a.t);
            g.polygon(&[(x - w, r.cy()), (x, r.cy() - h), (x + w, r.cy()), (x, r.cy() + h)], INK);
        }
        let new = (a.held && r.w > 0.0).then(|| ((self.mx - r.x) / r.w).clamp(0.0, 1.0));
        (new, a)
    }

    pub fn draw_tip(&mut self, g: &mut Gfx, view: Rect) {
        let Some((id, s, r)) = self.tip.take() else {
            self.tip_id = 0;
            return;
        };
        if id != self.tip_id {
            self.tip_id = id;
            self.tip_at = Instant::now();
        }
        if s.is_empty() {
            return;
        }
        if self.tip_at.elapsed().as_millis() < 500 {
            self.animating = true;
            return;
        }
        let w = g.measure(&s, SMALL) + 18.0;
        let x = (r.cx() - w / 2.0).clamp(6.0, (view.w - w - 6.0).max(6.0));
        let y = if r.b() + 38.0 < view.h { r.b() + 8.0 } else { r.y - 36.0 };
        let b = rect(x, y, w, 28.0);
        g.shadow(b, 5.0);
        g.round(b, 5.0, PANEL);
        g.border(b, 5.0, LINE);
        g.text(b, &s, SMALL, Al::C, TEXT);
    }
}

/// Accorcia il percorso al centro, conservando inizio e nome del file.
pub fn ellipsize_path(g: &mut Gfx, s: &str, ts: Ts, w: f32) -> String {
    if g.measure(s, ts) <= w {
        return s.into();
    }
    let ch: Vec<char> = s.chars().collect();
    let make = |keep: usize| {
        let a = keep / 3;
        let b = keep - a;
        format!("{}…{}", ch[..a].iter().collect::<String>(), ch[ch.len() - b..].iter().collect::<String>())
    };
    let (mut lo, mut hi) = (0, ch.len().saturating_sub(1));
    while lo < hi {
        let m = (lo + hi).div_ceil(2);
        if g.measure(&make(m), ts) <= w {
            lo = m;
        } else {
            hi = m - 1;
        }
    }
    make(lo)
}
