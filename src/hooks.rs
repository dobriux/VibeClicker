//! System-wide low-level mouse and keyboard hooks.
//!
//! They run on their own thread with a message loop and are used for:
//! * global hotkeys (configurable) that work while another window has focus;
//! * "press a key" capture when the user rebinds a hotkey;
//! * recording mouse input;
//! * "pick a point on screen" (the picking click is swallowed).

use crate::input::{MAGIC, MouseButton};
use crate::keys::{Hotkey, Hotkeys, KeyFilter, KeyOutcome};
use crate::recording::{Action, Event, Recording};
use crate::tray::TrayCommand;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::Instant;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_INJECTED,
    LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, SetWindowsHookExW, TranslateMessage, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
    WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP,
};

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
    hotkeys: Mutex::new(Hotkeys {
        clicker: Hotkey::plain(crate::keys::VK_F6),
        record: Hotkey::plain(crate::keys::VK_F7),
        play: Hotkey::plain(crate::keys::VK_F8),
    }),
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
        .spawn(|| {
            // SAFETY: standard Win32 hook installation + message loop on this thread.
            unsafe {
                let module = GetModuleHandleW(None).ok().map(|m| m.into());
                let _mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), module, 0);
                let _kbd = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), module, 0);
                crate::tray::create();
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        })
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

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for WH_MOUSE_LL with HC_ACTION, lparam points to an MSLLHOOKSTRUCT.
        let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let injected = info.flags & LLMHF_INJECTED != 0 || info.dwExtraInfo == MAGIC;
        if !injected && on_mouse(wparam.0 as u32, info) {
            return LRESULT(1); // swallow
        }
    }
    // SAFETY: passing the hook arguments through unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Returns `true` to swallow the event.
fn on_mouse(msg: u32, info: &MSLLHOOKSTRUCT) -> bool {
    let (x, y) = (info.pt.x, info.pt.y);

    if msg == WM_LBUTTONDOWN
        && let Some(purpose) = STATE.pick.lock().unwrap().take()
    {
        STATE.swallow_left_up.store(true, Ordering::SeqCst);
        emit(HookEvent::Picked(purpose, x, y));
        return true;
    }
    if msg == WM_LBUTTONUP && STATE.swallow_left_up.swap(false, Ordering::SeqCst) {
        return true;
    }

    if STATE.recording.load(Ordering::SeqCst) {
        let wheel_delta = (info.mouseData >> 16) as u16 as i16 as i32;
        let action = match msg {
            WM_MOUSEMOVE => Some(Action::Move { x, y }),
            WM_LBUTTONDOWN => Some(down(MouseButton::Left, x, y)),
            WM_LBUTTONUP => Some(up(MouseButton::Left, x, y)),
            WM_RBUTTONDOWN => Some(down(MouseButton::Right, x, y)),
            WM_RBUTTONUP => Some(up(MouseButton::Right, x, y)),
            WM_MBUTTONDOWN => Some(down(MouseButton::Middle, x, y)),
            WM_MBUTTONUP => Some(up(MouseButton::Middle, x, y)),
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => Some(Action::Wheel {
                x,
                y,
                delta: wheel_delta,
                horizontal: msg == WM_MOUSEHWHEEL,
            }),
            _ => None,
        };
        if let Some(action) = action {
            let mut cap = STATE.capture.lock().unwrap();
            let t_ms = cap.0.elapsed().as_millis() as u64;
            cap.1.push(Event { t_ms, action });
        }
    }
    false
}

fn down(button: MouseButton, x: i32, y: i32) -> Action {
    Action::Down { button, x, y }
}

fn up(button: MouseButton, x: i32, y: i32) -> Action {
    Action::Up { button, x, y }
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for WH_KEYBOARD_LL with HC_ACTION, lparam points to a KBDLLHOOKSTRUCT.
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if (info.flags & LLKHF_INJECTED).0 == 0 && on_key(wparam.0 as u32, info.vkCode as u16) {
            return LRESULT(1); // swallow
        }
    }
    // SAFETY: passing the hook arguments through unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn held(vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) -> bool {
    // SAFETY: plain Win32 call.
    (unsafe { GetAsyncKeyState(vk.0 as i32) } as u16 & 0x8000) != 0
}

/// Returns `true` to swallow the key event. The decisions live in
/// [`KeyFilter`]; this only gathers the Win32 state and sends events.
fn on_key(msg: u32, vk: u16) -> bool {
    let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
    if !down && msg != WM_KEYUP && msg != WM_SYSKEYUP {
        return false;
    }
    let key = Hotkey {
        vk,
        ctrl: held(VK_CONTROL),
        shift: held(VK_SHIFT),
        alt: held(VK_MENU),
    };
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
