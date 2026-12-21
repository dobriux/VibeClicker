// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod autostart;
mod breaks;
mod clicker;
mod hooks;
mod input;
mod keys;
mod recording;
mod settings;
mod single;
mod theme;
mod tray;
mod updater;
mod worker;

#[cfg(windows)]
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn main() -> eframe::Result {
    // Use real pixel coordinates everywhere (hooks, SetCursorPos) on scaled displays.
    // SAFETY: plain Win32 call; fails harmlessly if awareness was already set.
    #[cfg(windows)]
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };

    let after_update = std::env::args().any(|a| a == single::AFTER_UPDATE_FLAG);
    if !single::claim(after_update) {
        single::show_running_copy();
        return Ok(());
    }

    let start_hidden = std::env::args().any(|a| a == autostart::TRAY_FLAG);
    autostart::refresh();
    let hook_events = hooks::start();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(format!("VibeClicker {}", updater::CURRENT_VERSION))
            .with_inner_size([480.0, 780.0])
            .with_min_inner_size([440.0, 620.0])
            // Started with Windows: stay in the tray until the user opens it.
            .with_visible(!start_hidden)
            .with_icon(egui::IconData {
                rgba: include_bytes!("../assets/icon-64.rgba").to_vec(),
                width: 64,
                height: 64,
            }),
        ..Default::default()
    };
    // Started in the tray: keep even the first frame (which eframe always
    // shows) off the screen. The window is centred when first opened.
    let options = if start_hidden {
        let mut o = options;
        o.viewport = o.viewport.with_position([-32000.0, -32000.0]);
        o
    } else {
        options
    };
    eframe::run_native(
        "VibeClicker",
        options,
        Box::new(move |cc| Ok(Box::new(app::VibeApp::new(cc, hook_events, start_hidden)))),
    )
}
