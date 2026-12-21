//! The tray (Windows) / menu bar (macOS) icon and its menu.
//!
//! Menu picks reach the UI as `HookEvent::Tray`. The UI keeps the hover text
//! and the clicker / record / play labels current with [`set_tooltip`] and
//! [`set_menu_labels`]. Labels hold "action\tkey", e.g. "Start clicking\tF6".

#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
pub(crate) mod win;

#[cfg(target_os = "macos")]
pub use mac::{create, remove, set_menu_labels, set_tooltip};
#[cfg(windows)]
pub use win::{create, remove, set_menu_labels, set_tooltip};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayCommand {
    Show,
    ToggleClicker,
    ToggleRecord,
    TogglePlay,
    Quit,
}
