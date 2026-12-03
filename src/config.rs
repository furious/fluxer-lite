//! Preferences in %APPDATA%\FluxerLite\config.json. The token is encrypted.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Main window measurements.
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct MainSize {
    pub list: i32,
    /// Extra width when a channel is open.
    pub channel: i32,
    pub height: i32,
}

impl Default for MainSize {
    fn default() -> Self {
        MainSize { list: 250, channel: 420, height: 480 }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub server: String,
    pub username: String,
    pub token: Option<String>,
    pub dark: bool,
    /// Interface language code (`i18n::LANGUAGES`); empty follows Windows.
    pub language: String,
    /// What to do with a new DM: index into `dialogs::POPUPS`.
    pub popup: i32,
    pub notifications: bool,
    pub sound: bool,
    pub photos: bool,
    /// Closing the main window only hides it.
    pub close_hides: bool,
    pub main: MainSize,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            server: String::new(),
            username: String::new(),
            token: None,
            dark: false,
            language: String::new(),
            popup: 0,
            notifications: true,
            sound: true,
            photos: true,
            close_hides: true,
            main: MainSize::default(),
        }
    }
}

fn path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("FluxerLite\\config.json"))
}

impl Config {
    pub fn load() -> Self {
        path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(p) = path() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(p, s);
        }
    }
}
