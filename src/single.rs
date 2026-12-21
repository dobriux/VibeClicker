//! Only one copy of VibeClicker runs at a time. Two copies would both react to
//! the global hotkeys (one F6 press starting one clicker and stopping the
//! other) and show two tray icons. A second launch instead asks the running
//! copy to show its window, then exits.

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, WAIT_ABANDONED, WAIT_OBJECT_0,
};
use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, FindWindowW, PostMessageW,
};
use windows::core::{PCWSTR, w};

/// Per user session. Dev builds use their own name so `cargo run` works next
/// to an installed copy.
const MUTEX_NAME: PCWSTR = if cfg!(debug_assertions) {
    w!("Local\\VibeClicker-dev-single-instance")
} else {
    w!("Local\\VibeClicker-single-instance")
};

/// Command-line flag the updater passes when it restarts the app: the old
/// copy is still exiting, so wait for it instead of handing over to it.
pub const AFTER_UPDATE_FLAG: &str = "--after-update";

/// How long a restarted copy waits for the old one to exit.
const UPDATE_WAIT_MS: u32 = 15_000;

/// Returns `true` if this is now the only running copy. The claim lasts until
/// the process exits.
pub fn claim(wait_for_previous: bool) -> bool {
    // SAFETY: plain Win32 calls; the handle is intentionally kept open for the
    // life of the process (Windows releases it on exit).
    unsafe {
        let Ok(mutex) = CreateMutexW(None, true, MUTEX_NAME) else {
            // Can't tell whether another copy runs; better to start than not.
            return true;
        };
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return true;
        }
        if wait_for_previous {
            let r = WaitForSingleObject(mutex, UPDATE_WAIT_MS);
            if r == WAIT_OBJECT_0 || r == WAIT_ABANDONED {
                return true;
            }
        }
        let _ = CloseHandle(mutex);
        false
    }
}

/// Ask the running copy to show its window (it may be hidden in the tray).
pub fn show_running_copy() {
    // SAFETY: plain Win32 calls. The message goes to our own tray window class.
    unsafe {
        let Ok(hwnd) = FindWindowW(crate::tray::CLASS_NAME, crate::tray::WINDOW_TITLE) else {
            return; // still starting up, or already gone
        };
        // We were just launched by the user, so we may hand the right to take
        // the foreground over to the running copy.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let _ = PostMessageW(
            Some(hwnd),
            crate::tray::WM_SHOW_REQUEST,
            Default::default(),
            Default::default(),
        );
    }
}
