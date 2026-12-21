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

    /// Bind `key` to `action`. If another action already uses `key`, it gets
    /// `action`'s old key instead (the two swap); that action and its new key
    /// are returned.
    pub fn rebind(&mut self, action: Action, key: Hotkey) -> Option<(Action, Hotkey)> {
        let old = self.get(action);
        let swapped = self.action_for(key).filter(|other| *other != action);
        if let Some(other) = swapped {
            self.set(other, old);
        }
        self.set(action, key);
        swapped.map(|other| (other, old))
    }

    /// The action bound to this exact key combination, if any.
    pub fn action_for(&self, key: Hotkey) -> Option<Action> {
        Action::ALL.into_iter().find(|a| self.get(*a) == key)
    }
}

/// What the keyboard hook should do with one key event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyOutcome {
    /// Let the key through to other apps.
    Pass,
    /// Hide it from other apps (the key-up or auto-repeat of a key we handled).
    Swallow,
    /// A hotkey was pressed (swallowed).
    Hotkey(Action),
    /// The hotkey of profile N was pressed (swallowed).
    Profile(usize),
    /// The key pressed while rebinding (swallowed); `None` = cancelled with Esc.
    Captured(Option<Hotkey>),
    /// Esc while picking a spot on screen (passed through).
    PickCancelled,
}

impl KeyOutcome {
    pub fn swallow(self) -> bool {
        !matches!(self, KeyOutcome::Pass | KeyOutcome::PickCancelled)
    }
}

/// The keyboard hook's decisions, free of Win32 so they can be tested.
#[derive(Debug, Default)]
pub struct KeyFilter {
    /// The next key press is captured for rebinding.
    pub capturing: bool,
    /// Key whose auto-repeat and key-up we hide, because we used its press. 0 = none.
    swallow_vk: u16,
}

