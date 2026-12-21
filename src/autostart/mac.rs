//! macOS, "Open at login": a LaunchAgent in ~/Library/LaunchAgents that starts
//! the app hidden in the menu bar when the user logs in. The file itself is
//! the setting, so it stays right if the user removes it elsewhere.

use super::TRAY_FLAG;
use std::path::PathBuf;

/// Dev builds use their own label so they never replace an installed copy's agent.
const LABEL: &str = if cfg!(debug_assertions) {
    "io.github.dobriux.vibeclicker.dev"
} else {
    "io.github.dobriux.vibeclicker"
};

fn plist_path() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("HOME")?)
            .join("Library/LaunchAgents")
            .join(format!("{LABEL}.plist")),
    )
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The LaunchAgent this copy of the app should have.
fn plist() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{}</string>
        <string>{TRAY_FLAG}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>ProcessType</key>
    <string>Interactive</string>
</dict>
</plist>
"#,
        xml_escape(&exe.to_string_lossy())
    ))
}

fn registered() -> Option<String> {
    std::fs::read_to_string(plist_path()?).ok()
}

pub fn is_enabled() -> bool {
    registered().is_some()
}

/// Turn opening at login on or off.
pub fn set(enabled: bool) -> Result<(), String> {
    let path = plist_path().ok_or("Could not find your home folder")?;
    if enabled {
        let content = plist().ok_or("Could not find the app's location")?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, content).map_err(|e| e.to_string())
    } else {
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}

/// If opening at login is on but points at another copy (the app was moved),
/// point it at this one.
pub fn refresh() {
    if let (Some(current), Some(wanted)) = (registered(), plist())
        && current != wanted
    {
        let _ = set(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plist_starts_this_exe_in_the_menu_bar() {
        let p = plist().unwrap();
        let exe = std::env::current_exe().unwrap();
        assert!(p.contains(&format!(
            "<string>{}</string>",
            xml_escape(&exe.to_string_lossy())
        )));
        assert!(p.contains(&format!("<string>{TRAY_FLAG}</string>")));
        assert!(p.contains("<key>RunAtLoad</key>\n    <true/>"));
        assert_eq!(xml_escape("a&b<c>"), "a&amp;b&lt;c&gt;");
    }
}
