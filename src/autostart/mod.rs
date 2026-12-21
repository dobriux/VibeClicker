//! Start the app hidden in the tray / menu bar when the user signs in.
//! Windows uses the per-user Run registry key (`win.rs`); macOS a LaunchAgent
//! (`mac.rs`). The system setting itself is the source of truth.

#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod win;

#[cfg(target_os = "macos")]
pub use mac::{is_enabled, refresh, set};
#[cfg(windows)]
pub use win::{is_enabled, refresh, set};

/// Command-line flag: start hidden in the tray / menu bar.
pub const TRAY_FLAG: &str = "--tray";

/// The switch in Settings → Window.
pub const SWITCH_LABEL: &str = if cfg!(target_os = "macos") {
    "Open at login (hidden in the menu bar)"
} else {
    "Start with Windows (hidden in the tray)"
};

/// Status line after turning it on or off.
pub fn changed_message(enabled: bool) -> &'static str {
    match (cfg!(target_os = "macos"), enabled) {
        (true, true) => "VibeClicker will open at login, in the menu bar",
        (true, false) => "VibeClicker won't open at login",
        (false, true) => "VibeClicker will start with Windows, in the tray",
        (false, false) => "VibeClicker won't start with Windows",
    }
}
