//! Dettagli del file letti dal sistema di proprietà di Windows, già tradotti e formattati.
use crate::formats::Kind;
use crate::util::{fmt_date, take_pwstr, wide};
use std::path::Path;
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::UI::Shell::PropertiesSystem::*;

pub type Rows = Vec<(String, String)>;

pub fn read(path: &Path, kind: Kind) -> Rows {
    let names: &[(&str, &str)] = match kind {
        Kind::Image => &[
            ("System.Photo.DateTaken", "Data dello scatto"),
            ("System.Photo.CameraManufacturer", "Marca fotocamera"),
            ("System.Photo.CameraModel", "Modello fotocamera"),
            ("System.Photo.LensModel", "Obiettivo"),
            ("System.Photo.FNumber", "Apertura"),
            ("System.Photo.ExposureTime", "Tempo di esposizione"),
            ("System.Photo.ISOSpeed", "ISO"),
            ("System.Photo.FocalLength", "Lunghezza focale"),
            ("System.Photo.ExposureBias", "Compensazione"),
            ("System.Photo.Flash", "Flash"),
            ("System.Image.BitDepth", "Profondità in bit"),
            ("System.Image.HorizontalResolution", "Risoluzione"),
            ("System.ApplicationName", "Programma"),
            ("System.Author", "Autori"),
            ("System.Copyright", "Copyright"),
        ],
        Kind::Video | Kind::Audio => &[
            ("System.Title", "Titolo"),
            ("System.Music.Artist", "Artista"),
            ("System.Music.AlbumTitle", "Album"),
            ("System.Media.Year", "Anno"),
            ("System.Music.Genre", "Genere"),
            ("System.Media.Duration", "Durata"),
            ("System.Video.FrameRate", "Fotogrammi al secondo"),
            ("System.Video.TotalBitrate", "Velocità in bit"),
            ("System.Audio.EncodingBitrate", "Velocità in bit audio"),
            ("System.Audio.SampleRate", "Campionamento"),
            ("System.Audio.ChannelCount", "Canali"),
            ("System.Media.DateEncoded", "Data di ripresa"),
        ],
        _ => &[
            ("System.Title", "Titolo"),
            ("System.Author", "Autori"),
            ("System.Document.LastAuthor", "Ultima modifica di"),
            ("System.Document.PageCount", "Pagine"),
            ("System.Document.SlideCount", "Diapositive"),
            ("System.Document.WordCount", "Parole"),
            ("System.Document.DateCreated", "Documento creato il"),
            ("System.ApplicationName", "Programma"),
        ],
    };
    let p = wide(&path.to_string_lossy());
    let mut out = vec![];
    if let Some(t) = std::fs::metadata(path).ok().and_then(|m| m.created().ok()) {
        out.push(("Creato il".to_string(), fmt_date(t)));
    }
    unsafe {
        let Ok(st) = SHGetPropertyStoreFromParsingName::<_, _, IPropertyStore>(PCWSTR(p.as_ptr()), None, GPS_BESTEFFORT) else { return out };
        for (n, label) in names {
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
            let s = d.FormatForDisplay(&v, PDFF_DEFAULT).map(|p| take_pwstr(p)).unwrap_or_default();
            // Windows aggiunge segni invisibili di direzione del testo alle date.
            let s: String = s.chars().filter(|c| !matches!(*c, '\u{200e}' | '\u{200f}')).collect();
            if !s.trim().is_empty() {
                out.push((label.to_string(), s));
            }
        }
    }
    out
}
