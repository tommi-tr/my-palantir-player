//! Quali file sappiamo mostrare e sotto quale "pallino" finiscono.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Image,
    Video,
    Audio,
    Pdf,
    Text,
    /// Documenti, fogli e presentazioni: anteprima disegnata da noi.
    Office,
    /// Formati che solo un gestore di anteprima di Windows sa mostrare (rtf, msg...).
    Handler,
    Other,
}

pub const RAW: &[&str] = &[
    "raw", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "dng", "orf", "rw2", "raf", "pef", "srw", "x3f",
    "erf", "kdc", "dcr", "mrw", "mos", "mef", "3fr", "fff", "iiq", "rwl", "gpr",
];

pub fn ext_of(name: &str) -> String {
    match name.rfind('.') {
        Some(i) if i + 1 < name.len() => name[i + 1..].to_lowercase(),
        _ => String::new(),
    }
}

/// Tipo di contenuto ed etichetta del pallino (vuota = usa l'estensione).
pub fn classify(ext: &str) -> (Kind, &'static str) {
    use Kind::*;
    if RAW.contains(&ext) {
        return (Image, "RAW");
    }
    match ext {
        "jpg" | "jpeg" | "jpe" | "jfif" => (Image, "JPEG"),
        "heic" | "heif" | "hif" => (Image, "HEIC"),
        "tif" | "tiff" => (Image, "TIFF"),
        "svg" | "svgz" => (Image, "SVG"),
        "psd" | "psb" => (Image, "PSD"),
        "ico" | "cur" => (Image, "ICO"),
        "jxr" | "wdp" | "hdp" => (Image, "JXR"),
        "pbm" | "pgm" | "ppm" | "pnm" | "pam" => (Image, "PNM"),
        "png" | "apng" => (Image, "PNG"),
        "gif" | "bmp" | "dib" | "webp" | "avif" | "tga" | "hdr" | "exr" | "qoi" | "dds" | "ff" => (Image, ""),
        "jxl" | "jp2" | "j2k" => (Image, ""),
        "mp4" | "m4v" => (Video, "MP4"),
        "mpg" | "mpeg" | "m2v" | "vob" | "mpe" => (Video, "MPEG"),
        "mts" | "m2ts" => (Video, "MTS"),
        "mov" | "qt" => (Video, "MOV"),
        "avi" | "mkv" | "webm" | "wmv" | "flv" | "3gp" | "3g2" | "ogv" | "asf" | "f4v" | "divx" | "mxf" | "rmvb" => {
            (Video, "")
        }
        "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" | "oga" | "opus" | "wma" | "aiff" | "aif" | "amr" | "ape"
        | "mka" | "ac3" | "m4b" | "mid" => (Audio, ""),
        "pdf" => (Pdf, "PDF"),
        // I file .ai di Illustrator contengono quasi sempre un PDF.
        "ai" => (Pdf, "AI"),
        "doc" | "docx" | "docm" | "dot" | "dotx" => (Office, "DOC"),
        "xls" | "xlsx" | "xlsm" | "xlsb" | "xltx" => (Office, "XLS"),
        "ppt" | "pptx" | "pptm" | "pps" | "ppsx" | "potx" => (Office, "PPT"),
        "csv" | "tsv" | "ods" | "odt" | "odp" | "rtf" => (Office, ""),
        "msg" | "vsd" | "vsdx" => (Handler, ""),
        "txt" | "log" | "md" | "json" | "xml" | "yaml" | "yml" | "ini" | "cfg" | "conf" | "toml" | "srt" | "vtt"
        | "html" | "htm" | "css" | "js" | "ts" | "tsx" | "jsx" | "py" | "rs" | "c" | "h" | "cpp" | "hpp" | "cs"
        | "java" | "kt" | "go" | "rb" | "php" | "sh" | "bat" | "cmd" | "ps1" | "sql" | "tex" | "nfo" | "reg"
        | "lua" | "vbs" | "swift" | "r" | "eml" | "ics" | "vcf" | "cue" | "m3u" | "m3u8" | "gitignore" => (Text, ""),
        _ => (Other, ""),
    }
}

pub fn label(ext: &str) -> String {
    let l = classify(ext).1;
    if !l.is_empty() {
        l.into()
    } else if ext.is_empty() {
        "FILE".into()
    } else {
        ext.to_uppercase()
    }
}

/// Estensioni mostrate nella finestra "Apri file".
pub fn open_filter() -> String {
    let all = "jpg jpeg jfif png apng gif bmp webp heic heif avif tif tiff svg psd ico tga hdr exr qoi dds jxr jxl raw cr2 cr3 nef nrw arw dng orf rw2 raf pef srw \
      mp4 m4v mov avi mkv webm wmv flv mpg mpeg mts m2ts 3gp ogv vob mp3 wav flac m4a aac ogg opus wma aiff aif pdf ai doc docx xls xlsx ppt pptx odt ods odp csv rtf txt md log json xml";
    all.split_whitespace().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn labels() {
        assert_eq!(label("jpg"), "JPEG");
        assert_eq!(label("jfif"), "JPEG");
        assert_eq!(label("pptx"), "PPT");
        assert_eq!(label("nef"), "RAW");
        assert_eq!(label("mkv"), "MKV");
        assert_eq!(label(""), "FILE");
        assert_eq!(ext_of("Foto.Mare.JPG"), "jpg");
        assert_eq!(ext_of("senza"), "");
    }

    /// Ciò che l'installer dichiara a Windows, il programma lo deve conoscere e proporre in "Apri file".
    #[test]
    fn installer_declares_only_known_formats() {
        let iss = include_str!("../installer/palantir.iss");
        let open = open_filter();
        let kinds: [(&str, &[Kind]); 5] =
            [("Images", &[Kind::Image]), ("Videos", &[Kind::Video]), ("Audios", &[Kind::Audio]), ("Docs", &[Kind::Pdf, Kind::Office]), ("Texts", &[Kind::Text])];
        for (name, kinds) in kinds {
            let l = iss.lines().find_map(|l| l.trim().strip_prefix(name)?.trim().strip_prefix("= '")?.strip_suffix("';")).expect(name);
            for e in l.split(' ') {
                assert!(kinds.contains(&classify(e).0), "{e}");
                assert!(open.split(';').any(|x| x.strip_prefix("*.") == Some(e)), "{e} manca in Apri file");
            }
        }
    }
}
