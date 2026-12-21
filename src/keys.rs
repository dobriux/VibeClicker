//! Configurable global hotkeys: a virtual-key code plus optional modifiers.

use serde::{Deserialize, Serialize};

// Virtual-key codes we need by number.
pub const VK_BACK: u16 = 0x08;
pub const VK_ESCAPE: u16 = 0x1B;
const VK_SHIFT: u16 = 0x10;
const VK_CONTROL: u16 = 0x11;
const VK_MENU: u16 = 0x12;
const VK_LWIN: u16 = 0x5B;
const VK_RWIN: u16 = 0x5C;
const VK_LSHIFT: u16 = 0xA0;
const VK_RMENU: u16 = 0xA5;
pub const VK_F6: u16 = 0x75;
pub const VK_F7: u16 = 0x76;
pub const VK_F8: u16 = 0x77;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Hotkey {
    pub vk: u16,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub alt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkeys {
    pub clicker: Hotkey,
    pub record: Hotkey,
    pub play: Hotkey,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            clicker: Hotkey::plain(VK_F6),
            record: Hotkey::plain(VK_F7),
            play: Hotkey::plain(VK_F8),
        }
    }
}

/// Which action a hotkey triggers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Clicker,
    Record,
    Play,
}

impl Action {
    pub const ALL: [Action; 3] = [Action::Clicker, Action::Record, Action::Play];

    pub fn describe(self) -> &'static str {
        match self {
            Action::Clicker => "Start / stop the clicker",
            Action::Record => "Start / stop recording",
            Action::Play => "Play / stop the recording",
        }
    }
}

impl Hotkeys {
    pub fn get(&self, a: Action) -> Hotkey {
        match a {
            Action::Clicker => self.clicker,
            Action::Record => self.record,
            Action::Play => self.play,
        }
    }

    pub fn set(&mut self, a: Action, key: Hotkey) {
        match a {
            Action::Clicker => self.clicker = key,
            Action::Record => self.record = key,
            Action::Play => self.play = key,
        }
    }

    /// The action bound to this exact key combination, if any.
    pub fn action_for(&self, key: Hotkey) -> Option<Action> {
        Action::ALL.into_iter().find(|a| self.get(*a) == key)
    }
}

/// Keys that can't be a hotkey on their own.
pub fn is_modifier(vk: u16) -> bool {
    matches!(vk, VK_SHIFT | VK_CONTROL | VK_MENU | VK_LWIN | VK_RWIN)
        || (VK_LSHIFT..=VK_RMENU).contains(&vk)
}

impl Hotkey {
    pub const fn plain(vk: u16) -> Self {
        Self {
            vk,
            ctrl: false,
            shift: false,
            alt: false,
        }
    }

    /// Short label like "Ctrl+Shift+F6".
    pub fn label(self) -> String {
        let mut s = String::new();
        for (on, name) in [
            (self.ctrl, "Ctrl+"),
            (self.shift, "Shift+"),
            (self.alt, "Alt+"),
        ] {
            if on {
                s.push_str(name);
            }
        }
        s.push_str(&key_name(self.vk));
        s
    }
}

pub fn key_name(vk: u16) -> String {
    match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from(vk as u8).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x60..=0x69 => format!("Num {}", vk - 0x60),
        0x6A => "Num *".into(),
        0x6B => "Num +".into(),
        0x6D => "Num -".into(),
        0x6E => "Num .".into(),
        0x6F => "Num /".into(),
        VK_BACK => "Backspace".into(),
        0x09 => "Tab".into(),
        0x0D => "Enter".into(),
        0x13 => "Pause".into(),
        0x14 => "Caps Lock".into(),
        VK_ESCAPE => "Esc".into(),
        0x20 => "Space".into(),
        0x21 => "Page Up".into(),
        0x22 => "Page Down".into(),
        0x23 => "End".into(),
        0x24 => "Home".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0x2C => "Print Screen".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x90 => "Num Lock".into(),
        0x91 => "Scroll Lock".into(),
        0xBA => ";".into(),
        0xBB => "=".into(),
        0xBC => ",".into(),
        0xBD => "-".into(),
        0xBE => ".".into(),
        0xBF => "/".into(),
        0xC0 => "`".into(),
        0xDB => "[".into(),
        0xDC => "\\".into(),
        0xDD => "]".into(),
        0xDE => "'".into(),
        0x05 => "Mouse 4".into(),
        0x06 => "Mouse 5".into(),
        _ => format!("Key {vk:#04X}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(Hotkey::plain(VK_F6).label(), "F6");
        let k = Hotkey {
            vk: 0x41,
            ctrl: true,
            shift: true,
            alt: false,
        };
        assert_eq!(k.label(), "Ctrl+Shift+A");
        assert_eq!(key_name(0x63), "Num 3");
    }

    #[test]
    fn lookup_needs_exact_modifiers() {
        let keys = Hotkeys::default();
        assert_eq!(keys.action_for(Hotkey::plain(VK_F7)), Some(Action::Record));
        let ctrl_f7 = Hotkey {
            ctrl: true,
            ..Hotkey::plain(VK_F7)
        };
        assert_eq!(keys.action_for(ctrl_f7), None);
    }

    #[test]
    fn modifiers_are_not_hotkeys() {
        assert!(is_modifier(0x10));
        assert!(is_modifier(0xA2)); // left ctrl
        assert!(!is_modifier(VK_F6));
    }

    #[test]
    fn old_settings_without_hotkeys_get_defaults() {
        let k: Hotkeys = serde_json::from_str("{}").unwrap();
        assert_eq!(k, Hotkeys::default());
    }
}
