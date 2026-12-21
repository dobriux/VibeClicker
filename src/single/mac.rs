//! macOS: a locked file marks the running copy, and a local socket next to it
//! lets a second copy ask the running one to show its window.
//!
//! (Opening the .app from Finder while it runs only brings it forward; this
//! covers starting the binary directly, at login, or after an update.)

use crate::hooks::{HookEvent, emit};
use crate::tray::TrayCommand;
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Dev builds use their own names so `cargo run` works next to an installed copy.
const NAME: &str = if cfg!(debug_assertions) {
    "instance-dev"
} else {
    "instance"
};

/// How long a restarted copy waits for the old one to exit.
const UPDATE_WAIT: Duration = Duration::from_secs(15);

fn path(ext: &str) -> Option<PathBuf> {
    Some(crate::settings::data_dir()?.join(format!("{NAME}.{ext}")))
}

/// Returns `true` if this is now the only running copy. The claim lasts until
/// the process exits (the system drops the lock then).
pub fn claim(wait_for_previous: bool) -> bool {
    let Some(file) = path("lock").and_then(|p| File::create(p).ok()) else {
        // Can't tell whether another copy runs; better to start than not.
        return true;
    };
    let deadline = Instant::now()
        + if wait_for_previous {
            UPDATE_WAIT
        } else {
            Duration::ZERO
        };
    loop {
        if file.try_lock().is_ok() {
            // Keep the file (and so the lock) open for the life of the process.
            std::mem::forget(file);
            listen();
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Answer "show" requests from later copies.
fn listen() {
    let Some(sock) = path("sock") else {
        return;
    };
    // A socket file left by a copy that crashed would block the bind.
    let _ = std::fs::remove_file(&sock);
    let Ok(listener) = UnixListener::bind(&sock) else {
        return;
    };
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buf = [0u8; 16];
            let n = stream.read(&mut buf).unwrap_or(0);
            if &buf[..n] == b"show" {
                emit(HookEvent::Tray(TrayCommand::Show));
            }
        }
    });
}

/// Ask the running copy to show its window (it may be hidden in the menu bar).
pub fn show_running_copy() {
    if let Some(mut stream) = path("sock").and_then(|p| UnixStream::connect(p).ok()) {
        let _ = stream.write_all(b"show");
    }
}
