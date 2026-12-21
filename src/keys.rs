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
            (self.alt, ALT_LABEL),
        ] {
            if on {
                s.push_str(name);
            }
        }
        s.push_str(&key_name(self.vk));
        s
    }
}

/// What the Alt key is called on this platform.
const ALT_LABEL: &str = if cfg!(target_os = "macos") {
    "Option+"
} else {
    "Alt+"
};

/// A macOS virtual key code (kVK_*, the physical key on a US layout) as the
/// matching Windows virtual-key code, which is what hotkeys store everywhere.
/// `None` for keys with no Windows equivalent.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn vk_from_mac(code: u16) -> Option<u16> {
    // Letters and digits by their kVK_ANSI_* codes.
    const LETTERS: [(u16, u8); 36] = [
        (0x00, b'A'),
        (0x0B, b'B'),
        (0x08, b'C'),
        (0x02, b'D'),
        (0x0E, b'E'),
        (0x03, b'F'),
        (0x05, b'G'),
        (0x04, b'H'),
        (0x22, b'I'),
        (0x26, b'J'),
        (0x28, b'K'),
        (0x25, b'L'),
        (0x2E, b'M'),
        (0x2D, b'N'),
        (0x1F, b'O'),
        (0x23, b'P'),
        (0x0C, b'Q'),
        (0x0F, b'R'),
        (0x01, b'S'),
        (0x11, b'T'),
        (0x20, b'U'),
        (0x09, b'V'),
        (0x0D, b'W'),
        (0x07, b'X'),
        (0x10, b'Y'),
        (0x06, b'Z'),
        (0x1D, b'0'),
        (0x12, b'1'),
        (0x13, b'2'),
        (0x14, b'3'),
        (0x15, b'4'),
        (0x17, b'5'),
        (0x16, b'6'),
        (0x1A, b'7'),
        (0x1C, b'8'),
        (0x19, b'9'),
    ];
    // F1..F20 by their kVK_F* codes, in order.
    const F_KEYS: [u16; 20] = [
        0x7A, 0x78, 0x63, 0x76, 0x60, 0x61, 0x62, 0x64, 0x65, 0x6D, 0x67, 0x6F, 0x69, 0x6B, 0x71,
        0x6A, 0x40, 0x4F, 0x50, 0x5A,
    ];
    if let Some(&(_, c)) = LETTERS.iter().find(|(k, _)| *k == code) {
        return Some(u16::from(c));
    }
    if let Some(i) = F_KEYS.iter().position(|&k| k == code) {
        return Some(0x70 + i as u16);
    }
    Some(match code {
        0x52 => 0x60, // keypad 0..9
        0x53 => 0x61,
        0x54 => 0x62,
        0x55 => 0x63,
        0x56 => 0x64,
        0x57 => 0x65,
        0x58 => 0x66,
        0x59 => 0x67,
        0x5B => 0x68,
        0x5C => 0x69,
        0x43 => 0x6A,        // keypad *
        0x45 => 0x6B,        // keypad +
        0x4E => 0x6D,        // keypad -
        0x41 => 0x6E,        // keypad .
        0x4B => 0x6F,        // keypad /
        0x4C | 0x24 => 0x0D, // Enter, Return
        0x30 => 0x09,        // Tab
        0x31 => 0x20,        // Space
        0x33 => VK_BACK,     // Delete (backspace)
        0x35 => VK_ESCAPE,
        0x75 => 0x2E, // Forward delete
        0x72 => 0x2D, // Help (Insert on PC keyboards)
        0x73 => 0x24, // Home
        0x77 => 0x23, // End
        0x74 => 0x21, // Page Up
        0x79 => 0x22, // Page Down
        0x7B => 0x25, // arrows
        0x7E => 0x26,
        0x7C => 0x27,
        0x7D => 0x28,
        0x39 => 0x14, // Caps Lock
        0x29 => 0xBA, // ;
        0x18 => 0xBB, // =
        0x2B => 0xBC, // ,
        0x1B => 0xBD, // -
        0x2F => 0xBE, // .
        0x2C => 0xBF, // /
        0x32 => 0xC0, // `
        0x21 => 0xDB, // [
        0x2A => 0xDC, // backslash
        0x1E => 0xDD, // ]
        0x27 => 0xDE, // '
        0x38 | 0x3C => VK_SHIFT,
        0x3B | 0x3E => VK_CONTROL,
        0x3A | 0x3D => VK_MENU,
        0x37 | 0x36 => VK_LWIN, // Command
        _ => return None,
    })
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
mod mac_key_tests {
    use super::*;

    #[test]
    fn mac_key_codes_map_to_windows_codes() {
        assert_eq!(vk_from_mac(0x00), Some(u16::from(b'A')));
        assert_eq!(vk_from_mac(0x06), Some(u16::from(b'Z')));
        assert_eq!(vk_from_mac(0x12), Some(u16::from(b'1')));
        assert_eq!(vk_from_mac(0x1D), Some(u16::from(b'0')));
        assert_eq!(vk_from_mac(0x61), Some(VK_F6));
        assert_eq!(vk_from_mac(0x62), Some(VK_F7));
        assert_eq!(vk_from_mac(0x64), Some(VK_F8));
        assert_eq!(vk_from_mac(0x7A).map(key_name).as_deref(), Some("F1"));
        assert_eq!(vk_from_mac(0x5A).map(key_name).as_deref(), Some("F20"));
        assert_eq!(vk_from_mac(0x35), Some(VK_ESCAPE));
        assert_eq!(vk_from_mac(0x24).map(key_name).as_deref(), Some("Enter"));
        assert!(
            vk_from_mac(0x37).is_some_and(is_modifier),
            "Command is a modifier"
        );
        assert_eq!(vk_from_mac(0x3F), None, "Fn has no Windows key");
        // Every mapped key (bar modifiers, which can't be hotkeys) has a name.
        for code in 0..0x80 {
            if let Some(vk) = vk_from_mac(code).filter(|&vk| !is_modifier(vk)) {
                assert!(!key_name(vk).starts_with("Key "), "{code:#x}");
            }
        }
        // No two physical keys map to the same Windows key, except the
        // intended pairs (left/right modifiers, Return/Enter).
        let mut seen = std::collections::HashMap::new();
        for code in 0..0x80u16 {
            if let Some(vk) = vk_from_mac(code)
                && let Some(prev) = seen.insert(vk, code)
            {
                let pair = [prev, code];
                let ok = [
                    [0x24, 0x4C],
                    [0x38, 0x3C],
                    [0x3B, 0x3E],
                    [0x3A, 0x3D],
                    [0x36, 0x37],
                ];
                assert!(
                    ok.iter().any(|p| {
                        let mut q = pair;
                        q.sort();
                        *p == q
                    }),
                    "{pair:x?}"
                );
            }
        }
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