impl KeyFilter {
    /// `key` is the key with the modifiers held at the time; `picking` is
    /// whether a "pick a spot" is in progress; `profile_keys` holds each
    /// profile's own hotkey, by profile index.
    pub fn on_key(
        &mut self,
        down: bool,
        key: Hotkey,
        picking: bool,
        keys: &Hotkeys,
        profile_keys: &[Option<Hotkey>],
    ) -> KeyOutcome {
        if !down {
            if self.swallow_vk == key.vk {
                self.swallow_vk = 0;
                return KeyOutcome::Swallow;
            }
            return KeyOutcome::Pass;
        }
        if is_modifier(key.vk) {
            return KeyOutcome::Pass;
        }
        if self.swallow_vk == key.vk {
            return KeyOutcome::Swallow; // auto-repeat
        }
        if self.capturing {
            self.capturing = false;
            self.swallow_vk = key.vk;
            return KeyOutcome::Captured((key.vk != VK_ESCAPE).then_some(key));
        }
        if key.vk == VK_ESCAPE && picking {
            return KeyOutcome::PickCancelled;
        }
        let outcome = if let Some(action) = keys.action_for(key) {
            KeyOutcome::Hotkey(action)
        } else if let Some(i) = profile_keys.iter().position(|k| *k == Some(key)) {
            KeyOutcome::Profile(i)
        } else {
            return KeyOutcome::Pass;
        };
        self.swallow_vk = key.vk;
        outcome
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

    const CTRL_F7: Hotkey = Hotkey {
        vk: VK_F7,
        ctrl: true,
        shift: false,
        alt: false,
    };

    #[test]
    fn rebind_to_free_key() {
        let mut keys = Hotkeys::default();
        assert_eq!(keys.rebind(Action::Clicker, CTRL_F7), None);
        assert_eq!(keys.clicker, CTRL_F7);
        assert_eq!(keys.record, Hotkey::plain(VK_F7));
        assert_eq!(keys.play, Hotkey::plain(VK_F8));
    }

    #[test]
    fn rebind_to_used_key_swaps() {
        let mut keys = Hotkeys::default();
        let swapped = keys.rebind(Action::Clicker, Hotkey::plain(VK_F8));
        assert_eq!(swapped, Some((Action::Play, Hotkey::plain(VK_F6))));
        assert_eq!(keys.clicker, Hotkey::plain(VK_F8));
        assert_eq!(keys.play, Hotkey::plain(VK_F6));
        assert_eq!(keys.record, Hotkey::plain(VK_F7));
    }

    #[test]
    fn rebind_to_own_key_changes_nothing() {
        let mut keys = Hotkeys::default();
        assert_eq!(keys.rebind(Action::Record, Hotkey::plain(VK_F7)), None);
        assert_eq!(keys, Hotkeys::default());
    }

    fn press(f: &mut KeyFilter, key: Hotkey, picking: bool) -> KeyOutcome {
        f.on_key(true, key, picking, &Hotkeys::default(), &[])
    }

    fn release(f: &mut KeyFilter, key: Hotkey) -> KeyOutcome {
        f.on_key(false, key, false, &Hotkeys::default(), &[])
    }

    #[test]
    fn hotkey_fires_once_and_hides_repeat_and_release() {
        let mut f = KeyFilter::default();
        let f6 = Hotkey::plain(VK_F6);
        assert_eq!(
            press(&mut f, f6, false),
            KeyOutcome::Hotkey(Action::Clicker)
        );
        // Holding the key auto-repeats: no second toggle.
        assert_eq!(press(&mut f, f6, false), KeyOutcome::Swallow);
        assert_eq!(release(&mut f, f6), KeyOutcome::Swallow);
        // Next press works again.
        assert_eq!(
            press(&mut f, f6, false),
            KeyOutcome::Hotkey(Action::Clicker)
        );
    }

    #[test]
    fn other_keys_and_modified_hotkeys_pass_through() {
        let mut f = KeyFilter::default();
        let a = Hotkey::plain(0x41);
        assert_eq!(press(&mut f, a, false), KeyOutcome::Pass);
        assert_eq!(release(&mut f, a), KeyOutcome::Pass);
        assert_eq!(press(&mut f, CTRL_F7, false), KeyOutcome::Pass);
        assert_eq!(press(&mut f, Hotkey::plain(0xA2), false), KeyOutcome::Pass); // ctrl
        assert!(!KeyOutcome::Pass.swallow());
    }

    #[test]
    fn capture_takes_next_key_with_modifiers() {
        let mut f = KeyFilter {
            capturing: true,
            ..Default::default()
        };
        // A bare modifier is not captured; wait for the real key.
        assert_eq!(press(&mut f, Hotkey::plain(0xA2), false), KeyOutcome::Pass);
        // F6 is a hotkey, but while capturing it is captured instead.
        let ctrl_f6 = Hotkey {
            ctrl: true,
            ..Hotkey::plain(VK_F6)
        };
        assert_eq!(
            press(&mut f, ctrl_f6, false),
            KeyOutcome::Captured(Some(ctrl_f6))
        );
        assert!(!f.capturing);
        assert_eq!(release(&mut f, ctrl_f6), KeyOutcome::Swallow);
    }

    #[test]
    fn escape_cancels_capture_or_pick() {
        let mut f = KeyFilter {
            capturing: true,
            ..Default::default()
        };
        let esc = Hotkey::plain(VK_ESCAPE);
        assert_eq!(press(&mut f, esc, false), KeyOutcome::Captured(None));
        release(&mut f, esc);
        assert_eq!(press(&mut f, esc, true), KeyOutcome::PickCancelled);
        assert!(!KeyOutcome::PickCancelled.swallow());
        assert_eq!(press(&mut f, esc, false), KeyOutcome::Pass);
    }

    #[test]
    fn profile_hotkeys_fire_and_hide_repeat() {
        let mut f = KeyFilter::default();
        let ctrl1 = Hotkey {
            ctrl: true,
            ..Hotkey::plain(0x31)
        };
        let profiles = [None, Some(ctrl1)];
        let keys = Hotkeys::default();
        assert_eq!(
            f.on_key(true, ctrl1, false, &keys, &profiles),
            KeyOutcome::Profile(1)
        );
        assert_eq!(
            f.on_key(true, ctrl1, false, &keys, &profiles),
            KeyOutcome::Swallow
        );
        assert_eq!(
            f.on_key(false, ctrl1, false, &keys, &profiles),
            KeyOutcome::Swallow
        );
        // Plain "1" is not Ctrl+1.
        let one = Hotkey::plain(0x31);
        assert_eq!(
            f.on_key(true, one, false, &keys, &profiles),
            KeyOutcome::Pass
        );
        // A global hotkey wins over a profile with the same key.
        let f6 = Hotkey::plain(VK_F6);
        let clash = [Some(f6)];
        assert_eq!(
            f.on_key(true, f6, false, &keys, &clash),
            KeyOutcome::Hotkey(Action::Clicker)
        );
    }

    #[test]
    fn old_settings_without_hotkeys_get_defaults() {
        let k: Hotkeys = serde_json::from_str("{}").unwrap();
        assert_eq!(k, Hotkeys::default());
    }
}
