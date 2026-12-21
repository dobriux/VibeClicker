//! Only one copy of VibeClicker runs at a time. Two copies would both react to
//! the global hotkeys (one F6 press starting one clicker and stopping the
//! other) and show two tray icons. A second launch instead asks the running
//! copy to show its window, then exits.

#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod win;

#[cfg(target_os = "macos")]
pub use mac::{claim, show_running_copy};
#[cfg(windows)]
pub use win::{claim, show_running_copy};

/// Command-line flag the updater passes when it restarts the app: the old
/// copy is still exiting, so wait for it instead of handing over to it.
pub const AFTER_UPDATE_FLAG: &str = "--after-update";
