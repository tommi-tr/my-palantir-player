//! Decodifica delle immagini fisse. Prima i codec di Windows (veloci e completi),
//! poi quelli in Rust per ciò che Windows non conosce.
use crate::extra;
use crate::formats::RAW;
use crate::image_data::{fit, ImageData};
use crate::lang as tx;
use crate::util::{create, wide};
use std::path::Path;
use windows::core::{w, Interface, Result, GUID, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PROPVARIANT};
use windows::Win32::UI::Shell::*;

pub type Max = Option<(u32, u32)>;
pub type Res = std::result::Result<ImageData, String>;

/// Lato massimo che una scheda video accetta come texture.
const LIMIT: (u32, u32) = (16384, 16384);

thread_local! {
    static WIC: Option<IWICImagingFactory> = create(&CLSID_WICImagingFactory).ok();
}

fn wic() -> Result<IWICImagingFactory> {
    WIC.with(|w| w.clone()).ok_or_else(|| E_NOINTERFACE.into())
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub fn decode(path: &Path, ext: &str, max: Max) -> Res {
    let bytes = || std::fs::read(path).map_err(err);
    let r = match ext {
        "heic" | "heif" | "hif" | "avif" => bytes().and_then(|b| heif(&b, max)),
        "svg" | "svgz" => return svg(&bytes().map_err(|_| tx::E_READ)?, path, max),
        "psd" | "psb" => bytes().and_then(|b| psd(&b)).and_then(|i| shrink(i, max)),
        e if RAW.contains(&e) => raw(path, max),
        "jxl" | "dds" | "exr" | "hdr" => bytes().and_then(|b| extra::decode(ext, &b)).and_then(|i| shrink(i, max)),
        "tga" => bytes().and_then(|b| extra::decode(ext, &b)).and_then(|i| shrink(i, max)).or_else(|_| rust_image(path, max)),
        "qoi" | "ff" | "pbm" | "pgm" | "ppm" | "pnm" | "pam" => rust_image(path, max),
        "ico" | "cur" => bytes().and_then(|b| icon_png(&b).ok_or(String::new()).and_then(|p| from_memory(p, max, Some(1)).map_err(err))),
        _ => Err(String::new()),
    };
    r.or_else(|_| from_file(path, max).map_err(err))
        .or_else(|_| rust_image(path, max))
        // Ultima spiaggia: la miniatura di Esplora file, se un altro programma la sa creare.
        .or_else(|_| shell_image(path, 1024, true).map_err(|_| tx::E_IMAGE.into()))
}

unsafe fn orientation(f: &IWICBitmapFrameDecode) -> u16 {
    let Ok(q) = f.GetMetadataQueryReader() else { return 1 };
    for p in [w!("/app1/ifd/{ushort=274}"), w!("/ifd/{ushort=274}"), w!("System.Photo.Orientation")] {
        let mut v = PROPVARIANT::default();
        if q.GetMetadataByName(p, &mut v).is_ok() {
            let o = u16::try_from(&v).unwrap_or(1);
            let _ = PropVariantClear(&mut v);
            return o;
        }
    }
    1
}

/// Profilo colore incorporato, se diverso da sRGB.
unsafe fn profile(f: &IWICImagingFactory, frame: &IWICBitmapFrameDecode) -> Option<IWICColorContext> {
    let mut n = 0;
    frame.GetColorContexts(&mut [], &mut n).ok()?;
    if n == 0 || n > 8 {
        return None;
    }
    let mut v: Vec<Option<IWICColorContext>> = (0..n).map(|_| f.CreateColorContext().ok()).collect();
    frame.GetColorContexts(&mut v, &mut n).ok()?;
    v.into_iter().flatten().find(|c| {
        if c.GetType().ok() != Some(WICColorContextProfile) {
            return false;
        }
        let mut len = 0;
        let _ = c.GetProfileBytes(&mut [], &mut len);
        let mut b = vec![0u8; len as usize];
        if c.GetProfileBytes(&mut b, &mut len).is_err() {
            return false;
        }
        let head: Vec<u8> = b.iter().copied().filter(|x| *x != 0).take(4096).collect();
        !head.windows(4).any(|w| w == b"sRGB")
    })
}

unsafe fn copy(src: &IWICBitmapSource, w: u32, h: u32) -> Result<Vec<u8>> {
    let mut px = vec![0u8; w as usize * h as usize * 4];
    src.CopyPixels(std::ptr::null(), w * 4, &mut px)?;
    Ok(px)
}

unsafe fn to_pbgra(f: &IWICImagingFactory, src: &IWICBitmapSource) -> Result<IWICBitmapSource> {
    let c = f.CreateFormatConverter()?;
    c.Initialize(src, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut)?;
    c.cast()
}

unsafe fn from_decoder(f: &IWICImagingFactory, dec: &IWICBitmapDecoder, page: u32, max: Max, force_o: Option<u16>) -> Result<ImageData> {
    let count = dec.GetFrameCount()?.max(1);
    let fmt = dec.GetContainerFormat().unwrap_or_default();
    let (mut idx, mut pages) = (page.min(count - 1), 1);
    if fmt == GUID_ContainerFormatIco {
        // Delle varie misure di un'icona, la più grande.
        let mut best = 0;
        for i in 0..count {
            let (mut w, mut h) = (0, 0);
            if dec.GetFrame(i).and_then(|x| x.GetSize(&mut w, &mut h)).is_ok() && w * h > best {
                best = w * h;
                idx = i;
            }
        }
    } else if fmt == GUID_ContainerFormatTiff {
        pages = count;
    } else {
        idx = 0;
    }
    let frame = dec.GetFrame(idx)?;
    let (mut w, mut h) = (0, 0);
    frame.GetSize(&mut w, &mut h)?;
    let o = force_o.unwrap_or_else(|| orientation(&frame));
    let m = max.unwrap_or(LIMIT);
    let m = (m.0.min(LIMIT.0), m.1.min(LIMIT.1));
    let (tw, th) = fit(w, h, if o >= 5 { (m.1, m.0) } else { m });
    let prof = profile(f, &frame);
    let mut src: IWICBitmapSource = frame.cast()?;
    if (tw, th) != (w, h) {
        // Per i JPEG lo scaler legge direttamente a 1/2, 1/4, 1/8: è la via più rapida.
        let s = f.CreateBitmapScaler()?;
        s.Initialize(&src, tw, th, WICBitmapInterpolationModeFant)?;
        src = s.cast()?;
    }
    let managed = prof.and_then(|p| {
        let dst = f.CreateColorContext().ok()?;
        dst.InitializeFromExifColorSpace(1).ok()?;
        let t = f.CreateColorTransformer().ok()?;
        t.Initialize(&src, &p, &dst, &GUID_WICPixelFormat32bppBGRA).ok()?;
        copy(&to_pbgra(f, &t.cast().ok()?).ok()?, tw, th).ok()
    });
    let px = match managed {
        Some(p) => p,
        None => copy(&to_pbgra(f, &src)?, tw, th)?,
    };
    Ok(ImageData { w: tw, h: th, fw: w, fh: h, px, pages }.oriented(o))
}

pub fn from_file_page(path: &Path, page: u32, max: Max) -> Result<ImageData> {
    unsafe {
        let f = wic()?;
        let p = wide(&path.to_string_lossy());
        let d = f.CreateDecoderFromFilename(PCWSTR(p.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
        from_decoder(&f, &d, page, max, None)
    }
}

fn from_file(path: &Path, max: Max) -> Result<ImageData> {
    from_file_page(path, 0, max)
}

pub fn from_memory(b: &[u8], max: Max, orient: Option<u16>) -> Result<ImageData> {
    unsafe {
        let f = wic()?;
        let s = f.CreateStream()?;
        s.InitializeFromMemory(b)?;
        let d = f.CreateDecoderFromStream(&s, std::ptr::null::<GUID>(), WICDecodeMetadataCacheOnDemand)?;
        from_decoder(&f, &d, 0, max, orient)
    }
}

/// Miniatura EXIF: minuscola ma immediata, da mostrare mentre arriva la foto vera.
pub fn thumbnail(path: &Path) -> Option<ImageData> {
    unsafe {
        let f = wic().ok()?;
        let p = wide(&path.to_string_lossy());
        let d = f.CreateDecoderFromFilename(PCWSTR(p.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let fr = d.GetFrame(0).ok()?;
        let (mut w, mut h, mut tw, mut th) = (0, 0, 0, 0);
        fr.GetSize(&mut w, &mut h).ok()?;
        if (w as u64 * h as u64) < 5_000_000 {
            return None;
        }
        let t = fr.GetThumbnail().ok()?;
        t.GetSize(&mut tw, &mut th).ok()?;
        // Alcune fotocamere aggiungono bande nere: meglio niente che un'anteprima deformata.
        if ((tw as f32 / th as f32) / (w as f32 / h as f32) - 1.0).abs() > 0.03 {
            return None;
        }
        let px = copy(&to_pbgra(&f, &t).ok()?, tw, th).ok()?;
        Some(ImageData { w: tw, h: th, fw: w, fh: h, px, pages: 1 }.oriented(orientation(&fr)))
    }
}

pub fn shrink(im: ImageData, max: Max) -> Res {
    let m = max.unwrap_or(LIMIT);
    let (tw, th) = fit(im.w, im.h, (m.0.min(LIMIT.0), m.1.min(LIMIT.1)));
    if (tw, th) == (im.w, im.h) {
        return Ok(im);
    }
    unsafe {
        let go = || -> Result<Vec<u8>> {
            let f = wic()?;
            let b = f.CreateBitmapFromMemory(im.w, im.h, &GUID_WICPixelFormat32bppPBGRA, im.w * 4, &im.px)?;
            let s = f.CreateBitmapScaler()?;
            s.Initialize(&b, tw, th, WICBitmapInterpolationModeFant)?;
            copy(&s.cast()?, tw, th)
        };
        Ok(ImageData { w: tw, h: th, px: go().map_err(err)?, ..im })
    }
}

fn heif(b: &[u8], max: Max) -> Res {
    let i = heifer::decode_srgb_rgba8(b, &heifer::Options::default()).map_err(err)?;
    shrink(ImageData::from_rgba(i.width as u32, i.height as u32, i.data), max)
}

/// Il PNG dentro un'icona, se è la misura più grande: il codec di Windows accetta solo quelli con trasparenza.
fn icon_png(b: &[u8]) -> Option<&[u8]> {
    let n = u16::from_le_bytes([*b.get(4)?, *b.get(5)?]) as usize;
    let side = |x: u8| if x == 0 { 256 } else { x as u32 };
    let e = b.get(6..6 + n * 16)?.chunks_exact(16).max_by_key(|e| (side(e[0]) * side(e[1]), e[6]))?;
    let u = |o: usize| u32::from_le_bytes([e[o], e[o + 1], e[o + 2], e[o + 3]]) as usize;
    let d = b.get(u(12)..u(12).checked_add(u(8))?)?;
    d.starts_with(b"\x89PNG").then_some(d)
}

fn rust_image(path: &Path, max: Max) -> Res {
    let r = image::ImageReader::open(path).map_err(err)?.with_guessed_format().map_err(err)?;
    let i = r.decode().map_err(err)?.into_rgba8();
    let (w, h) = i.dimensions();
    shrink(ImageData::from_rgba(w, h, i.into_raw()), max)
}

fn svg(b: &[u8], path: &Path, max: Max) -> Res {
    use resvg::{tiny_skia, usvg};
    static FONTS: std::sync::OnceLock<std::sync::Arc<usvg::fontdb::Database>> = std::sync::OnceLock::new();
    let mut opt = usvg::Options { resources_dir: path.parent().map(|p| p.to_path_buf()), ..Default::default() };
    // I font si caricano solo se il disegno contiene testo.
    if b.windows(5).any(|w| w == b"<text") || b.starts_with(&[0x1f, 0x8b]) {
        opt.fontdb = FONTS
            .get_or_init(|| {
                let mut d = usvg::fontdb::Database::new();
                d.load_system_fonts();
                d.into()
            })
            .clone();
    }
    let t = usvg::Tree::from_data(b, &opt).map_err(|_| tx::E_SVG)?;
    let (w, h) = (t.size().width(), t.size().height());
    let m = max.unwrap_or((8192, 8192));
    let k = (m.0 as f32 / w).min(m.1 as f32 / h);
    let (tw, th) = (((w * k).round() as u32).clamp(1, 16384), ((h * k).round() as u32).clamp(1, 16384));
    let mut pm = tiny_skia::Pixmap::new(tw, th).ok_or(tx::E_SVG)?;
    resvg::render(&t, tiny_skia::Transform::from_scale(k, k), &mut pm.as_mut());
    let mut px = pm.take();
    px.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
    Ok(ImageData { w: tw, h: th, fw: w.round().max(1.0) as u32, fh: h.round().max(1.0) as u32, px, pages: 1 })
}

// ---------------------------------------------------------------- RAW

/// (inizio, larghezza, altezza) dei JPEG "veri" dentro un file RAW.
fn embedded_jpegs(b: &[u8]) -> Vec<(usize, u32, u32)> {
    let mut out = vec![];
    let mut i = 0;
    while let Some(p) = b[i..].windows(3).position(|w| w == [0xff, 0xd8, 0xff]) {
        let start = i + p;
        i = start + 3;
        let mut q = start + 2;
        while q + 9 < b.len() && b[q] == 0xff {
            let (mk, len) = (b[q + 1], u16::from_be_bytes([b[q + 2], b[q + 3]]) as usize);
            match mk {
                // SOF0-2; il JPEG senza perdita (SOF3) contiene i dati grezzi del sensore.
                0xc0..=0xc2 => {
                    let h = u16::from_be_bytes([b[q + 5], b[q + 6]]) as u32;
                    let w = u16::from_be_bytes([b[q + 7], b[q + 8]]) as u32;
                    if w > 0 && h > 0 && b[q + 4] == 8 {
                        out.push((start, w, h));
                        i = q;
                    }
                    break;
                }
                0xc3 | 0xda | 0xd9 => break,
                0xff => q += 1,
                _ if len >= 2 => q += 2 + len,
                _ => break,
            }
        }
    }
    out
}

/// Orientamento dal primo IFD di un RAW basato su TIFF (anche dentro i CR3 e i RAF).
fn tiff_orientation(b: &[u8]) -> Option<u16> {
    let at = |base: usize| -> Option<u16> {
        let t = b.get(base..)?;
        let le = match t.get(..2)? {
            b"II" => true,
            b"MM" => false,
            _ => return None,
        };
        let u16_ = |o: usize| t.get(o..o + 2).map(|x| if le { u16::from_le_bytes([x[0], x[1]]) } else { u16::from_be_bytes([x[0], x[1]]) });
        let u32_ = |o: usize| Some(if le { u16_(o)? as u32 | (u16_(o + 2)? as u32) << 16 } else { (u16_(o)? as u32) << 16 | u16_(o + 2)? as u32 });
        let ifd = u32_(4)? as usize;
        (0..u16_(ifd)? as usize).map(|k| ifd + 2 + k * 12).find(|e| u16_(*e) == Some(274)).and_then(|e| u16_(e + 8))
    };
    at(0).or_else(|| {
        let n = b.len().min(1 << 20);
        (4..n.saturating_sub(8)).filter(|i| &b[*i..i + 4] == b"II*\0" || &b[*i..i + 4] == b"MM\0*").find_map(at)
    })
}

fn raw(path: &Path, max: Max) -> Res {
    let b = std::fs::read(path).map_err(err)?;
    // Lo sviluppo JPEG a piena misura fatto dalla fotocamera: identico a ciò che si vedeva sul display.
    let best = embedded_jpegs(&b).into_iter().max_by_key(|j| j.1 as u64 * j.2 as u64);
    match best {
        Some((s, w, _)) if w >= 1000 => from_memory(&b[s..], max, Some(tiff_orientation(&b).unwrap_or(1))).map_err(err),
        // Nessuna anteprima decente: si sviluppano i dati del sensore, qui o con il codec di Windows. Poi l'anteprima piccola.
        small => extra::develop(&b, tiff_orientation(&b))
            .and_then(|i| shrink(i, max))
            .or_else(|_| from_file(path, max).map_err(err))
            .or_else(|x| match small {
                Some((s, ..)) => from_memory(&b[s..], max, Some(tiff_orientation(&b).unwrap_or(1))).map_err(err),
                None => Err(x),
            }),
    }
}

// ---------------------------------------------------------------- PSD

/// Legge l'immagine unita che Photoshop salva in fondo al file.
fn psd(b: &[u8]) -> Res {
    let bad = String::new;
    let u16_ = |o: usize| b.get(o..o + 2).map(|x| u16::from_be_bytes([x[0], x[1]])).ok_or_else(bad);
    let u32_ = |o: usize| b.get(o..o + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]])).ok_or_else(bad);
    if b.get(..4) != Some(b"8BPS") {
        return Err(bad());
    }
    let big = u16_(4)? == 2;
    let (ch, h, w, depth, mode) = (u16_(12)? as usize, u32_(14)? as usize, u32_(18)? as usize, u16_(22)?, u16_(24)?);
    let need = match mode {
        0 | 1 | 2 | 8 => 1,
        3 | 9 => 3,
        4 => 4,
        // Multicanale: lastre di stampa, di solito ciano, magenta, giallo ed eventualmente nero.
        7 => ch.clamp(1, 4),
        _ => return Err(bad()),
    };
    if !matches!(depth, 1 | 8 | 16 | 32) || (mode == 0) != (depth == 1) || ch < need || w == 0 || h == 0 || w * h > 1 << 29 {
        return Err(bad());
    }
    let mut o = 26;
    let pal_len = u32_(o)? as usize;
    let pal = b.get(o + 4..o + 4 + pal_len).ok_or_else(bad)?;
    o += 4 + pal_len;
    o += 4 + u32_(o)? as usize;
    o += if big { 8 + ((u32_(o)? as usize) << 32 | u32_(o + 4)? as usize) } else { 4 + u32_(o)? as usize };
    let comp = u16_(o)?;
    o += 2;
    let line = (w * depth as usize).div_ceil(8);
    // Da una riga del file, a qualsiasi profondità, a una riga di 8 bit.
    let narrow = |s: &[u8], d: &mut [u8]| match depth {
        1 => d.iter_mut().enumerate().for_each(|(x, d)| *d = if s[x / 8] >> (7 - x % 8) & 1 == 1 { 0 } else { 255 }),
        32 => d.iter_mut().zip(s.chunks_exact(4)).for_each(|(d, s)| *d = crate::extra::srgb(f32::from_be_bytes([s[0], s[1], s[2], s[3]]))),
        _ => d.iter_mut().zip(s.chunks_exact(depth as usize / 8)).for_each(|(d, s)| *d = s[0]),
    };
    let use_ch = if mode == 3 && ch >= 4 { 4 } else { need };
    let mut planes = vec![vec![0u8; w * h]; use_ch];
    match comp {
        0 => {
            for (c, pl) in planes.iter_mut().enumerate() {
                let s = b.get(o + c * h * line..o + (c + 1) * h * line).ok_or_else(bad)?;
                pl.chunks_exact_mut(w).zip(s.chunks_exact(line)).for_each(|(d, s)| narrow(s, d));
            }
        }
        1 => {
            let cs = if big { 4 } else { 2 };
            let mut p = o + ch * h * cs;
            let mut row = vec![0u8; line];
            for c in 0..use_ch {
                for y in 0..h {
                    let k = o + (c * h + y) * cs;
                    let n = if big { u32_(k)? as usize } else { u16_(k)? as usize };
                    let s = b.get(p..p + n).ok_or_else(bad)?;
                    p += n;
                    let (mut i, mut d) = (0, 0);
                    while i < s.len() && d < row.len() {
                        let t = s[i] as i8;
                        i += 1;
                        if t >= 0 {
                            let n = (t as usize + 1).min(row.len() - d).min(s.len() - i);
                            row[d..d + n].copy_from_slice(&s[i..i + n]);
                            i += n;
                            d += n;
                        } else if t != -128 && i < s.len() {
                            let n = (1 - t as isize) as usize;
                            let n = n.min(row.len() - d);
                            row[d..d + n].fill(s[i]);
                            i += 1;
                            d += n;
                        }
                    }
                    narrow(&row, &mut planes[c][y * w..(y + 1) * w]);
                }
            }
        }
        _ => return Err(bad()),
    }
    let mut px = Vec::with_capacity(w * h * 4);
    for i in 0..w * h {
        let g = |c: usize| planes[c][i];
        let p = match mode {
            0 | 1 | 8 => [g(0), g(0), g(0), 255],
            7 if need < 3 => [g(0), g(0), g(0), 255],
            7 if need == 3 => [g(0), g(1), g(2), 255],
            9 => lab(g(0), g(1), g(2)),
            2 => {
                let k = g(0) as usize;
                if pal.len() < 768 {
                    return Err(bad());
                }
                [pal[k], pal[k + 256], pal[k + 512], 255]
            }
            // CMYK, salvato invertito.
            4 | 7 => {
                let m = |c: u8| (c as u32 * g(3) as u32 / 255) as u8;
                [m(g(0)), m(g(1)), m(g(2)), 255]
            }
            _ => [g(0), g(1), g(2), if use_ch == 4 { g(3) } else { 255 }],
        };
        px.extend_from_slice(&p);
    }
    Ok(ImageData::from_rgba(w as u32, h as u32, px))
}

/// Da Lab (bianco D50, come in Photoshop) a sRGB.
fn lab(l: u8, a: u8, b: u8) -> [u8; 4] {
    let fy = (l as f32 / 2.55 + 16.0) / 116.0;
    let f = |t: f32| if t > 6.0 / 29.0 { t * t * t } else { (t - 4.0 / 29.0) * 0.128_418_55 };
    let (x, y, z) = (f(fy + (a as f32 - 128.0) / 500.0) * 0.9642, f(fy), f(fy - (b as f32 - 128.0) / 200.0) * 0.8249);
    let c = |r: f32, g: f32, b: f32| crate::extra::srgb(r * x + g * y + b * z);
    [c(3.1339, -1.6169, -0.4906), c(-0.9788, 1.9161, 0.0335), c(0.0719, -0.2290, 1.4052), 255]
}

// ---------------------------------------------------------------- Miniature e icone di Windows

pub fn from_hbitmap(hb: HBITMAP) -> Result<ImageData> {
    unsafe {
        let mut bm = BITMAP::default();
        GetObjectW(hb.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as _));
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        if w <= 1 || h <= 1 {
            return Err(E_FAIL.into());
        }
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; w as usize * h as usize * 4];
        let dc = GetDC(None);
        let n = GetDIBits(dc, hb, 0, h as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if n == 0 {
            return Err(E_FAIL.into());
        }
        if px.chunks_exact(4).all(|p| p[3] == 0) {
            px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        }
        Ok(ImageData { w: w as u32, h: h as u32, fw: w as u32, fh: h as u32, px, pages: 1 })
    }
}

pub fn item_image(f: &IShellItemImageFactory, size: i32, flags: SIIGBF) -> Result<ImageData> {
    unsafe {
        let hb = f.GetImage(SIZE { cx: size, cy: size }, flags)?;
        let r = from_hbitmap(hb);
        let _ = DeleteObject(hb.into());
        r
    }
}

/// Miniatura (o icona, se `thumb` è falso) così come la mostra Esplora file.
pub fn shell_image(path: &Path, size: i32, thumb: bool) -> Result<ImageData> {
    unsafe {
        let p = wide(&path.to_string_lossy());
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(p.as_ptr()), None)?;
        item_image(&f, size, if thumb { SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK } else { SIIGBF_ICONONLY })
    }
}

