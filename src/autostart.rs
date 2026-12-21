//! "Start with Windows": a value under the per-user Run key that launches the
//! app hidden in the tray at sign-in. The registry value itself is the
//! setting, so it stays right even if the user removes it elsewhere (for
//! example in Task Manager's Startup apps).

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{PCWSTR, w};

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

/// Dev builds use their own name so they never replace an installed copy's entry.
const VALUE_NAME: PCWSTR = if cfg!(debug_assertions) {
    w!("VibeClicker (dev)")
} else {
    w!("VibeClicker")
};

/// Command-line flag: start hidden in the tray.
pub const TRAY_FLAG: &str = "--tray";

/// The command the Run key should hold for this copy of the app.
fn command() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" {TRAY_FLAG}", exe.display()))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The command currently registered, if any.
fn registered() -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut len = std::mem::size_of_val(&buf) as u32;
    // SAFETY: `buf` and `len` describe a valid, writable buffer.
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            VALUE_NAME,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut len),
        )
    };
    if err != ERROR_SUCCESS {
        return None;
    }
    let chars = (len as usize / 2).saturating_sub(1); // drop the terminating NUL
    Some(String::from_utf16_lossy(&buf[..chars.min(buf.len())]))
}

pub fn is_enabled() -> bool {
    registered().is_some()
}

/// Turn starting with Windows on or off.
pub fn set(enabled: bool) -> Result<(), String> {
    // SAFETY: plain registry calls with valid, NUL-terminated strings.
    let err = unsafe {
        if enabled {
            let cmd = wide(&command().ok_or("Could not find the app's location")?);
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN_KEY,
                VALUE_NAME,
                REG_SZ.0,
                Some(cmd.as_ptr().cast()),
                (cmd.len() * 2) as u32,
            )
        } else {
            let err = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, VALUE_NAME);
            // Already gone is fine.
            if err.0 == 2 { ERROR_SUCCESS } else { err }
        }
    };
    if err == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("Windows error {}", err.0))
    }
}

/// If starting with Windows is on but points at another location (the
/// portable exe was moved), point it at this copy.
pub fn refresh() {
    if let (Some(current), Some(wanted)) = (registered(), command())
        && current != wanted
    {
        let _ = set(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_quotes_path_and_adds_tray_flag() {
        let cmd = command().unwrap();
        assert!(cmd.starts_with('"'));
        assert!(cmd.ends_with(&format!("\" {TRAY_FLAG}")));
    }

    /// Writes to the real per-user Run key (as "VibeClicker (dev)") and puts it
    /// back as it was. Run by hand: `cargo test -- --ignored autostart`.
    #[test]
    #[ignore = "changes the real Run registry key"]
    fn set_and_clear_round_trip() {
        let was = registered();
        set(true).unwrap();
        assert!(is_enabled());
        assert_eq!(registered(), command());
        set(false).unwrap();
        assert!(!is_enabled());
        set(false).unwrap(); // removing twice is fine
        if was.is_some() {
            set(true).unwrap();
        }
    }
}
