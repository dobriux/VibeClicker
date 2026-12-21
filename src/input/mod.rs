//! Synthetic mouse input: move the pointer, press buttons, scroll.
//! Each platform has its own way to inject input; see `win.rs` and `mac.rs`.

use serde::{Deserialize, Serialize};

#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod win;

#[cfg(target_os = "macos")]
pub use mac::{button, cursor_pos, move_to, wheel};
#[cfg(windows)]
pub use win::{button, cursor_pos, move_to, wheel};

/// Tag put on every event we inject, so our own hooks can tell them apart
/// from real user input.
pub const MAGIC: usize = 0x5649_4245; // "VIBE"

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MouseButton {
    #[default]
    Left,
    Right,
    Middle,
}

impl MouseButton {
    pub fn label(self) -> &'static str {
        match self {
            MouseButton::Left => "Left",
            MouseButton::Right => "Right",
            MouseButton::Middle => "Middle",
        }
    }
}

pub fn distance(a: (i32, i32), b: (i32, i32)) -> f64 {
    let dx = (a.0 - b.0) as f64;
    let dy = (a.1 - b.1) as f64;
    (dx * dx + dy * dy).sqrt()
}
