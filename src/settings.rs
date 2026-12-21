//! Settings and the last recording, kept in %APPDATA%\VibeClicker on Windows
//! and ~/Library/Application Support/VibeClicker on macOS.

use crate::clicker::ClickerConfig;
use crate::keys::{Hotkey, Hotkeys};
use crate::recording::PlaybackConfig;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A named, saved Clicker setup.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub clicker: ClickerConfig,
    /// Starts (or stops) this profile directly, from any window.
    #[serde(default)]
    pub hotkey: Option<Hotkey>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The Clicker settings being edited: a working copy of the active profile,
    /// written back to it by [`Settings::sync_profile`].
    pub clicker: ClickerConfig,
    pub profiles: Vec<Profile>,
    pub active_profile: usize,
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
            profiles: Vec::new(),
            active_profile: 0,
            playback: PlaybackConfig::default(),
            check_updates_on_start: true,
            hotkeys: Hotkeys::default(),
            minimize_to_tray: true,
            show_overlay: true,
        }
    }
}

pub const DEFAULT_PROFILE: &str = "Default";

pub fn data_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    let base = PathBuf::from(std::env::var_os("APPDATA")?);
    #[cfg(not(windows))]
    let base = PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support");
    let dir = base.join("VibeClicker");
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
            .unwrap_or_else(|| {
                let mut s = Self::default();
                s.normalize_profiles();
                s
            })
    }

    fn from_json(json: &str) -> Option<Self> {
        let mut s: Self = serde_json::from_str(json).ok()?;
        s.clicker.migrate();
        for p in &mut s.profiles {
            p.clicker.migrate();
        }
        s.normalize_profiles();
        Some(s)
    }

    /// Make sure there is at least one profile and the active one is loaded.
    /// Settings from before profiles existed become a profile named "Default".
    pub fn normalize_profiles(&mut self) {
        if self.profiles.is_empty() {
            self.profiles.push(Profile {
                name: DEFAULT_PROFILE.into(),
                clicker: self.clicker.clone(),
                hotkey: None,
            });
            self.active_profile = 0;
        }
        self.active_profile = self.active_profile.min(self.profiles.len() - 1);
        self.clicker = self.profiles[self.active_profile].clicker.clone();
    }

    pub fn profile_name(&self) -> &str {
        self.profiles
            .get(self.active_profile)
            .map_or(DEFAULT_PROFILE, |p| p.name.as_str())
    }

    /// Copy the edited Clicker settings into the active profile.
    pub fn sync_profile(&mut self) {
        if let Some(p) = self.profiles.get_mut(self.active_profile)
            && p.clicker != self.clicker
        {
            p.clicker = self.clicker.clone();
        }
    }

    pub fn switch_profile(&mut self, index: usize) {
        if index < self.profiles.len() {
            self.sync_profile();
            self.active_profile = index;
            self.clicker = self.profiles[index].clicker.clone();
        }
    }

    /// Add a profile with default settings and switch to it.
    pub fn new_profile(&mut self) {
        let name = self.unique_name("New profile", None);
        self.push_profile(name, ClickerConfig::default());
    }

    /// Copy the active profile and switch to the copy.
    pub fn duplicate_profile(&mut self) {
        self.sync_profile();
        let name = self.unique_name(&format!("{} copy", self.profile_name()), None);
        self.push_profile(name, self.clicker.clone());
    }

    fn push_profile(&mut self, name: String, clicker: ClickerConfig) {
        self.sync_profile();
        self.profiles.push(Profile {
            name,
            clicker,
            hotkey: None,
        });
        self.switch_profile(self.profiles.len() - 1);
    }

    /// Rename the active profile. Blank names are ignored; a name another
    /// profile uses gets a number added.
    pub fn rename_profile(&mut self, name: &str) {
        let name = name.trim();
        if name.is_empty() || name == self.profile_name() {
            return;
        }
        let name = self.unique_name(name, Some(self.active_profile));
        if let Some(p) = self.profiles.get_mut(self.active_profile) {
            p.name = name;
        }
    }

    /// Delete the active profile (never the last one) and switch to its neighbour.
    pub fn delete_profile(&mut self) -> bool {
        if self.profiles.len() < 2 {
            return false;
        }
        self.profiles.remove(self.active_profile);
        self.active_profile = self.active_profile.min(self.profiles.len() - 1);
        self.clicker = self.profiles[self.active_profile].clicker.clone();
        true
    }

    /// Each profile's hotkey, by index, for the keyboard hook.
    pub fn profile_hotkeys(&self) -> Vec<Option<Hotkey>> {
        self.profiles.iter().map(|p| p.hotkey).collect()
    }

    /// Give the active profile a hotkey (`None` removes it). A key used by a
    /// main action is refused; a key used by another profile moves here and
    /// that profile's name is returned.
    pub fn set_profile_hotkey(&mut self, key: Option<Hotkey>) -> Result<Option<String>, String> {
        let i = self.active_profile;
        if let Some(k) = key
            && let Some(action) = self.hotkeys.action_for(k)
        {
            return Err(format!(
                "{} is already used to {}",
                k.label(),
                action.describe().to_lowercase()
            ));
        }
        let moved_from = key.and_then(|k| self.clear_profile_hotkey(k, Some(i)));
        if let Some(p) = self.profiles.get_mut(i) {
            p.hotkey = key;
        }
        Ok(moved_from)
    }

    /// Remove `key` from any profile other than `except`; returns that profile's name.
    pub fn clear_profile_hotkey(&mut self, key: Hotkey, except: Option<usize>) -> Option<String> {
        let (_, p) = self
            .profiles
            .iter_mut()
            .enumerate()
            .find(|(j, p)| Some(*j) != except && p.hotkey == Some(key))?;
        p.hotkey = None;
        Some(p.name.clone())
    }

    /// `base`, or `base 2`, `base 3`, … if another profile already has it
    /// (case-insensitive). `skip` is a profile that may keep its own name.
    fn unique_name(&self, base: &str, skip: Option<usize>) -> String {
        let taken = |n: &str| {
            self.profiles
                .iter()
                .enumerate()
                .any(|(i, p)| Some(i) != skip && p.name.eq_ignore_ascii_case(n))
        };
        if !taken(base) {
            return base.to_owned();
        }
        (2..)
            .map(|i| format!("{base} {i}"))
            .find(|n| !taken(n))
            .expect("some number is free")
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
    use crate::clicker::{ClickKind, Target};

    fn names(s: &Settings) -> Vec<&str> {
        s.profiles.iter().map(|p| p.name.as_str()).collect()
    }

    #[test]
    fn settings_before_profiles_become_default_profile() {
        let old = r#"{"clicker": {"fixed_ms": 250, "target": "Point"}}"#;
        let s = Settings::from_json(old).unwrap();
        assert_eq!(names(&s), ["Default"]);
        assert_eq!(s.active_profile, 0);
        assert_eq!(s.profiles[0].clicker.fixed_ms, 250);
        assert_eq!(s.clicker.fixed_ms, 250);
    }

    #[test]
    fn switching_keeps_each_profiles_changes() {
        let mut s = Settings::default();
        s.normalize_profiles();
        s.clicker.fixed_ms = 20;
        s.new_profile();
        assert_eq!(names(&s), ["Default", "New profile"]);
        assert_eq!(s.active_profile, 1);
        assert_eq!(s.clicker, ClickerConfig::default());
        s.clicker.target = Target::Sequence;

        s.switch_profile(0);
        assert_eq!(s.clicker.fixed_ms, 20);
        assert_eq!(s.clicker.target, Target::Cursor);
        s.switch_profile(1);
        assert_eq!(s.clicker.target, Target::Sequence);
        assert_eq!(s.clicker.fixed_ms, ClickerConfig::default().fixed_ms);
    }

    #[test]
    fn duplicate_copies_current_edits_with_unique_name() {
        let mut s = Settings::default();
        s.normalize_profiles();
        s.clicker.fixed_ms = 333;
        s.duplicate_profile();
        s.switch_profile(0);
        s.duplicate_profile();
        assert_eq!(names(&s), ["Default", "Default copy", "Default copy 2"]);
        assert_eq!(s.clicker.fixed_ms, 333);
        assert_eq!(s.profiles[1].clicker.fixed_ms, 333);
    }

    #[test]
    fn rename_ignores_blank_and_avoids_duplicates() {
        let mut s = Settings::default();
        s.normalize_profiles();
        s.new_profile();
        s.rename_profile("   ");
        assert_eq!(s.profile_name(), "New profile");
        s.rename_profile("  default ");
        assert_eq!(s.profile_name(), "default 2");
        s.rename_profile("Farm");
        s.rename_profile("FARM"); // a case change of its own name is fine
        assert_eq!(s.profile_name(), "FARM");
    }

    #[test]
    fn delete_keeps_at_least_one_profile() {
        let mut s = Settings::default();
        s.normalize_profiles();
        assert!(!s.delete_profile());
        s.new_profile();
        s.clicker.fixed_ms = 77;
        s.switch_profile(0);
        s.clicker.fixed_ms = 11;
        s.sync_profile();
        assert!(s.delete_profile());
        assert_eq!(names(&s), ["New profile"]);
        assert_eq!(s.clicker.fixed_ms, 77);
    }

    #[test]
    fn profile_hotkeys_cannot_clash() {
        use crate::keys::VK_F6;
        let ctrl1 = Hotkey {
            ctrl: true,
            ..Hotkey::plain(0x31)
        };
        let mut s = Settings::default();
        s.normalize_profiles();
        // A main hotkey is refused.
        assert!(s.set_profile_hotkey(Some(Hotkey::plain(VK_F6))).is_err());
        assert_eq!(s.profiles[0].hotkey, None);

        assert_eq!(s.set_profile_hotkey(Some(ctrl1)), Ok(None));
        s.new_profile();
        // Taking a key from another profile moves it.
        assert_eq!(
            s.set_profile_hotkey(Some(ctrl1)),
            Ok(Some("Default".into()))
        );
        assert_eq!(s.profile_hotkeys(), vec![None, Some(ctrl1)]);
        assert_eq!(s.set_profile_hotkey(None), Ok(None));
        assert_eq!(s.profile_hotkeys(), vec![None, None]);
    }

    #[test]
    fn active_index_out_of_range_is_clamped() {
        let json =
            r#"{"profiles": [{"name": "A", "clicker": {"fixed_ms": 5}}], "active_profile": 9}"#;
        let s = Settings::from_json(json).unwrap();
        assert_eq!(s.active_profile, 0);
        assert_eq!(s.clicker.fixed_ms, 5);
    }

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
        s.normalize_profiles();
        s.clicker.kind = ClickKind::Hold;
        s.clicker.target = Target::Sequence;
        s.clicker
            .sequence
            .push(crate::clicker::Step::at(10, 20, None));
        s.hotkeys.play.ctrl = true;
        s.sync_profile();
        let json = serde_json::to_string(&s).unwrap();
        assert!(!json.contains("double_click"));
        assert_eq!(Settings::from_json(&json).unwrap(), s);
    }
}
