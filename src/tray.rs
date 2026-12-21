//! Notification-area (tray) icon with a right-click menu.
//!
//! Lives on the input-hook thread, which already runs a Win32 message loop:
//! a hidden window receives the tray callbacks and menu commands and forwards
//! them to the UI as `HookEvent::Tray`.

use crate::hooks::{HookEvent, emit};
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, GetCursorPos,
    GetSystemMetrics, HICON, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, LoadIconW, LoadImageW,
    MF_SEPARATOR, MF_STRING, PostMessageW, RegisterClassExW, RegisterWindowMessageW, SM_CXSMICON,
    SM_CYSMICON, SetForegroundWindow, TPM_BOTTOMALIGN, TPM_RIGHTBUTTON, TrackPopupMenu,
    WINDOW_EX_STYLE, WM_APP, WM_COMMAND, WM_CONTEXTMENU, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL,
    WM_RBUTTONUP, WNDCLASSEXW, WS_OVERLAPPED,
};
use windows::core::{HSTRING, PCWSTR, w};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayCommand {
    Show,
    ToggleClicker,
    ToggleRecord,
    TogglePlay,
    Quit,
}

const WM_TRAY: u32 = WM_APP + 1;
/// Sent by a second copy of the app (see `single.rs`): show the window.
pub const WM_SHOW_REQUEST: u32 = WM_APP + 2;

/// The hidden window is how a second copy finds this one; dev builds use their
/// own name so they never talk to an installed copy.
pub const CLASS_NAME: PCWSTR = if cfg!(debug_assertions) {
    w!("VibeClickerTrayDev")
} else {
    w!("VibeClickerTray")
};
pub const WINDOW_TITLE: PCWSTR = w!("VibeClicker tray");
const ID_SHOW: usize = 1;
const ID_CLICKER: usize = 2;
const ID_RECORD: usize = 3;
const ID_PLAY: usize = 4;
const ID_QUIT: usize = 5;

static HWND_RAW: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
/// Menu labels for clicker / record / play, kept current by the UI.
static MENU_LABELS: Mutex<[String; 3]> = Mutex::new([String::new(), String::new(), String::new()]);
static TOOLTIP: Mutex<String> = Mutex::new(String::new());

fn hwnd() -> Option<HWND> {
    match HWND_RAW.load(Ordering::SeqCst) {
        0 => None,
        h => Some(HWND(h as *mut _)),
    }
}

/// Create the hidden window and the tray icon. Call on a thread with a message loop.
pub fn create() {
    // SAFETY: standard window-class registration and window creation on this thread.
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return;
        };
        let class = CLASS_NAME;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: module.into(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            WINDOW_TITLE,
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module.into()),
            None,
        ) else {
            return;
        };
        HWND_RAW.store(hwnd.0 as isize, Ordering::SeqCst);
        TASKBAR_CREATED.store(
            RegisterWindowMessageW(w!("TaskbarCreated")),
            Ordering::SeqCst,
        );
    }
    add_icon();
}

fn load_icon() -> HICON {
    // SAFETY: loads the exe's own icon resource (id 1, embedded by build.rs).
    unsafe {
        let module = GetModuleHandleW(None).ok();
        // MAKEINTRESOURCE(1): an integer resource id passed as a pointer, by design.
        #[allow(clippy::manual_dangling_ptr)]
        let icon = LoadImageW(
            module.map(Into::into),
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR,
        );
        match icon {
            Ok(h) => HICON(h.0),
            Err(_) => LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
        }
    }
}

fn data(flags: windows::Win32::UI::Shell::NOTIFY_ICON_DATA_FLAGS) -> Option<NOTIFYICONDATAW> {
    let hwnd = hwnd()?;
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: flags | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        ..Default::default()
    };
    let tip = TOOLTIP.lock().unwrap();
    let tip = if tip.is_empty() {
        "VibeClicker"
    } else {
        tip.as_str()
    };
    for (dst, src) in nid.szTip.iter_mut().zip(tip.encode_utf16().take(127)) {
        *dst = src;
    }
    Some(nid)
}

fn add_icon() {
    if let Some(mut nid) = data(NIF_ICON | NIF_MESSAGE) {
        nid.hIcon = load_icon();
        // SAFETY: `nid` is fully initialised.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        }
    }
}

/// Update the hover text, e.g. "VibeClicker — Clicking".
pub fn set_tooltip(text: &str) {
    {
        let mut tip = TOOLTIP.lock().unwrap();
        if *tip == text {
            return;
        }
        *tip = text.to_owned();
    }
    if let Some(nid) = data(Default::default()) {
        // SAFETY: `nid` is fully initialised.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }
}

/// Set the labels of the clicker / record / play menu items.
pub fn set_menu_labels(labels: [String; 3]) {
    *MENU_LABELS.lock().unwrap() = labels;
}

/// Remove the icon (call on exit, or it lingers until hovered).
pub fn remove() {
    if let Some(nid) = data(Default::default()) {
        // SAFETY: `nid` is fully initialised.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }
}

fn show_menu(hwnd: HWND) {
    let labels = MENU_LABELS.lock().unwrap().clone();
    // SAFETY: standard popup-menu sequence on the window's own thread.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let _ = AppendMenuW(menu, MF_STRING, ID_SHOW, w!("Show VibeClicker"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        for (id, label) in [ID_CLICKER, ID_RECORD, ID_PLAY].into_iter().zip(labels) {
            if !label.is_empty() {
                let _ = AppendMenuW(menu, MF_STRING, id, &HSTRING::from(label));
            }
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, ID_QUIT, w!("Quit"));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        // Needed so the menu closes when clicking elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_SHOW_REQUEST {
        emit(HookEvent::Tray(TrayCommand::Show));
        return LRESULT(0);
    }
    if msg == WM_TRAY {
        match lparam.0 as u32 {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK => emit(HookEvent::Tray(TrayCommand::Show)),
            WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
            _ => {}
        }
        return LRESULT(0);
    }
    if msg == WM_COMMAND {
        let cmd = match wparam.0 & 0xFFFF {
            ID_SHOW => Some(TrayCommand::Show),
            ID_CLICKER => Some(TrayCommand::ToggleClicker),
            ID_RECORD => Some(TrayCommand::ToggleRecord),
            ID_PLAY => Some(TrayCommand::TogglePlay),
            ID_QUIT => Some(TrayCommand::Quit),
            _ => None,
        };
        if let Some(cmd) = cmd {
            emit(HookEvent::Tray(cmd));
        }
        return LRESULT(0);
    }
    let taskbar_created = TASKBAR_CREATED.load(Ordering::SeqCst);
    if taskbar_created != 0 && msg == taskbar_created {
        // Explorer restarted: put the icon back.
        add_icon();
        return LRESULT(0);
    }
    // SAFETY: default handling for everything else.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
