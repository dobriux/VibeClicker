# VibeClicker

Auto clicker and mouse recorder for Windows and macOS.

## Download

From the [latest release](https://github.com/dobriux/VibeClicker/releases/latest):

### Windows

- **VibeClicker-Setup.exe** (recommended): installs for your user only (no admin
  rights), adds a Start menu entry and an uninstaller in Windows Settings.
- **VibeClicker.exe**: portable, runs from anywhere, nothing to install.

Both update themselves. Settings and recordings live in `%APPDATA%\\VibeClicker`
and are kept if you uninstall.

### macOS (11 Big Sur or later, Apple Silicon and Intel)

1. Download **VibeClicker-macOS.dmg**, open it and drag **VibeClicker** into
   **Applications**.
2. The app isn't signed with an Apple Developer ID yet, so the first time macOS
   says it can't be opened or verified. Open **System Settings → Privacy &
   Security**, scroll down and click **Open Anyway** next to VibeClicker. (Or run
   `xattr -dr com.apple.quarantine /Applications/VibeClicker.app` in Terminal.)
3. VibeClicker asks for **Accessibility** access, which macOS requires before any
   app can click for you or see global hotkeys. Click **Open Accessibility
   settings** in the app and turn VibeClicker on. Hotkeys start working right away.

It updates itself like the Windows version. After an update macOS may ask for
Accessibility access again (until the app is signed, macOS ties the permission
to the exact build). Settings and recordings live in
`~/Library/Application Support/VibeClicker`.

On most Mac keyboards F6–F8 control the screen and media by default: hold **Fn**
with them, turn on **System Settings → Keyboard → "Use F1, F2, etc. keys as
standard function keys"**, or pick other hotkeys in **Settings → Hotkeys**.

## Features

**Clicker** (F6)
- Left, right or middle button; single click, double click, or **hold** (press and
  keep the button down until stopped)
- Fixed interval, or a random interval between a min and max (ms)
- Click where the cursor is, at a fixed spot, at a random spot inside an area, or
  run a **sequence** (use **Pick** and click on the screen to set a spot)
- **Sequence:** a list of steps clicked in order, then repeated. Each step has
  its own spot, button, single/double click and wait. Add, re-pick, reorder or
  remove steps; stop after N rounds or run until stopped
- **Profiles:** save named Clicker setups ("Spam click", "Reward farm", …) and
  switch between them from the top of the Clicker tab. New, duplicate, rename
  and delete; changes save into the selected profile automatically. F6 runs the
  selected profile, and each profile can have its own hotkey (e.g. Ctrl+1) that
  starts it from any window (press it again, or F6, to stop)
- Run until stopped, stop after N clicks (or N rounds of a sequence), and/or
  stop after N minutes
- Stops automatically if you move the mouse (optional)

**Humanize** (optional, on the Clicker tab)
- Hold each click for a random time (e.g. 40–90 ms) instead of an instant tap
- Land each click at a random spot within N px of the fixed spot (or of each
  sequence step)
- Make each sequence wait up to ±N% longer or shorter, at random
- Take random breaks: every N–M minutes, stop for X–Y seconds, then carry on
  (any click mode; Hold lets go of the button during the break). The status
  shows "On a break · back in 0:42"
- Combine with the random interval for clicks that look less robotic

**Tray / menu bar and status badge**
- Icon in the notification area (Windows: left-click shows the window,
  right-click for the menu) or the menu bar (macOS: click for the menu) with
  show, start/stop clicking, record, play and quit
- Minimizing hides the window to the tray / menu bar (optional)
- Start with Windows / open at login on macOS, hidden in the tray or menu bar
  (optional, in Settings → Window)
- While running in the background, a small always-on-top badge shows what is
  going on and which key stops it (optional; it ignores the mouse)

**Recorder** (F7 to record, F8 to play)
- Records the full mouse path (moves), clicks, drags and scrolling with their
  timing, and replays them the same way
- Plays back once, N times, or in a loop, at 0.25×–4× speed, with a pause between repeats
- Humanized playback (optional): each repeat plays up to ±N% quicker or slower
  with its pauses varied on their own, and each click or drag lands a few px
  off the recorded spot (drags keep their shape; the path in between glides)
- Random breaks during playback too, only ever between clicks and drags
- Save / load recordings as `.json`; the last recording is kept between runs
- Stops if you move the mouse (optional); held buttons are always released on stop

**Auto-update**
- Checks GitHub releases on start (can be turned off in Settings)
- Shows what's new in the update before you install it
- One click downloads the new version, verifies its SHA-256 and restarts into it
  (installed copies run the new installer silently; portable copies swap the exe;
  on macOS the whole VibeClicker.app is swapped)

## Hotkeys

Defaults below. Change them in **Settings → Hotkeys**: click a key, then press the
new key (with Ctrl / Shift / Alt, called Option on a Mac, if you like); Esc
cancels. Picking a key that is already used swaps the two.

| Key | Action |
|-----|--------|
| F6  | Start / stop the clicker |
| F7  | Start / stop recording |
| F8  | Play / stop the recording |
| Esc | Cancel picking a spot |

Hotkeys work even when VibeClicker is not the focused window.

## Building

Requires Rust (stable): the MSVC toolchain on Windows, or the Xcode command line
tools on macOS.

```powershell
cargo run            # debug build with a console window for logs
cargo build --release
cargo test
```

The release exe is `target/release/vibeclicker.exe`. The installer script is
`installer/vibeclicker.iss` ([Inno Setup 6](https://jrsoftware.org/isinfo.php)):

```powershell
ISCC.exe /DAppVersion=0.1.0 installer\vibeclicker.iss   # writes dist\VibeClicker-Setup.exe
```

On a Mac, build the app, the disk image and the update zip (one app for both
Apple Silicon and Intel) with:

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
tools/macos-bundle.sh 0.1.0   # writes dist/VibeClicker-macOS.dmg and .zip
```

## Releasing

Every push to `main` publishes a release automatically, with release notes
built from the commit messages since the previous release (pushes that only change
Markdown files are skipped). The **Release** workflow checks formatting, runs
clippy and the tests on Windows and on macOS, builds the exe, the installer and
the Mac app, and publishes one GitHub release with `VibeClicker-Setup.exe`,
`VibeClicker.exe`, `VibeClicker-macOS.dmg`, `VibeClicker-macOS.zip` and their
`.sha256` files. Running copies of the app offer the update on their next start.

Versions are `MAJOR.MINOR` from `Cargo.toml` plus the workflow run number, so
they always go up: `0.1.1`, `0.1.2`, … To start a new line (e.g. `0.2.x` or
`1.0.x`), change `MAJOR.MINOR` in `Cargo.toml`. The patch number there is ignored.

Branches other than `main` and pull requests run the **CI** workflow (same
checks, no release). A release can also be started by hand from the Actions tab.

## Project layout

| File | What it does |
|------|--------------|
| `src/app.rs` | The window (egui): Clicker, Recorder, Settings tabs |
| `src/clicker.rs` | Auto clicker loop and its settings |
| `src/breaks.rs` | Random breaks for the clicker and playback |
| `src/recording.rs` | Recording format, clean-up and playback |
| `src/hooks/` | Global mouse/keyboard hooks: hotkeys, recording, picking |
| `src/input/` | Sends mouse input (`SendInput` on Windows, Core Graphics on macOS) |
| `src/tray/` | Tray icon (Windows) / menu bar icon (macOS) and its menu |
| `src/single/` | Keeps one copy running; a second launch shows the first |
| `src/autostart/` | Start with Windows / open at login |
| `src/keys.rs` | Hotkeys and key names (Mac key codes map onto Windows ones) |
| `src/updater.rs` | Checks GitHub releases and replaces the exe or the .app |
| `src/settings.rs` | Settings in `%APPDATA%\VibeClicker` or `~/Library/Application Support/VibeClicker` |
| `src/worker.rs` | Background job helper |
| `tools/macos-bundle.sh` | Builds and packages the Mac app |

Each platform folder holds a `mod.rs` with the shared part, plus `win.rs` and
`mac.rs`.

## Notes

- The exe is not code-signed, so Windows SmartScreen may warn the first time you run it
  ("More info" → "Run anyway"). The Mac app is signed ad hoc only, so macOS asks
  you to confirm it the first time (see Download above).
- Some games and apps running as administrator ignore input from non-admin programs.
  Run VibeClicker as administrator for those.
