//! Pixel decodificati: BGRA a 8 bit con alfa premoltiplicato, pronti per la scheda video.

#[derive(Clone, Debug, Default)]
pub struct ImageData {
    pub w: u32,
    pub h: u32,
    /// Dimensioni reali dell'originale (i pixel possono essere già ridotti).
    pub fw: u32,
    pub fh: u32,
    pub px: Vec<u8>,
    pub pages: u32,
}

pub fn fit(w: u32, h: u32, max: (u32, u32)) -> (u32, u32) {
    let k = (max.0 as f64 / w as f64).min(max.1 as f64 / h as f64).min(1.0);
    (((w as f64 * k).round() as u32).max(1), ((h as f64 * k).round() as u32).max(1))
}

impl ImageData {
    pub fn from_rgba(w: u32, h: u32, mut px: Vec<u8>) -> ImageData {
        for p in px.chunks_exact_mut(4) {
            let a = p[3] as u32;
            if a == 255 {
                p.swap(0, 2);
            } else {
                let m = |c: u8| ((c as u32 * a + 127) / 255) as u8;
                (p[0], p[1], p[2]) = (m(p[2]), m(p[1]), m(p[0]));
            }
        }
        ImageData { w, h, fw: w, fh: h, px, pages: 1 }
    }

    /// Raddrizza secondo l'orientamento EXIF (1-8).
    pub fn oriented(self, o: u16) -> ImageData {
        if !(2..=8).contains(&o) {
            return self;
        }
        let (w, h) = (self.w as usize, self.h as usize);
        let swap = o >= 5;
        let (nw, nh) = if swap { (h, w) } else { (w, h) };
        let mut out = vec![0u8; w * h * 4];
        for (y, row) in out.chunks_exact_mut(nw * 4).enumerate() {
            for (x, p) in row.chunks_exact_mut(4).enumerate() {
                let (sx, sy) = match o {
                    2 => (w - 1 - x, y),
                    3 => (w - 1 - x, h - 1 - y),
                    4 => (x, h - 1 - y),
                    5 => (y, x),
                    6 => (y, h - 1 - x),
                    7 => (w - 1 - y, h - 1 - x),
                    _ => (w - 1 - y, x),
                };
                let i = (sy * w + sx) * 4;
                p.copy_from_slice(&self.px[i..i + 4]);
            }
        }
        debug_assert_eq!(out.len(), nw * nh * 4);
        let (fw, fh) = if swap { (self.fh, self.fw) } else { (self.fw, self.fh) };
        ImageData { w: nw as u32, h: nh as u32, fw, fh, px: out, pages: self.pages }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn img() -> ImageData {
        // 2x1: A B
        ImageData { w: 2, h: 1, fw: 20, fh: 10, px: vec![1, 1, 1, 255, 2, 2, 2, 255], pages: 1 }
    }
    #[test]
    fn orientation() {
        // 6 = ruota di 90° in senso orario: A finisce in alto.
        let r = img().oriented(6);
        assert_eq!((r.w, r.h, r.fw, r.fh), (1, 2, 10, 20));
        assert_eq!((r.px[0], r.px[4]), (1, 2));
        // 8 = 90° antiorario: B in alto.
        let r = img().oriented(8);
        assert_eq!((r.px[0], r.px[4]), (2, 1));
        let r = img().oriented(3);
        assert_eq!((r.w, r.px[0], r.px[4]), (2, 2, 1));
    }
    #[test]
    fn premultiply_and_fit() {
        let i = ImageData::from_rgba(1, 1, vec![200, 100, 0, 128]);
        assert_eq!(i.px, vec![0, 50, 100, 128]);
        assert_eq!(fit(6000, 4000, (1920, 1080)), (1620, 1080));
        assert_eq!(fit(100, 50, (1920, 1080)), (100, 50));
    }
}
