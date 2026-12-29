//! PDF con il motore integrato in Windows (lo stesso di Edge classico).
use crate::decode;
use crate::image_data::ImageData;
use crate::lang as tx;
use crate::util::{wide, Agile};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;
use windows::core::PCWSTR;
use windows::Data::Pdf::*;
use windows::Storage::Streams::*;
use windows::Win32::System::WinRT::CreateRandomAccessStreamOnFile;

type Key = (PathBuf, Option<SystemTime>);
/// Ultimi documenti aperti: girare pagina non deve rileggere il file.
static OPEN: Mutex<Vec<(Key, Agile<PdfDocument>)>> = Mutex::new(Vec::new());

fn open(path: &Path) -> Result<PdfDocument, String> {
    let key = (path.to_path_buf(), std::fs::metadata(path).ok().and_then(|m| m.modified().ok()));
    if let Some((_, d)) = OPEN.lock().unwrap().iter().find(|x| x.0 == key) {
        return Ok(d.0.clone());
    }
    let p = wide(&path.to_string_lossy());
    let doc = unsafe {
        CreateRandomAccessStreamOnFile::<_, IRandomAccessStream>(PCWSTR(p.as_ptr()), 0)
            .and_then(|s| PdfDocument::LoadFromStreamAsync(&s))
            .and_then(|a| a.join())
    }
    .map_err(|e| {
        if e.code().0 as u32 & 0xffff == 0x52b {
            String::from(tx::E_PDF_LOCKED)
        } else {
            tx::E_PDF.into()
        }
    })?;
    let mut v = OPEN.lock().unwrap();
    v.insert(0, (key, Agile(doc.clone())));
    v.truncate(4);
    Ok(doc)
}

/// Lascia il file, per poterlo rinominare o eliminare.
pub fn close(path: &Path) {
    OPEN.lock().unwrap().retain(|d| d.0 .0 != path);
}

/// Disegna una pagina in modo che riempia `max` (pixel).
pub fn page(path: &Path, page: u32, max: (u32, u32)) -> Result<ImageData, String> {
    let doc = open(path)?;
    let go = || -> windows::core::Result<ImageData> {
        let pages = doc.PageCount()?.max(1);
        let pg = doc.GetPage(page.min(pages - 1))?;
        let sz = pg.Size()?;
        let k = (max.0 as f32 / sz.Width).min(max.1 as f32 / sz.Height);
        let opt = PdfPageRenderOptions::new()?;
        opt.SetDestinationWidth(((sz.Width * k).round() as u32).clamp(1, 8192))?;
        opt.SetDestinationHeight(((sz.Height * k).round() as u32).clamp(1, 8192))?;
        // BMP: nessun tempo perso a comprimere e decomprimere.
        opt.SetBitmapEncoderId(windows::core::GUID::from_u128(0x69be8bb4_d66d_47c8_865a_ed1589433782))?;
        let st = InMemoryRandomAccessStream::new()?;
        pg.RenderWithOptionsToStreamAsync(&st, &opt)?.join()?;
        let n = st.Size()? as u32;
        let rd = DataReader::CreateDataReader(&st.GetInputStreamAt(0)?)?;
        rd.LoadAsync(n)?.join()?;
        let mut b = vec![0u8; n as usize];
        rd.ReadBytes(&mut b)?;
        let mut im = decode::from_memory(&b, None, Some(1))?;
        im.px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        // Dimensioni in punti "naturali" a 96 dpi.
        (im.fw, im.fh, im.pages) = (sz.Width.round() as u32, sz.Height.round() as u32, pages);
        Ok(im)
    };
    go().map_err(|_| tx::E_PDF_PAGE.into())
}
