//! System-wide low-level mouse and keyboard hooks.
//!
//! They run on their own thread with a message loop and are used for:
//! * global hotkeys (F6/F7/F8) that work while another window has focus;
//! * recording mouse input;
//! * "pick a point on screen" (the picking click is swallowed).

use crate::input::{MAGIC, MouseButton};
use crate::recording::{Action, Event, Recording};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::Instant;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_F6, VK_F7, VK_F8};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_INJECTED,
    LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, SetWindowsHookExW, TranslateMessage, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
    WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hotkey {
    /// F6: start/stop the clicker.
    Clicker,
    /// F7: start/stop recording.
    Record,
    /// F8: start/stop playback.
    Play,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickPurpose {
    Point,
    AreaCorner1,
    AreaCorner2,
}

#[derive(Clone, Copy, Debug)]
pub enum HookEvent {
    Hotkey(Hotkey),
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
    /// Bit per hotkey that is currently held down (ignores key auto-repeat).
    keys_down: AtomicU8,
}

static STATE: LazyLock<State> = LazyLock::new(|| State {
    tx: Mutex::new(None),
    ctx: OnceLock::new(),
    recording: AtomicBool::new(false),
    capture: Mutex::new((Instant::now(), Recording::default())),
    pick: Mutex::new(None),
    swallow_left_up: AtomicBool::new(false),
    keys_down: AtomicU8::new(0),
});

fn emit(ev: HookEvent) {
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
        if (info.flags & LLKHF_INJECTED).0 == 0 {
            on_key(wparam.0 as u32, info.vkCode);
        }
    }
    // SAFETY: passing the hook arguments through unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn on_key(msg: u32, vk: u32) {
    let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
    let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

    if vk == VK_ESCAPE.0 as u32 && is_down && STATE.pick.lock().unwrap().take().is_some() {
        emit(HookEvent::PickCancelled);
        return;
    }

    let (bit, hotkey) = match vk {
        v if v == VK_F6.0 as u32 => (1u8, Hotkey::Clicker),
        v if v == VK_F7.0 as u32 => (2u8, Hotkey::Record),
        v if v == VK_F8.0 as u32 => (4u8, Hotkey::Play),
        _ => return,
    };
    if is_down {
        let prev = STATE.keys_down.fetch_or(bit, Ordering::SeqCst);
        if prev & bit == 0 {
            emit(HookEvent::Hotkey(hotkey));
        }
    } else if is_up {
        STATE.keys_down.fetch_and(!bit, Ordering::SeqCst);
    }
}
