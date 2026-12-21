//! Synthetic mouse input through the Win32 `SendInput` / `SetCursorPos` APIs.

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SetCursorPos};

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
    pub const ALL: [MouseButton; 3] = [MouseButton::Left, MouseButton::Right, MouseButton::Middle];

    pub fn label(self) -> &'static str {
        match self {
            MouseButton::Left => "Left",
            MouseButton::Right => "Right",
            MouseButton::Middle => "Middle",
        }
    }

    fn flags(self, down: bool) -> MOUSE_EVENT_FLAGS {
        match (self, down) {
            (MouseButton::Left, true) => MOUSEEVENTF_LEFTDOWN,
            (MouseButton::Left, false) => MOUSEEVENTF_LEFTUP,
            (MouseButton::Right, true) => MOUSEEVENTF_RIGHTDOWN,
            (MouseButton::Right, false) => MOUSEEVENTF_RIGHTUP,
            (MouseButton::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
            (MouseButton::Middle, false) => MOUSEEVENTF_MIDDLEUP,
        }
    }
}

pub fn cursor_pos() -> (i32, i32) {
    let mut p = POINT::default();
    // SAFETY: `p` is a valid, writable POINT.
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

pub fn move_to(x: i32, y: i32) {
    // SAFETY: plain Win32 call with value arguments.
    let _ = unsafe { SetCursorPos(x, y) };
}

fn send(flags: MOUSE_EVENT_FLAGS, data: i32) {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: MAGIC,
            },
        },
    };
    // SAFETY: one fully initialised INPUT with the correct struct size.
    unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
}

pub fn button(button: MouseButton, down: bool) {
    send(button.flags(down), 0);
}

pub fn click(button_: MouseButton, double: bool) {
    let times = if double { 2 } else { 1 };
    for _ in 0..times {
        button(button_, true);
        button(button_, false);
    }
}

/// `delta` is in wheel units (120 = one notch).
pub fn wheel(delta: i32, horizontal: bool) {
    let flags = if horizontal {
        MOUSEEVENTF_HWHEEL
    } else {
        MOUSEEVENTF_WHEEL
    };
    send(flags, delta);
}

pub fn distance(a: (i32, i32), b: (i32, i32)) -> f64 {
    let dx = (a.0 - b.0) as f64;
    let dy = (a.1 - b.1) as f64;
    (dx * dx + dy * dy).sqrt()
}
