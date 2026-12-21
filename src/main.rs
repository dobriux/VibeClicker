// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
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

use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn main() -> eframe::Result {
    // Use real pixel coordinates everywhere (hooks, SetCursorPos) on scaled displays.
    // SAFETY: plain Win32 call; fails harmlessly if awareness was already set.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };

    let after_update = std::env::args().any(|a| a == single::AFTER_UPDATE_FLAG);
    if !single::claim(after_update) {
        single::show_running_copy();
        return Ok(());
    }

    let hook_events = hooks::start();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(format!("VibeClicker {}", updater::CURRENT_VERSION))
            .with_inner_size([480.0, 780.0])
            .with_min_inner_size([440.0, 620.0])
            .with_icon(egui::IconData {
                rgba: include_bytes!("../assets/icon-64.rgba").to_vec(),
                width: 64,
                height: 64,
            }),
        ..Default::default()
    };
    eframe::run_native(
        "VibeClicker",
        options,
        Box::new(move |cc| Ok(Box::new(app::VibeApp::new(cc, hook_events)))),
    )
}
