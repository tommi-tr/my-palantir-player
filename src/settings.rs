//! Preferenze dell'utente, salvate in %APPDATA%\Palantir\settings.json.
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

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Settings {
    pub wheel_step: u32,
    pub wrap: bool,
    pub sort: Sort,
    pub descending: bool,
    pub show_hidden: bool,
    pub show_other: bool,
    pub upscale: bool,
    pub keep_zoom: bool,
    pub backdrop: Backdrop,
    pub autoplay_video: bool,
    pub autoplay_audio: bool,
    pub loop_media: bool,
    pub volume: f32,
    pub muted: bool,
    pub office_handler: bool,
    pub autohide: bool,
    pub check_updates: bool,
    pub info_open: bool,
    /// x, y, larghezza, altezza, ingrandita
    pub window: Option<(i32, i32, i32, i32, bool)>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            wheel_step: 3,
            wrap: false,
            sort: Sort::Name,
            descending: false,
            show_hidden: false,
            show_other: false,
            upscale: false,
            keep_zoom: false,
            backdrop: Backdrop::Dark,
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
        let mut s: Settings = std::fs::read(dir().join("settings.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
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