// ---------------------------------------------------------------- Immagini animate

pub struct Frame {
    pub im: ImageData,
    pub ms: u32,
}

/// Decodifica i fotogrammi su un thread, a ciclo continuo e a memoria costante.
/// Se l'immagine non è animata il canale si chiude subito.
pub fn animate(path: &Path, ext: &str) -> Option<std::sync::mpsc::Receiver<Frame>> {
    if !matches!(ext, "gif" | "webp" | "png" | "apng") {
        return None;
    }
    let (tx, rx) = std::sync::mpsc::sync_channel(4);
    let (path, ext) = (path.to_path_buf(), ext.to_string());
    std::thread::spawn(move || {
        use image::AnimationDecoder;
        loop {
            let Ok(f) = std::fs::File::open(&path) else { return };
            let rd = std::io::BufReader::with_capacity(1 << 18, f);
            let frames = match ext.as_str() {
                "gif" => image::codecs::gif::GifDecoder::new(rd).map(|d| d.into_frames()),
                "webp" => image::codecs::webp::WebPDecoder::new(rd).map(|d| if d.has_animation() { Some(d.into_frames()) } else { None }).and_then(none_err),
                _ => image::codecs::png::PngDecoder::new(rd)
                    .and_then(|d| if d.is_apng()? { Ok(Some(d.apng()?.into_frames())) } else { Ok(None) })
                    .and_then(none_err),
            };
            let Ok(frames) = frames else { return };
            let mut n = 0;
            let mut first = None;
            for fr in frames {
                let Ok(fr) = fr else { break };
                let (a, b) = fr.delay().numer_denom_ms();
                let ms = a / b.max(1);
                // Come i browser: i tempi assurdamente brevi diventano 100 ms.
                let ms = if ms <= 10 { 100 } else { ms };
                let buf = fr.into_buffer();
                let (w, h) = buf.dimensions();
                let f = Frame { im: ImageData::from_rgba(w, h, buf.into_raw()), ms };
                n += 1;
                if n == 1 {
                    // Si parte solo se c'è almeno un secondo fotogramma.
                    first = Some(f);
                    continue;
                }
                if let Some(f1) = first.take() {
                    if tx.send(f1).is_err() {
                        return;
                    }
                }
                if tx.send(f).is_err() {
                    return;
                }
            }
            if n < 2 {
                return;
            }
        }
    });
    Some(rx)
}

