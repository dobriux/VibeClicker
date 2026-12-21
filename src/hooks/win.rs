//! Windows: low-level mouse and keyboard hooks (`WH_MOUSE_LL`, `WH_KEYBOARD_LL`)
//! on a thread with a message loop. The tray icon's window lives here too.

use super::{MouseInput, on_key, on_mouse};
use crate::input::{MAGIC, MouseButton};
use crate::keys::Hotkey;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_INJECTED,
    LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, SetWindowsHookExW, TranslateMessage, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
    WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP,
};

/// Windows needs no permission to hook input or inject it.
pub fn access_granted() -> bool {
    true
}

pub fn request_access() {}

/// Install the hooks and the tray icon, then run the message loop forever.
pub(super) fn run() {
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
}

unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for WH_MOUSE_LL with HC_ACTION, lparam points to an MSLLHOOKSTRUCT.
        let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let injected = info.flags & LLMHF_INJECTED != 0 || info.dwExtraInfo == MAGIC;
        if !injected
            && let Some(input) = mouse_input(wparam.0 as u32, info)
            && on_mouse(input, info.pt.x, info.pt.y)
        {
            return LRESULT(1); // swallow
        }
    }
    // SAFETY: passing the hook arguments through unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn mouse_input(msg: u32, info: &MSLLHOOKSTRUCT) -> Option<MouseInput> {
    Some(match msg {
        WM_MOUSEMOVE => MouseInput::Move,
        WM_LBUTTONDOWN => MouseInput::Down(MouseButton::Left),
        WM_LBUTTONUP => MouseInput::Up(MouseButton::Left),
        WM_RBUTTONDOWN => MouseInput::Down(MouseButton::Right),
        WM_RBUTTONUP => MouseInput::Up(MouseButton::Right),
        WM_MBUTTONDOWN => MouseInput::Down(MouseButton::Middle),
        WM_MBUTTONUP => MouseInput::Up(MouseButton::Middle),
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => MouseInput::Wheel {
            delta: (info.mouseData >> 16) as u16 as i16 as i32,
            horizontal: msg == WM_MOUSEHWHEEL,
        },
        _ => return None,
    })
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for WH_KEYBOARD_LL with HC_ACTION, lparam points to a KBDLLHOOKSTRUCT.
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let msg = wparam.0 as u32;
        let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let is_key = down || msg == WM_KEYUP || msg == WM_SYSKEYUP;
        if (info.flags & LLKHF_INJECTED).0 == 0 && is_key {
            let key = Hotkey {
                vk: info.vkCode as u16,
                ctrl: held(VK_CONTROL),
                shift: held(VK_SHIFT),
                alt: held(VK_MENU),
            };
            if on_key(down, key) {
                return LRESULT(1); // swallow
            }
        }
    }
    // SAFETY: passing the hook arguments through unchanged.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn held(vk: VIRTUAL_KEY) -> bool {
    // SAFETY: plain Win32 call.
    (unsafe { GetAsyncKeyState(vk.0 as i32) } as u16 & 0x8000) != 0
}
