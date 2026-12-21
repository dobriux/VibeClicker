//! macOS: a Core Graphics event tap on its own thread's run loop.
//!
//! An active tap (one that can swallow events, for hotkeys and picking) needs
//! the Accessibility permission. Until the user grants it the tap can't be
//! created, so the thread retries every second; the UI shows how to grant it.

use super::{MouseInput, on_key, on_mouse};
use crate::input::{MAGIC, MouseButton};
use crate::keys::{Hotkey, vk_from_mac};
use core_foundation::base::TCFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
use core_foundation::string::CFString;
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventTapProxy, CGEventType, CallbackResult, EventField,
};
use std::ffi::c_void;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::time::Duration;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventTapEnable(tap: *mut c_void, enable: bool);
}

/// The tap's mach port, to switch it back on when macOS turns it off.
static TAP: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// Whether the user has allowed VibeClicker under Privacy & Security →
/// Accessibility. Without it the app can neither click nor see hotkeys.
pub fn access_granted() -> bool {
    // SAFETY: plain query, no arguments.
    unsafe { AXIsProcessTrusted() }
}

/// Ask macOS to list the app under Accessibility (showing its prompt) and
/// open that settings page.
pub fn request_access() {
    let key = CFString::new("AXTrustedCheckOptionPrompt");
    let options =
        CFDictionary::from_CFType_pairs(&[(key.as_CFType(), CFBoolean::true_value().as_CFType())]);
    // SAFETY: `options` is a valid CFDictionary for the duration of the call.
    unsafe { AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef()) };
    let _ = std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        .spawn();
}

/// Create the event tap (retrying until it is allowed), then run this
/// thread's run loop forever.
pub(super) fn run() {
    let events = vec![
        CGEventType::MouseMoved,
        CGEventType::LeftMouseDown,
        CGEventType::LeftMouseUp,
        CGEventType::RightMouseDown,
        CGEventType::RightMouseUp,
        CGEventType::OtherMouseDown,
        CGEventType::OtherMouseUp,
        CGEventType::LeftMouseDragged,
        CGEventType::RightMouseDragged,
        CGEventType::OtherMouseDragged,
        CGEventType::ScrollWheel,
        CGEventType::KeyDown,
        CGEventType::KeyUp,
    ];
    loop {
        let Ok(tap) = CGEventTap::new(
            CGEventTapLocation::Session,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            events.clone(),
            on_event,
        ) else {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        TAP.store(
            tap.mach_port().as_concrete_TypeRef() as *mut c_void,
            Ordering::SeqCst,
        );
        let Ok(source) = tap.mach_port().create_runloop_source(0) else {
            return;
        };
        // SAFETY: reading an immutable framework constant.
        CFRunLoop::get_current().add_source(&source, unsafe { kCFRunLoopCommonModes });
        tap.enable();
        CFRunLoop::run_current();
        return;
    }
}

fn on_event(_proxy: CGEventTapProxy, kind: CGEventType, event: &CGEvent) -> CallbackResult {
    // macOS switches a tap off if it is slow or the user is typing a password;
    // switch it straight back on.
    if matches!(
        kind,
        CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput
    ) {
        let port = TAP.load(Ordering::SeqCst);
        if !port.is_null() {
            // SAFETY: `port` is our live tap's mach port (the tap is never dropped).
            unsafe { CGEventTapEnable(port, true) };
        }
        return CallbackResult::Keep;
    }
    if event.get_integer_value_field(EventField::EVENT_SOURCE_USER_DATA) == MAGIC as i64 {
        return CallbackResult::Keep; // our own injected input
    }
    let swallow = match kind {
        CGEventType::KeyDown | CGEventType::KeyUp => key_event(kind, event),
        _ => mouse_input(kind, event).is_some_and(|input| {
            let p = event.location();
            on_mouse(input, p.x.round() as i32, p.y.round() as i32)
        }),
    };
    if swallow {
        CallbackResult::Drop
    } else {
        CallbackResult::Keep
    }
}

fn mouse_input(kind: CGEventType, event: &CGEvent) -> Option<MouseInput> {
    Some(match kind {
        CGEventType::MouseMoved
        | CGEventType::LeftMouseDragged
        | CGEventType::RightMouseDragged
        | CGEventType::OtherMouseDragged => MouseInput::Move,
        CGEventType::LeftMouseDown => MouseInput::Down(MouseButton::Left),
        CGEventType::LeftMouseUp => MouseInput::Up(MouseButton::Left),
        CGEventType::RightMouseDown => MouseInput::Down(MouseButton::Right),
        CGEventType::RightMouseUp => MouseInput::Up(MouseButton::Right),
        CGEventType::OtherMouseDown => MouseInput::Down(MouseButton::Middle),
        CGEventType::OtherMouseUp => MouseInput::Up(MouseButton::Middle),
        CGEventType::ScrollWheel => {
            // Whole lines; one notch of a wheel is one line.
            let v = event.get_integer_value_field(EventField::SCROLL_WHEEL_EVENT_DELTA_AXIS_1);
            let h = event.get_integer_value_field(EventField::SCROLL_WHEEL_EVENT_DELTA_AXIS_2);
            if v != 0 {
                MouseInput::Wheel {
                    delta: (v * 120) as i32,
                    horizontal: false,
                }
            } else if h != 0 {
                // Axis 2 is positive to the left; ours is positive to the right.
                MouseInput::Wheel {
                    delta: (-h * 120) as i32,
                    horizontal: true,
                }
            } else {
                return None;
            }
        }
        _ => return None,
    })
}

fn key_event(kind: CGEventType, event: &CGEvent) -> bool {
    let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE) as u16;
    let Some(vk) = vk_from_mac(code) else {
        return false;
    };
    let flags = event.get_flags();
    let key = Hotkey {
        vk,
        ctrl: flags.contains(CGEventFlags::CGEventFlagControl),
        shift: flags.contains(CGEventFlags::CGEventFlagShift),
        alt: flags.contains(CGEventFlags::CGEventFlagAlternate),
    };
    on_key(matches!(kind, CGEventType::KeyDown), key)
}
