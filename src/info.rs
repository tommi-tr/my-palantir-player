//! Dettagli del file letti dal sistema di proprietà di Windows. I valori si scrivono qui: quelli già
//! formattati da Windows sarebbero nella sua lingua, non in quella scelta nel programma.
use crate::formats::Kind;
use crate::lang::{self as tx, num, Text};
use crate::util::{fmt_date, fmt_int, fmt_time, take_pwstr, wide};
use std::path::Path;
use std::time::{Duration, SystemTime};
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::StructuredStorage::{PropVariantToFileTime, PROPVARIANT};
use windows::Win32::System::Variant::PSTF_UTC;
use windows::Win32::UI::Shell::PropertiesSystem::*;

pub type Rows = Vec<(String, String)>;

/// Come si scrive un valore.
enum Form {
    /// Testo, così com'è.
    Plain,
    When,
    Count,
    /// Moltiplicatore, decimali e unità.
    Unit(f64, usize, &'static str),
    Stop,
    Shutter,
    Bias,
    Flash,
    /// Durata in centinaia di nanosecondi.
    Length,
    Rate,
    Channels,
}

impl Form {
    unsafe fn write(&self, v: &PROPVARIANT, d: &IPropertyDescription) -> String {
        let plain = || {
            let s = d.FormatForDisplay(v, PDFF_DEFAULT).map(|p| take_pwstr(p)).unwrap_or_default();
            // Windows aggiunge segni invisibili di direzione del testo.
            s.chars().filter(|c| !matches!(*c, '\u{200e}' | '\u{200f}')).collect::<String>()
        };
        match self {
            Form::Plain => plain(),
            Form::When => {
                let Ok(t) = PropVariantToFileTime(v, PSTF_UTC) else { return String::new() };
                let ticks = (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
                let unix = Duration::from_nanos(ticks.saturating_sub(116_444_736_000_000_000).saturating_mul(100));
                fmt_date(SystemTime::UNIX_EPOCH + unix)
            }
            _ => f64::try_from(v).map(|n| self.number(n)).unwrap_or_default(),
        }
    }

    fn number(&self, n: f64) -> String {
        match self {
            Form::Count => fmt_int(n.max(0.0) as u64),
            Form::Unit(k, dec, u) => format!("{}{u}", num(n * k, *dec)),
            Form::Stop => format!("f/{}", num(n, 1)),
            Form::Shutter if n > 0.0 && n < 0.3 => format!("1/{} s", num((1.0 / n).round(), 0)),
            Form::Shutter => format!("{} s", num(n, 1)),
            Form::Bias if n > 0.0 => format!("+{} EV", num(n, 1)),
            Form::Bias => format!("{} EV", num(n, 1)),
            Form::Flash => if n as u32 & 1 == 1 { tx::FLASH_ON } else { tx::FLASH_OFF }.into(),
            Form::Length => fmt_time(n / 1e7),
            Form::Rate if n >= 1e6 => format!("{} Mbit/s", num(n / 1e6, 1)),
            Form::Rate => format!("{} kbit/s", num(n / 1e3, 0)),
            Form::Channels => match n as u32 {
                1 => "1 (mono)".into(),
                2 => "2 (stereo)".into(),
                6 => format!("6 ({})", num(5.1, 1)),
                8 => format!("8 ({})", num(7.1, 1)),
                n => n.to_string(),
            },
            Form::Plain | Form::When => String::new(),
        }
    }
}

/// Le proporzioni famose: nella notazione comune (vuota se non c'è) e in quella americana, "1.78:1".
/// `None` se la misura non corrisponde a nessuna.
pub fn aspect(w: u32, h: u32) -> Option<(String, String)> {
    // Larghezza e altezza della forma; per i formati larghi la misura vera varia un poco da caso a caso.
    const KNOWN: [(f64, f64); 15] = [
        (1.0, 1.0), (5.0, 4.0), (4.0, 3.0), (7.0, 5.0), (3.0, 2.0), (16.0, 10.0), (5.0, 3.0), (16.0, 9.0), (1.85, 1.0), (17.0, 9.0), (2.0, 1.0), (19.5, 9.0), (20.0, 9.0),
        (32.0, 9.0), (21.0, 9.0),
    ];
    if w == 0 || h == 0 {
        return None;
    }
    let (long, short) = (w.max(h) as f64, w.min(h) as f64);
    let r = long / short;
    // Un pixel di arrotondamento, o le righe in più di certi video, non cambiano la forma.
    let slack = 0.008 + 0.5 / short;
    let near = KNOWN.iter().filter(|k| k.0 != 21.0).map(|k| (k, (r / (k.0 / k.1) - 1.0).abs())).min_by(|a, b| a.1.total_cmp(&b.1));
    let k = match near {
        Some((k, d)) if d <= slack => *k,
        _ if (2.32..=2.42).contains(&r) => (21.0, 9.0),
        _ => return None,
    };
    let (a, b) = if w >= h { k } else { (k.1, k.0) };
    let common = if k.0 == 1.85 { String::new() } else { format!("{}:{}", num(a, 1), num(b, 1)) };
    let exact = if k.0 == 21.0 { w as f64 / h as f64 } else { a / b };
    Some((common, format!("{}:1", tx::decimal(&format!("{exact:.2}")))))
}

pub fn read(path: &Path, kind: Kind) -> Rows {
    use Form::*;
    let names: &[(&str, Text, Form)] = match kind {
        Kind::Image => &[
            ("System.Photo.DateTaken", tx::I_TAKEN, When),
            ("System.Photo.CameraManufacturer", tx::I_MAKER, Plain),
            ("System.Photo.CameraModel", tx::I_CAMERA, Plain),
            ("System.Photo.LensModel", tx::I_LENS, Plain),
            ("System.Photo.FNumber", tx::I_APERTURE, Stop),
            ("System.Photo.ExposureTime", tx::I_EXPOSURE, Shutter),
            ("System.Photo.ISOSpeed", tx::I_ISO, Count),
            ("System.Photo.FocalLength", tx::I_FOCAL, Unit(1.0, 1, " mm")),
            ("System.Photo.ExposureBias", tx::I_BIAS, Bias),
            ("System.Photo.Flash", tx::I_FLASH, Flash),
            ("System.Image.BitDepth", tx::I_DEPTH, Count),
            ("System.Image.HorizontalResolution", tx::I_DPI, Unit(1.0, 0, " dpi")),
            ("System.ApplicationName", tx::I_APP, Plain),
            ("System.Author", tx::I_AUTHORS, Plain),
            ("System.Copyright", tx::I_COPYRIGHT, Plain),
        ],
        Kind::Video | Kind::Audio => &[
            ("System.Title", tx::I_TITLE, Plain),
            ("System.Music.Artist", tx::I_ARTIST, Plain),
            ("System.Music.AlbumTitle", tx::I_ALBUM, Plain),
            ("System.Media.Year", tx::I_YEAR, Unit(1.0, 0, "")),
            ("System.Music.Genre", tx::I_GENRE, Plain),
            ("System.Media.Duration", tx::I_LENGTH, Length),
            ("System.Video.FrameRate", tx::I_FPS, Unit(1e-3, 2, "")),
            ("System.Video.TotalBitrate", tx::I_BITRATE, Rate),
            ("System.Audio.EncodingBitrate", tx::I_AUDIO_BITRATE, Rate),
            ("System.Audio.SampleRate", tx::I_SAMPLE, Unit(1e-3, 1, " kHz")),
            ("System.Audio.ChannelCount", tx::I_CHANNELS, Channels),
            ("System.Media.DateEncoded", tx::I_ENCODED, When),
        ],
        _ => &[
            ("System.Title", tx::I_TITLE, Plain),
            ("System.Author", tx::I_AUTHORS, Plain),
            ("System.Document.LastAuthor", tx::I_LAST_AUTHOR, Plain),
            ("System.Document.PageCount", tx::I_PAGES, Count),
            ("System.Document.SlideCount", tx::I_SLIDES, Count),
            ("System.Document.WordCount", tx::I_WORDS, Count),
            ("System.Document.DateCreated", tx::I_DOC_CREATED, When),
            ("System.ApplicationName", tx::I_APP, Plain),
        ],
    };
    let p = wide(&path.to_string_lossy());
    let mut out = vec![];
    if let Some(t) = std::fs::metadata(path).ok().and_then(|m| m.created().ok()) {
        out.push((tx::I_CREATED.into(), fmt_date(t)));
    }
    unsafe {
        let Ok(st) = SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(PCWSTR(p.as_ptr()), None, GPS_BESTEFFORT) else { return out };
        for (n, label, form) in names {
            let mut d: Option<IPropertyDescription> = None;
            let _ = PSGetPropertyDescriptionByName(PCWSTR(wide(n).as_ptr()), &IPropertyDescription::IID, &mut d as *mut _ as _);
            let Some(d) = d else { continue };
            let mut k = PROPERTYKEY::default();
            if d.GetPropertyKey(&mut k).is_err() {
                continue;
            }
            let Ok(v) = st.GetValue(&k) else { continue };
            if v.is_empty() {
                continue;
            }
            let s = form.write(&v, &d);
            if !s.trim().is_empty() {
                out.push((label.s().into(), s));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::{testing, Lang};

    #[test]
    fn famous_shapes() {
        let _g = testing(Lang::En);
        let a = |w, h| aspect(w, h).map(|x| format!("{} {}", x.0, x.1)).unwrap_or_default();
        for (w, h, s) in [
            (1920, 1080, "16:9 1.78:1"), (1080, 1920, "9:16 0.56:1"), (3840, 2160, "16:9 1.78:1"), (1366, 768, "16:9 1.78:1"), (1920, 1088, "16:9 1.78:1"),
            (4032, 3024, "4:3 1.33:1"), (3024, 4032, "3:4 0.75:1"), (6000, 4000, "3:2 1.50:1"), (1080, 1080, "1:1 1.00:1"), (1080, 1350, "4:5 0.80:1"),
            (1920, 1200, "16:10 1.60:1"), (4096, 2160, "17:9 1.89:1"), (1998, 1080, " 1.85:1"), (3440, 1440, "21:9 2.39:1"), (2560, 1080, "21:9 2.37:1"),
            (1080, 2340, "9:19.5 0.46:1"), (1080, 2400, "9:20 0.45:1"), (256, 256, "1:1 1.00:1"),
            (1000, 370, ""), (1240, 1754, ""), (0, 5, ""),
        ] {
            assert_eq!(a(w, h), s, "{w} × {h}");
        }
        crate::lang::set(Lang::It);
        assert_eq!(a(1080, 2340), "9:19,5 0,46:1");
        assert_eq!(a(1920, 1080), "16:9 1,78:1");
    }

    #[test]
    fn values() {
        let _g = testing(Lang::It);
        let f = |f: Form, n: f64| f.number(n);
        assert_eq!((f(Form::Stop, 2.8), f(Form::Shutter, 0.008), f(Form::Shutter, 2.5)), ("f/2,8".into(), "1/125 s".into(), "2,5 s".into()));
        assert_eq!((f(Form::Unit(1e-3, 2, ""), 29970.0), f(Form::Unit(1e-3, 1, " kHz"), 44100.0)), ("29,97".into(), "44,1 kHz".into()));
        assert_eq!((f(Form::Bias, 0.33), f(Form::Bias, 0.0), f(Form::Flash, 25.0)), ("+0,3 EV".into(), "0 EV".into(), "Scattato".into()));
        assert_eq!((f(Form::Rate, 320000.0), f(Form::Rate, 8.4e6), f(Form::Channels, 2.0)), ("320 kbit/s".into(), "8,4 Mbit/s".into(), "2 (stereo)".into()));
    }
}