fn none_err<T>(o: Option<T>) -> image::ImageResult<T> {
    o.ok_or_else(|| image::ImageError::IoError(std::io::ErrorKind::Other.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_largest_jpeg_and_skips_lossless() {
        let sof = |mk: u8, w: u16, h: u16| {
            let mut v = vec![0xff, 0xd8, 0xff, mk, 0, 17, 8];
            v.extend(h.to_be_bytes());
            v.extend(w.to_be_bytes());
            v.extend([0; 20]);
            v
        };
        let mut b = vec![0u8; 100];
        b.extend(sof(0xc0, 160, 120));
        b.extend(sof(0xc3, 6000, 4000));
        b.extend(sof(0xc0, 5000, 3000));
        let v = embedded_jpegs(&b);
        assert_eq!(v.iter().map(|j| j.1).collect::<Vec<_>>(), vec![160, 5000]);
    }

    #[test]
    fn reads_tiff_orientation() {
        let mut t = b"II*\0\x08\0\0\0\x01\0".to_vec();
        t.extend([0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0]);
        assert_eq!(tiff_orientation(&t), Some(6));
        let mut cr3 = vec![0u8; 64];
        cr3.extend(&t);
        assert_eq!(tiff_orientation(&cr3), Some(6));
    }

    #[test]
    fn psd_raw_and_rle() {
        let mut b = b"8BPS\0\x01\0\0\0\0\0\0\0\x03\0\0\0\x01\0\0\0\x02\0\x08\0\x03".to_vec();
        b.extend([0; 12]);
        let head = b.clone();
        b.extend([0, 0, 10, 11, 20, 21, 30, 31]);
        let i = psd(&b).unwrap();
        assert_eq!((i.w, i.h), (2, 1));
        assert_eq!(i.px, vec![30, 20, 10, 255, 31, 21, 11, 255]);
        let mut r = head;
        r.extend([0, 1, 0, 2, 0, 2, 0, 3, 0xff, 7, 0xff, 8, 1, 9, 10]);
        assert_eq!(psd(&r).unwrap().px, vec![9, 8, 7, 255, 10, 8, 7, 255]);
        assert!(psd(b"8BPS").is_err());
    }
}
