//! macOS: synthetic mouse input through Core Graphics events.
//!
//! Coordinates are global display points (origin at the top-left of the main
//! display), the same space the event tap in `hooks/mac.rs` reports.

use super::{MAGIC, MouseButton};
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton, EventField,
    ScrollEventUnit,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Buttons we are holding down, so a move while one is down is sent as a drag
/// (macOS apps only see drags as `*MouseDragged`, not `MouseMoved`).
static HELD: Mutex<[bool; 3]> = Mutex::new([false; 3]);

/// The last press: macOS apps tell a double click from two single clicks by
/// the click count on the event, so we count like the system does.
struct LastPress {
    button: MouseButton,
    at: Instant,
    pos: (i32, i32),
    count: i64,
}
static LAST_PRESS: Mutex<Option<LastPress>> = Mutex::new(None);
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

fn index(b: MouseButton) -> usize {
    match b {
        MouseButton::Left => 0,
        MouseButton::Right => 1,
        MouseButton::Middle => 2,
    }
}

fn cg_button(b: MouseButton) -> CGMouseButton {
    match b {
        MouseButton::Left => CGMouseButton::Left,
        MouseButton::Right => CGMouseButton::Right,
        MouseButton::Middle => CGMouseButton::Center,
    }
}

/// A private source, so injected events don't pick up keys the user holds
/// (Ctrl + click is a right click on macOS).
fn source() -> Option<CGEventSource> {
    CGEventSource::new(CGEventSourceStateID::Private).ok()
}

fn post(ev: CGEvent) {
    ev.set_flags(CGEventFlags::CGEventFlagNull);
    ev.set_integer_value_field(EventField::EVENT_SOURCE_USER_DATA, MAGIC as i64);
    ev.post(CGEventTapLocation::HID);
}

fn point(x: i32, y: i32) -> CGPoint {
    CGPoint::new(f64::from(x), f64::from(y))
}

pub fn cursor_pos() -> (i32, i32) {
    source()
        .and_then(|s| CGEvent::new(s).ok())
        .map(|e| {
            let p = e.location();
            (p.x.round() as i32, p.y.round() as i32)
        })
        .unwrap_or((0, 0))
}

pub fn move_to(x: i32, y: i32) {
    let held = *HELD.lock().unwrap();
    let (kind, button) = if held[0] {
        (CGEventType::LeftMouseDragged, CGMouseButton::Left)
    } else if held[1] {
        (CGEventType::RightMouseDragged, CGMouseButton::Right)
    } else if held[2] {
        (CGEventType::OtherMouseDragged, CGMouseButton::Center)
    } else {
        (CGEventType::MouseMoved, CGMouseButton::Left)
    };
    if let Some(ev) =
        source().and_then(|s| CGEvent::new_mouse_event(s, kind, point(x, y), button).ok())
    {
        post(ev);
    }
}

pub fn button(button: MouseButton, down: bool) {
    let pos = cursor_pos();
    let kind = match (button, down) {
        (MouseButton::Left, true) => CGEventType::LeftMouseDown,
        (MouseButton::Left, false) => CGEventType::LeftMouseUp,
        (MouseButton::Right, true) => CGEventType::RightMouseDown,
        (MouseButton::Right, false) => CGEventType::RightMouseUp,
        (MouseButton::Middle, true) => CGEventType::OtherMouseDown,
        (MouseButton::Middle, false) => CGEventType::OtherMouseUp,
    };
    let count = {
        let mut last = LAST_PRESS.lock().unwrap();
        let now = Instant::now();
        if down {
            let count = match last.as_ref() {
                Some(l)
                    if l.button == button
                        && now.duration_since(l.at) <= DOUBLE_CLICK
                        && super::distance(l.pos, pos) <= 4.0 =>
                {
                    l.count + 1
                }
                _ => 1,
            };
            *last = Some(LastPress {
                button,
                at: now,
                pos,
                count,
            });
            count
        } else {
            // A release carries the same count as its press.
            last.as_ref()
                .filter(|l| l.button == button)
                .map_or(1, |l| l.count)
        }
    };
    let Some(ev) = source().and_then(|s| {
        CGEvent::new_mouse_event(s, kind, point(pos.0, pos.1), cg_button(button)).ok()
    }) else {
        return;
    };
    ev.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, count);
    post(ev);
    HELD.lock().unwrap()[index(button)] = down;
}

/// `delta` is in wheel units (120 = one notch, positive = up / right).
pub fn wheel(delta: i32, horizontal: bool) {
    let lines = match delta / 120 {
        0 => delta.signum(),
        n => n,
    };
    // Axis 1 is vertical (positive = up); axis 2 horizontal (positive = left).
    let (v, h) = if horizontal { (0, -lines) } else { (lines, 0) };
    if let Some(ev) =
        source().and_then(|s| CGEvent::new_scroll_event(s, ScrollEventUnit::LINE, 2, v, h, 0).ok())
    {
        post(ev);
    }
}
