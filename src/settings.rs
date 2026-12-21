//! Settings and the last recording, kept in %APPDATA%\VibeClicker.

use crate::clicker::ClickerConfig;
use crate::keys::Hotkeys;
use crate::recording::PlaybackConfig;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub clicker: ClickerConfig,
    pub playback: PlaybackConfig,
    pub check_updates_on_start: bool,
    pub hotkeys: Hotkeys,
    /// Minimizing the window hides it to the tray icon.
    pub minimize_to_tray: bool,
    /// Small always-on-top badge while clicking, recording or playing.
    pub show_overlay: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            clicker: ClickerConfig::default(),
            playback: PlaybackConfig::default(),
            check_updates_on_start: true,
            hotkeys: Hotkeys::default(),
            minimize_to_tray: true,
            show_overlay: true,
        }
    }
}

pub fn data_dir() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("APPDATA")?).join("VibeClicker");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

pub fn last_recording_path() -> Option<PathBuf> {
    Some(data_dir()?.join("last_recording.json"))
}

impl Settings {
    fn path() -> Option<PathBuf> {
        Some(data_dir()?.join("settings.json"))
    }

    pub fn load() -> Self {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| Self::from_json(&s))
            .unwrap_or_default()
    }

    fn from_json(json: &str) -> Option<Self> {
        let mut s: Self = serde_json::from_str(json).ok()?;
        s.clicker.migrate();
        Some(s)
    }

    pub fn save(&self) {
        if let (Some(path), Ok(json)) = (Self::path(), serde_json::to_string_pretty(self)) {
            let _ = std::fs::write(path, json);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clicker::ClickKind;

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let s: Settings = serde_json::from_str(r#"{"check_updates_on_start": false}"#).unwrap();
        assert!(!s.check_updates_on_start);
        assert_eq!(s.clicker, ClickerConfig::default());
    }

    #[test]
    fn old_double_click_setting_becomes_double() {
        let old = r#"{"clicker": {"button": "Left", "double_click": true, "fixed_ms": 250}}"#;
        let s = Settings::from_json(old).unwrap();
        assert_eq!(s.clicker.kind, ClickKind::Double);
        assert_eq!(s.clicker.fixed_ms, 250);

        let off = r#"{"clicker": {"double_click": false}}"#;
        assert_eq!(
            Settings::from_json(off).unwrap().clicker.kind,
            ClickKind::Single
        );
    }

    #[test]
    fn saved_settings_round_trip_without_old_field() {
        let mut s = Settings::default();
        s.clicker.kind = ClickKind::Hold;
        s.hotkeys.play.ctrl = true;
        let json = serde_json::to_string(&s).unwrap();
        assert!(!json.contains("double_click"));
        assert_eq!(Settings::from_json(&json).unwrap(), s);
    }
}
