//! System-wide mouse and keyboard hooks.
//!
//! They run on their own thread and are used for:
//! * global hotkeys (configurable) that work while another window has focus;
//! * "press a key" capture when the user rebinds a hotkey;
//! * recording mouse input;
//! * "pick a point on screen" (the picking click is swallowed).
//!
//! The decisions live here; `win.rs` and `mac.rs` only translate each
//! platform's events into [`on_mouse`] and [`on_key`] calls.

use crate::input::MouseButton;
use crate::keys::{Hotkey, Hotkeys, KeyFilter, KeyOutcome};
use crate::recording::{Action, Event, Recording};
use crate::tray::TrayCommand;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::Instant;

#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod win;

#[cfg(target_os = "macos")]
use mac as imp;
#[cfg(windows)]
use win as imp;

pub use imp::{access_granted, request_access};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickPurpose {
    Point,
    AreaCorner1,
    AreaCorner2,
    /// Move step N of the sequence.
    Step(usize),
    /// Add a new step at the picked spot.
    NewStep,
}

#[derive(Clone, Copy, Debug)]
pub enum HookEvent {
    Hotkey(crate::keys::Action),
    /// The hotkey of profile N was pressed.
    ProfileHotkey(usize),
    /// The user pressed a key while rebinding a hotkey (`None` = cancelled with Esc).
    KeyCaptured(Option<Hotkey>),
    Tray(TrayCommand),
    Picked(PickPurpose, i32, i32),
    PickCancelled,
}

/// A real (not injected) mouse event, in screen coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MouseInput {
    Move,
    Down(MouseButton),
    Up(MouseButton),
    /// `delta` in wheel units: 120 = one notch, positive = up / right.
    Wheel {
        delta: i32,
        horizontal: bool,
    },
}

struct State {
    tx: Mutex<Option<Sender<HookEvent>>>,
    ctx: OnceLock<egui::Context>,
    recording: AtomicBool,
    capture: Mutex<(Instant, Recording)>,
    pick: Mutex<Option<PickPurpose>>,
    swallow_left_up: AtomicBool,
    hotkeys: Mutex<Hotkeys>,
    profile_keys: Mutex<Vec<Option<Hotkey>>>,
    keys: Mutex<KeyFilter>,
}

static STATE: LazyLock<State> = LazyLock::new(|| State {
    tx: Mutex::new(None),
    ctx: OnceLock::new(),
    recording: AtomicBool::new(false),
    capture: Mutex::new((Instant::now(), Recording::default())),
    pick: Mutex::new(None),
    swallow_left_up: AtomicBool::new(false),
    hotkeys: Mutex::new(Hotkeys::default()),
    profile_keys: Mutex::new(Vec::new()),
    keys: Mutex::new(KeyFilter::default()),
});

pub(crate) fn emit(ev: HookEvent) {
    if let Some(tx) = STATE.tx.lock().unwrap().as_ref() {
        let _ = tx.send(ev);
    }
    if let Some(ctx) = STATE.ctx.get() {
        ctx.request_repaint();
    }
}

/// Install the hooks on a background thread. Returns the event receiver.
pub fn start() -> Receiver<HookEvent> {
    let (tx, rx) = channel();
    *STATE.tx.lock().unwrap() = Some(tx);
    std::thread::Builder::new()
        .name("input-hooks".into())
        .spawn(imp::run)
        .expect("failed to start input hook thread");
    rx
}

pub fn set_hotkeys(keys: Hotkeys) {
    *STATE.hotkeys.lock().unwrap() = keys;
}

/// Each profile's own hotkey, by profile index.
pub fn set_profile_hotkeys(keys: Vec<Option<Hotkey>>) {
    *STATE.profile_keys.lock().unwrap() = keys;
}

/// The next key press (with modifiers) is reported as `HookEvent::KeyCaptured`
/// instead of reaching other apps or triggering hotkeys.
pub fn capture_next_key(on: bool) {
    STATE.keys.lock().unwrap().capturing = on;
}

pub fn set_repaint_context(ctx: &egui::Context) {
    let _ = STATE.ctx.set(ctx.clone());
}

pub fn start_recording() {
    *STATE.capture.lock().unwrap() = (Instant::now(), Recording::default());
    STATE.recording.store(true, Ordering::SeqCst);
}

/// (events, clicks) captured so far in the current recording.
pub fn recorded_stats() -> (usize, usize) {
    let cap = STATE.capture.lock().unwrap();
    (cap.1.events.len(), cap.1.clicks())
}

pub fn stop_recording() -> Recording {
    STATE.recording.store(false, Ordering::SeqCst);
    std::mem::take(&mut STATE.capture.lock().unwrap().1)
}

pub fn begin_pick(purpose: PickPurpose) {
    *STATE.pick.lock().unwrap() = Some(purpose);
}

pub fn cancel_pick() {
    *STATE.pick.lock().unwrap() = None;
}

/// A real mouse event. Returns `true` to swallow it.
pub(crate) fn on_mouse(input: MouseInput, x: i32, y: i32) -> bool {
    if input == MouseInput::Down(MouseButton::Left)
        && let Some(purpose) = STATE.pick.lock().unwrap().take()
    {
        STATE.swallow_left_up.store(true, Ordering::SeqCst);
        emit(HookEvent::Picked(purpose, x, y));
        return true;
    }
    if input == MouseInput::Up(MouseButton::Left)
        && STATE.swallow_left_up.swap(false, Ordering::SeqCst)
    {
        return true;
    }

    if STATE.recording.load(Ordering::SeqCst) {
        let action = match input {
            MouseInput::Move => Action::Move { x, y },
            MouseInput::Down(button) => Action::Down { button, x, y },
            MouseInput::Up(button) => Action::Up { button, x, y },
            MouseInput::Wheel { delta, horizontal } => Action::Wheel {
                x,
                y,
                delta,
                horizontal,
            },
        };
        let mut cap = STATE.capture.lock().unwrap();
        let t_ms = cap.0.elapsed().as_millis() as u64;
        cap.1.push(Event { t_ms, action });
    }
    false
}

/// A real key press or release (`key.vk` is a Windows virtual-key code on
/// every platform). Returns `true` to swallow it. The decisions live in
/// [`KeyFilter`]; this only sends the resulting events.
pub(crate) fn on_key(down: bool, key: Hotkey) -> bool {
    let picking = STATE.pick.lock().unwrap().is_some();
    let hotkeys = *STATE.hotkeys.lock().unwrap();
    let profile_keys = STATE.profile_keys.lock().unwrap().clone();
    let outcome = STATE
        .keys
        .lock()
        .unwrap()
        .on_key(down, key, picking, &hotkeys, &profile_keys);
    match outcome {
        KeyOutcome::Hotkey(action) => emit(HookEvent::Hotkey(action)),
        KeyOutcome::Profile(i) => emit(HookEvent::ProfileHotkey(i)),
        KeyOutcome::Captured(key) => emit(HookEvent::KeyCaptured(key)),
        KeyOutcome::PickCancelled => {
            if STATE.pick.lock().unwrap().take().is_some() {
                emit(HookEvent::PickCancelled);
            }
        }
        KeyOutcome::Pass | KeyOutcome::Swallow => {}
    }
    outcome.swallow()
}
