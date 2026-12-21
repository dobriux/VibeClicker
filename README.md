# VibeClicker

Auto clicker and mouse recorder for Windows. One small `.exe`, no installer.

## Features

**Clicker** (F6)
- Left, right or middle button; single or double click
- Fixed interval, or a random interval between a min and max (ms)
- Click where the cursor is, at a fixed spot, or at a random spot inside an area
  (use **Pick…** / **Pick area…** and click on the screen)
- Run until stopped, or stop after N clicks
- Stops automatically if you move the mouse (optional)

**Recorder** (F7 to record, F8 to play)
- Records mouse moves, clicks, drags and scrolling with their timing
- Plays back once, N times, or in a loop, at 0.25×–4× speed, with a pause between repeats
- Save / load recordings as `.json`; the last recording is kept between runs
- Stops if you move the mouse (optional); held buttons are always released on stop

**Auto-update**
- Checks GitHub releases on start (can be turned off in Settings)
- One click downloads the new version, verifies its SHA-256, replaces the exe and restarts

## Hotkeys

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

The release exe is `target/release/vibeclicker.exe`.

## Releasing

1. Bump `version` in `Cargo.toml` (e.g. `0.2.0`) and commit.
2. Tag and push:
   ```powershell
   git tag v0.2.0
   git push origin v0.2.0
   ```
3. The **Release** workflow builds the exe and publishes a GitHub release with
   `VibeClicker.exe` and `VibeClicker.exe.sha256`. Running copies of the app
   will offer the update on their next start.

The workflow fails if the tag doesn't match the version in `Cargo.toml`.

## Project layout

| File | What it does |
|------|--------------|
| `src/app.rs` | The window (egui): Clicker, Recorder, Settings tabs |
| `src/clicker.rs` | Auto clicker loop and its settings |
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
