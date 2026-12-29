//! Preferenze dell'utente, salvate in %APPDATA%\Palantir\settings.json.
use crate::lang::Lang;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
pub enum Sort {
    Name,
    Date,
    Size,
    Type,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
pub enum Backdrop {
    Dark,
    Black,
    Gray,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
pub enum Tint {
    /// Il fuoco dell'icona.
    Fire,
    /// Il colore scelto dall'utente in Windows.
    Windows,
}

/// Cresce quando cambia un valore predefinito che va portato anche a chi ha già il programma.
const SCHEMA: u32 = 2;
fn no_schema() -> u32 {
    1
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Settings {
    #[serde(default = "no_schema")]
    schema: u32,
    pub lang: Lang,
    pub wheel_step: u32,
    pub wrap: bool,
    pub sort: Sort,
    pub descending: bool,
    pub show_hidden: bool,
    pub show_other: bool,
    pub upscale: bool,
    pub keep_zoom: bool,
    /// Una foto ruotata si salva ruotata.
    pub save_rotation: bool,
    pub backdrop: Backdrop,
    pub tint: Tint,
    /// I video più grandi dello schermo si mostrano alla risoluzione dello schermo.
    pub light_video: bool,
    pub autoplay_video: bool,
    pub autoplay_audio: bool,
    pub loop_media: bool,
    pub volume: f32,
    pub muted: bool,
    pub office_handler: bool,
    pub autohide: bool,
    pub check_updates: bool,
    /// All'avvio il pannello è sempre chiuso.
    #[serde(skip)]
    pub info_open: bool,
    /// x, y, larghezza, altezza, ingrandita
    pub window: Option<(i32, i32, i32, i32, bool)>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            schema: SCHEMA,
            lang: Lang::En,
            wheel_step: 1,
            wrap: false,
            sort: Sort::Name,
            descending: false,
            show_hidden: false,
            show_other: false,
            upscale: false,
            keep_zoom: false,
            save_rotation: true,
            backdrop: Backdrop::Dark,
            tint: Tint::Fire,
            light_video: true,
            autoplay_video: false,
            autoplay_audio: false,
            loop_media: false,
            volume: 0.8,
            muted: false,
            office_handler: false,
            autohide: true,
            check_updates: true,
            info_open: false,
            window: None,
        }
    }
}

pub fn dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join("Palantir")
}

impl Settings {
    pub fn load() -> Self {
        Self::parse(&std::fs::read(dir().join("settings.json")).unwrap_or_default())
    }

    fn parse(b: &[u8]) -> Self {
        let mut s: Settings = serde_json::from_slice(b).unwrap_or_default();
        if s.schema < 2 && s.wheel_step == 3 {
            // Tre era il vecchio valore predefinito, non una scelta.
            s.wheel_step = 1;
        }
        s.schema = SCHEMA;
        s.wheel_step = s.wheel_step.clamp(1, 50);
        s.volume = if s.volume.is_finite() { s.volume.clamp(0.0, 1.0) } else { 0.8 };
        s
    }

    pub fn save(&self) {
        let d = dir();
        let _ = std::fs::create_dir_all(&d);
        if let Ok(j) = serde_json::to_vec_pretty(self) {
            // Scrittura in due tempi: un'interruzione non lascia un file a metà.
            let tmp = d.join(format!("settings.{}.tmp", std::process::id()));
            if std::fs::write(&tmp, j).is_ok() {
                let _ = std::fs::rename(&tmp, d.join("settings.json"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_files() {
        let s = Settings::parse(br#"{"wheel_step":3,"info_open":true,"volume":0.5}"#);
        assert_eq!((s.wheel_step, s.info_open, s.volume, s.light_video), (1, false, 0.5, true));
        assert_eq!(Settings::parse(br#"{"wheel_step":5}"#).wheel_step, 5);
        assert_eq!(Settings::parse(br#"{"schema":2,"wheel_step":3}"#).wheel_step, 3);
        assert_eq!(Settings::parse(b"").wheel_step, 1);
        // Chi aggiorna trova l'inglese; una scelta già fatta resta.
        assert_eq!((s.lang, Settings::parse(br#"{"schema":2}"#).lang, s.save_rotation), (Lang::En, Lang::En, true));
        assert_eq!(Settings::parse(br#"{"schema":2,"lang":"It"}"#).lang, Lang::It);
        let j = serde_json::to_vec(&s).unwrap();
        assert_eq!(Settings::parse(&j).schema, SCHEMA);
    }
}
