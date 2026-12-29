//! Decoder per ciò che né Windows né la libreria `image` sanno leggere, o leggono solo in parte: JPEG XL, DDS, EXR, HDR, TGA.
use crate::image_data::ImageData;

type Res = Result<ImageData, String>;
const LIMIT: usize = 1 << 29;

fn e(x: impl std::fmt::Display) -> String {
    x.to_string()
}

pub fn decode(ext: &str, b: &[u8]) -> Res {
    match ext {
        "jxl" => jxl(b),
        "dds" => dds(b).ok_or_else(String::new),
        "exr" => exr(b),
        "hdr" => hdr(b),
        "tga" => tga(b),
        _ => Err(String::new()),
    }
}

/// Da luce lineare a sRGB: senza, HDR ed EXR apparirebbero molto più scuri del dovuto.
pub fn srgb(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let v = if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (v * 255.0 + 0.5) as u8
}

fn unit(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

fn jxl(b: &[u8]) -> Res {
    use jxl_oxide::{EnumColourEncoding, JxlImage, Moxcms, RenderingIntent};
    let mut i = JxlImage::builder().read(b).map_err(e)?;
    if i.width() as usize * i.height() as usize > LIMIT {
        return Err(String::new());
    }
    i.set_cms(Moxcms);
    i.request_color_encoding(EnumColourEncoding::srgb(RenderingIntent::Relative));
    let r = i.render_frame(0).map_err(e)?;
    let mut s = r.stream();
    let (w, h, c) = (s.width(), s.height(), s.channels() as usize);
    let mut v = vec![0u8; w as usize * h as usize * c];
    s.write_to_buffer(&mut v);
    let px = v
        .chunks_exact(c)
        .flat_map(|p| match c {
            1 => [p[0], p[0], p[0], 255],
            2 => [p[0], p[0], p[0], p[1]],
            3 => [p[0], p[1], p[2], 255],
            _ => [p[0], p[1], p[2], p[3]],
        })
        .collect();
    Ok(ImageData::from_rgba(w, h, px))
}

fn hdr(b: &[u8]) -> Res {
    // La riga delle misure dice anche da che angolo si parte: la libreria conosce solo "-Y alto +X largo".
    let at = b.windows(2).position(|w| w == b"\n\n").ok_or("")? + 2;
    let end = at + b[at..].iter().position(|c| *c == b'\n').ok_or("")?;
    let line = String::from_utf8_lossy(&b[at..end]).into_owned();
    let v: Vec<&str> = line.split_whitespace().collect();
    let [a1, n1, a2, n2] = v[..] else { return Err(String::new()) };
    let o = match (a1, a2) {
        ("-Y", "+X") => 1,
        ("-Y", "-X") => 2,
        ("+Y", "-X") => 3,
        ("+Y", "+X") => 4,
        ("+X", "-Y") => 5,
        ("-X", "-Y") => 6,
        ("-X", "+Y") => 7,
        ("+X", "+Y") => 8,
        _ => return Err(String::new()),
    };
    let v = [&b[..at], format!("-Y {n1} +X {n2}").as_bytes(), &b[end..]].concat();
    // Alcuni programmi scrivono una firma diversa da quella canonica: il resto del file è uguale.
    let d = image::codecs::hdr::HdrDecoder::new_nonstrict(&v[..]).map_err(e)?;
    let i = image::DynamicImage::from_decoder(d).map_err(e)?.into_rgb32f();
    let (w, h) = i.dimensions();
    Ok(ImageData::from_rgba(w, h, i.pixels().flat_map(|p| [srgb(p[0]), srgb(p[1]), srgb(p[2]), 255]).collect()).oriented(o))
}

fn exr(b: &[u8]) -> Res {
    use exr::prelude::*;
    let i = read().no_deep_data().largest_resolution_level().all_channels().all_layers().all_attributes().from_buffered(std::io::Cursor::new(b)).map_err(e)?;
    // Il canale si riconosce dall'ultima parte del nome: "R", ma anche "strato.R".
    let part = |l: &Layer<AnyChannels<FlatSamples>>, n: &str| {
        l.channel_data.list.iter().position(|c| c.name.to_string().rsplit('.').next().is_some_and(|x| x.eq_ignore_ascii_case(n)))
    };
    let l = i.layer_data.iter().find(|l| part(l, "R").is_some() || part(l, "Y").is_some()).or(i.layer_data.first()).ok_or("")?;
    let (w, h) = (l.size.0, l.size.1);
    let one = part(l, "Y").unwrap_or(0);
    let rgb = match (part(l, "R"), part(l, "G"), part(l, "B")) {
        (Some(r), Some(g), Some(b)) => [r, g, b],
        (Some(r), ..) => [r; 3],
        _ => [one; 3],
    };
    let ch = &l.channel_data.list;
    if ch.is_empty() || w * h > LIMIT || rgb.iter().any(|c| ch[*c].sample_data.len() < w * h) {
        return Err(String::new());
    }
    let a = part(l, "A").filter(|a| ch[*a].sample_data.len() >= w * h);
    let mut px = Vec::with_capacity(w * h * 4);
    for k in 0..w * h {
        let a = a.map_or(1.0, |a| ch[a].sample_data.value_by_flat_index(k).to_f32()).clamp(0.0, 1.0);
        // Negli EXR il colore è già moltiplicato per la trasparenza.
        let m = if a > 0.0 { 1.0 / a } else { 0.0 };
        px.extend(rgb.map(|c| srgb(ch[c].sample_data.value_by_flat_index(k).to_f32() * m)));
        px.push(unit(a));
    }
    Ok(ImageData::from_rgba(w as u32, h as u32, px))
}

/// TGA a 32 bit che dichiarano male la trasparenza, come quelli di molti giochi e programmi 3D.
fn tga(b: &[u8]) -> Res {
    if b.len() < 18 || b[16] != 32 || b[17] & 15 == 8 {
        return Err(String::new());
    }
    let mut v = b.to_vec();
    v[17] = v[17] & 0xf0 | 8;
    let mut i = image::load_from_memory_with_format(&v, image::ImageFormat::Tga).map_err(e)?.into_rgba8();
    if i.pixels().all(|p| p[3] == 0) {
        i.pixels_mut().for_each(|p| p[3] = 255);
    }
    let (w, h) = i.dimensions();
    Ok(ImageData::from_rgba(w, h, i.into_raw()))
}

/// Sviluppa i dati del sensore di un RAW. Lento: serve solo ai file senza un'anteprima abbastanza grande.
/// `o` è l'orientamento scritto nel file, che la libreria non trova in tutte le marche.
pub fn develop(b: &[u8], o: Option<u16>) -> Res {
    use rawler::{decoders::RawDecodeParams, imgop::develop::RawDevelop, rawsource::RawSource};
    // Un file malconcio non deve impedire gli altri tentativi.
    std::panic::catch_unwind(|| {
        let r = rawler::decode(&RawSource::new_from_slice(b), &RawDecodeParams::default()).map_err(e)?;
        let i = RawDevelop::default().develop_intermediate(&r).map_err(e)?.to_dynamic_image().ok_or("")?.into_rgba8();
        let (w, h) = i.dimensions();
        Ok(ImageData::from_rgba(w, h, i.into_raw()).oriented(o.filter(|o| *o > 1).unwrap_or(r.orientation.to_u16())))
    })
    .unwrap_or_else(|_| Err(String::new()))
}

// ---------------------------------------------------------------- DDS

#[derive(Clone, Copy)]
enum Dds {
    /// Blocchi 4x4: numero del formato BC (6 = BC6H) e se ha il segno.
    Bc(u8, bool),
    /// Bit per pixel e maschere di rosso, verde, blu, trasparenza.
    Mask(usize, [u32; 4], bool),
    Palette,
    /// Canali da 16 o 32 bit: quanti, byte ciascuno, se sono numeri con la virgola.
    Wide(usize, usize, bool),
}

/// La prima immagine di una texture: niente mipmap, e di un cubo solo la prima faccia.
fn dds(b: &[u8]) -> Option<ImageData> {
    let u = |o: usize| b.get(o..o + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]));
    if b.get(..4)? != b"DDS " {
        return None;
    }
    let (h, w) = (u(12)? as usize, u(16)? as usize);
    if w == 0 || h == 0 || w > 1 << 15 || h > 1 << 15 || w * h > LIMIT {
        return None;
    }
    let (flags, cc, bits) = (u(80)?, b.get(84..88)?, u(88)? as usize);
    let masks = [u(92)?, u(96)?, u(100)?, if flags & 3 != 0 { u(104)? } else { 0 }];
    const RGBA: [u32; 4] = [0xff, 0xff00, 0xff0000, 0xff000000];
    const BGRA: [u32; 4] = [0xff0000, 0xff00, 0xff, 0xff000000];
    let mut at = 128;
    let f = if flags & 4 != 0 {
        match cc {
            b"DXT1" => Dds::Bc(1, false),
            b"DXT2" | b"DXT3" => Dds::Bc(2, false),
            b"DXT4" | b"DXT5" => Dds::Bc(3, false),
            b"ATI1" | b"BC4U" => Dds::Bc(4, false),
            b"BC4S" => Dds::Bc(4, true),
            b"ATI2" | b"BC5U" => Dds::Bc(5, false),
            b"BC5S" => Dds::Bc(5, true),
            b"DX10" => {
                at = 148;
                match u(128)? {
                    1..=4 => Dds::Wide(4, 4, true),
                    5 | 6 => Dds::Wide(3, 4, true),
                    9 | 10 => Dds::Wide(4, 2, true),
                    11 => Dds::Wide(4, 2, false),
                    15 | 16 => Dds::Wide(2, 4, true),
                    23 | 24 => Dds::Mask(32, [0x3ff, 0xffc00, 0x3ff00000, 0xc0000000], false),
                    27..=29 => Dds::Mask(32, RGBA, false),
                    33 | 34 => Dds::Wide(2, 2, true),
                    35 => Dds::Wide(2, 2, false),
                    39..=41 => Dds::Wide(1, 4, true),
                    48 | 49 => Dds::Mask(16, [0xff, 0xff00, 0, 0], false),
                    53 | 54 => Dds::Wide(1, 2, true),
                    56 => Dds::Wide(1, 2, false),
                    60 | 61 => Dds::Mask(8, [0xff, 0, 0, 0], true),
                    65 => Dds::Mask(8, [0, 0, 0, 0xff], false),
                    70..=72 => Dds::Bc(1, false),
                    73..=75 => Dds::Bc(2, false),
                    76..=78 => Dds::Bc(3, false),
                    79 | 80 => Dds::Bc(4, false),
                    81 => Dds::Bc(4, true),
                    82 | 83 => Dds::Bc(5, false),
                    84 => Dds::Bc(5, true),
                    85 => Dds::Mask(16, [0xf800, 0x7e0, 0x1f, 0], false),
                    86 => Dds::Mask(16, [0x7c00, 0x3e0, 0x1f, 0x8000], false),
                    87 | 90 | 91 => Dds::Mask(32, BGRA, false),
                    88 | 92 | 93 => Dds::Mask(32, [BGRA[0], BGRA[1], BGRA[2], 0], false),
                    94 | 95 => Dds::Bc(6, false),
                    96 => Dds::Bc(6, true),
                    97..=99 => Dds::Bc(7, false),
                    115 => Dds::Mask(16, [0xf00, 0xf0, 0xf, 0xf000], false),
                    _ => return None,
                }
            }
            // Numeri di formato del vecchio Direct3D 9.
            _ => match u(84)? {
                36 => Dds::Wide(4, 2, false),
                111 => Dds::Wide(1, 2, true),
                112 => Dds::Wide(2, 2, true),
                113 => Dds::Wide(4, 2, true),
                114 => Dds::Wide(1, 4, true),
                115 => Dds::Wide(2, 4, true),
                116 => Dds::Wide(4, 4, true),
                _ => return None,
            },
        }
    } else if flags & 0x20 != 0 && bits == 8 {
        Dds::Palette
    } else {
        // Un solo canale colore, o la luminanza, è un'immagine in grigio.
        Dds::Mask(bits, masks, flags & 0x20000 != 0 || (masks[1] == 0 && masks[2] == 0))
    };
    let mut px = vec![255u8; w * h * 4];
    match f {
        Dds::Bc(n, signed) => {
            let size = if matches!(n, 1 | 4) { 8 } else { 16 };
            let d = b.get(at..)?.get(..w.div_ceil(4) * h.div_ceil(4) * size)?;
            for (k, s) in d.chunks_exact(size).enumerate() {
                let (bx, by) = (k % w.div_ceil(4) * 4, k / w.div_ceil(4) * 4);
                let mut t = [[0u8, 0, 0, 255]; 16];
                let mut raw = [0u8; 64];
                match n {
                    1 => bcdec_rs::bc1(s, &mut raw, 16),
                    2 => bcdec_rs::bc2(s, &mut raw, 16),
                    3 => bcdec_rs::bc3(s, &mut raw, 16),
                    7 => bcdec_rs::bc7(s, &mut raw, 16),
                    4 => bcdec_rs::bc4(s, &mut raw, 4, signed),
                    5 => bcdec_rs::bc5(s, &mut raw, 8, signed),
                    _ => {
                        let mut v = [0f32; 48];
                        bcdec_rs::bc6h_float(s, &mut v, 12, signed);
                        for (t, v) in t.iter_mut().zip(v.chunks_exact(3)) {
                            *t = [srgb(v[0]), srgb(v[1]), srgb(v[2]), 255];
                        }
                    }
                }
                let sg = |x: u8| if signed { (x as i8 as i32 + 128) as u8 } else { x };
                for (i, t) in t.iter_mut().enumerate() {
                    match n {
                        4 => *t = [sg(raw[i]), sg(raw[i]), sg(raw[i]), 255],
                        5 => {
                            // Mappe delle normali: il terzo asse si ricava dagli altri due.
                            let (x, y) = (sg(raw[i * 2]), sg(raw[i * 2 + 1]));
                            let n = |c: u8| c as f32 / 127.5 - 1.0;
                            let z = (1.0 - n(x).powi(2) - n(y).powi(2)).max(0.0).sqrt();
                            *t = [x, y, unit((z + 1.0) / 2.0), 255];
                        }
                        6 => {}
                        _ => t.copy_from_slice(&raw[i * 4..i * 4 + 4]),
                    }
                }
                for (i, t) in t.iter().enumerate() {
                    let (x, y) = (bx + i % 4, by + i / 4);
                    if x < w && y < h {
                        px[(y * w + x) * 4..][..4].copy_from_slice(t);
                    }
                }
            }
        }
        Dds::Mask(bits, m, gray) => {
            let n = bits / 8;
            if !(1..=4).contains(&n) || bits % 8 != 0 {
                return None;
            }
            let get = |v: u32, m: u32| if m == 0 { 0 } else { ((v & m) as u64 * 255 / m as u64) as u8 };
            let pick = |v: u32, m: u32| get(v >> m.trailing_zeros().min(31), m >> m.trailing_zeros().min(31));
            for (p, s) in px.chunks_exact_mut(4).zip(b.get(at..)?.get(..w * h * n)?.chunks_exact(n)) {
                let v = s.iter().rev().fold(0u32, |a, x| a << 8 | *x as u32);
                let c = [pick(v, m[0]), pick(v, m[1]), pick(v, m[2])];
                p[..3].copy_from_slice(&if gray { [c[0]; 3] } else { c });
                if m[3] != 0 {
                    p[3] = pick(v, m[3]);
                }
            }
        }
        Dds::Palette => {
            let (pal, d) = (b.get(at..at + 1024)?, b.get(at + 1024..)?.get(..w * h)?);
            for (p, i) in px.chunks_exact_mut(4).zip(d) {
                p.copy_from_slice(&pal[*i as usize * 4..][..4]);
            }
        }
        Dds::Wide(n, size, float) => {
            for (p, s) in px.chunks_exact_mut(4).zip(b.get(at..)?.get(..w * h * n * size)?.chunks_exact(n * size)) {
                for (k, s) in s.chunks_exact(size).enumerate() {
                    let v = match (size, float) {
                        (4, _) => f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
                        (_, true) => half::f16::from_le_bytes([s[0], s[1]]).to_f32(),
                        _ => u16::from_le_bytes([s[0], s[1]]) as f32 / 65535.0,
                    };
                    p[k] = if float && k < 3 { srgb(v) } else { unit(v) };
                }
                match n {
                    1 => (p[1], p[2]) = (p[0], p[0]),
                    2 => p[2] = 0,
                    _ => {}
                }
            }
        }
    }
    // Una trasparenza a zero ovunque è un canale lasciato vuoto, non un'immagine invisibile.
    if px.chunks_exact(4).all(|p| p[3] == 0) {
        px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    }
    Some(ImageData::from_rgba(w as u32, h as u32, px))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dds_file(flags: u32, cc: &[u8; 4], bits: u32, m: [u32; 4], data: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; 128];
        b[..4].copy_from_slice(b"DDS ");
        let mut put = |o: usize, v: u32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        put(12, 1);
        put(16, 2);
        put(80, flags);
        put(84, u32::from_le_bytes(*cc));
        put(88, bits);
        (0..4).for_each(|i| put(92 + i * 4, m[i]));
        b.extend(data);
        b
    }

    #[test]
    fn dds_uncompressed_and_float() {
        let i = dds(&dds_file(0x41, &[0; 4], 16, [0xf00, 0xf0, 0xf, 0xf000], &[0x0f, 0xff, 0xf0, 0xf0])).unwrap();
        assert_eq!(i.px, vec![255, 0, 255, 255, 0, 255, 0, 255]);
        let one = 1f32.to_le_bytes();
        let i = dds(&dds_file(4, &114u32.to_le_bytes(), 0, [0; 4], &[one, [0; 4]].concat())).unwrap();
        assert_eq!(i.px, vec![255, 255, 255, 255, 0, 0, 0, 255]);
        // Troncato: errore, non un arresto.
        assert!(dds(&dds_file(4, b"DXT1", 0, [0; 4], &[0; 3])).is_none());
    }

    #[test]
    fn hdr_is_not_dark_and_follows_its_axes() {
        // Due punti: metà della luce (0,5 lineare è 188 in sRGB) e nero.
        let f = |axes: &str| hdr(&[b"#?RGBE\nFORMAT=32-bit_rle_rgbe\n\n", axes.as_bytes(), b"\n", &[128, 128, 128, 128, 0, 0, 0, 0]].concat()).unwrap();
        let i = f("-Y 1 +X 2");
        assert_eq!((i.w, i.h, i.px[0], i.px[4]), (2, 1, 188, 0));
        assert_eq!(f("-Y 1 -X 2").px[4], 188);
        let i = f("+X 1 +Y 2");
        assert_eq!((i.w, i.h, i.px[0], i.px[4]), (1, 2, 0, 188));
    }

    #[test]
    fn samples_of_every_format() {
        for (e, b) in [("jxl", &include_bytes!("../tools/campioni/prova.jxl")[..]), ("exr", include_bytes!("../tools/campioni/prova.exr")), ("hdr", include_bytes!("../tools/campioni/prova.hdr")), ("dds", include_bytes!("../tools/campioni/prova.dds"))] {
            let i = decode(e, b).unwrap();
            assert_eq!((i.w, i.h), (320, 200), "{e}");
            // Il centro del sole, (255, 220, 140) in tutti i campioni.
            let p = &i.px[(60 * 320 + 220) * 4..][..3];
            assert!(p.iter().zip([140, 220, 255]).all(|(a, b)| a.abs_diff(b) < 14), "{e}: {p:?}");
            assert!(decode(e, &b[..b.len() / 3]).is_err() || e == "jxl", "{e} troncato");
        }
    }
}
