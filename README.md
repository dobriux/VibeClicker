# VibeClicker

Auto clicker and mouse recorder for Windows.

## Download

From the [latest release](https://github.com/dobriux/VibeClicker/releases/latest):

- **VibeClicker-Setup.exe** (recommended): installs for your user only (no admin
  rights), adds a Start menu entry and an uninstaller in Windows Settings.
- **VibeClicker.exe**: portable, runs from anywhere, nothing to install.

Both update themselves. Settings and recordings live in `%APPDATA%\\VibeClicker`
and are kept if you uninstall.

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

**Tray and status badge**
- Icon in the notification area: left-click shows the window; right-click for
  start/stop clicking, record, play and quit
- Minimizing hides the window to the tray (optional)
- Start with Windows, hidden in the tray (optional, in Settings → Window)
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
  (installed copies run the new installer silently; portable copies swap the exe)

## Hotkeys

Defaults below. Change them in **Settings → Hotkeys**: click a key, then press the
new key (with Ctrl / Shift / Alt if you like); Esc cancels. Picking a key that is
already used swaps the two.

| Key | Action |
|-----|--------|
| F6  | Start / stop the clicker |
| F7  | Start / stop recording |
| F8  | Play / stop the recording |
| Esc | Cancel picking a spot |

Hotkeys work even when VibeClicker is not the focused window.

## Building

Requires Rust (stable, MSVC toolchain) on Windows.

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

## Releasing

Every push to `main` publishes a release automatically, with release notes
built from the commit messages since the previous release (pushes that only change
Markdown files are skipped). The **Release** workflow checks formatting, runs
clippy and the tests, builds the exe and the installer, and publishes a GitHub
release with `VibeClicker-Setup.exe`, `VibeClicker.exe` and their `.sha256`
files. Running copies of the app
offer the update on their next start.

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
| `src/hooks.rs` | Global mouse/keyboard hooks: hotkeys, recording, picking |
| `src/input.rs` | Sends mouse input through Win32 `SendInput` |
| `src/updater.rs` | Checks GitHub releases and replaces the exe |
| `src/settings.rs` | Settings saved in `%APPDATA%\VibeClicker` |
| `src/worker.rs` | Background job helper |

## Notes

- The exe is not code-signed, so Windows SmartScreen may warn the first time you run it
  ("More info" → "Run anyway").
- Some games and apps running as administrator ignore input from non-admin programs.
  Run VibeClicker as administrator for those.
