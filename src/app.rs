//! The window: Clicker, Recorder and Settings tabs.

use crate::clicker::{self, Interval, Target};
use crate::hooks::{self, HookEvent, Hotkey, PickPurpose};
use crate::input::MouseButton;
use crate::recording::{self, Recording, Repeat};
use crate::settings::{self, Settings};
use crate::updater::{self, UpdateState};
use crate::worker::Job;
use egui::{Color32, DragValue, RichText};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Clicker,
    Recorder,
    Settings,
}

pub struct VibeApp {
    settings: Settings,
    saved_settings: Settings,
    changed_at: Option<Instant>,
    tab: Tab,
    hook_rx: Receiver<HookEvent>,
    clicker: Option<Job>,
    player: Option<Job>,
    /// Some(start time) while recording.
    recording_since: Option<Instant>,
    recording: Recording,
    picking: Option<PickPurpose>,
    status: String,
    update: Arc<Mutex<UpdateState>>,
    ctx: egui::Context,
}

const ACCENT: Color32 = Color32::from_rgb(64, 160, 255);
const DANGER: Color32 = Color32::from_rgb(220, 70, 70);

impl VibeApp {
    pub fn new(cc: &eframe::CreationContext<'_>, hook_rx: Receiver<HookEvent>) -> Self {
        hooks::set_repaint_context(&cc.egui_ctx);
        let settings = Settings::load();
        let recording = settings::last_recording_path()
            .and_then(|p| Recording::load(&p).ok())
            .unwrap_or_default();
        let update = Arc::new(Mutex::new(UpdateState::Idle));
        // Dev builds (`cargo run`) always look older than published releases.
        if settings.check_updates_on_start && !cfg!(debug_assertions) {
            updater::spawn_check(update.clone(), cc.egui_ctx.clone());
        }
        Self {
            saved_settings: settings.clone(),
            settings,
            changed_at: None,
            tab: Tab::Clicker,
            hook_rx,
            clicker: None,
            player: None,
            recording_since: None,
            recording,
            picking: None,
            status: "Ready.".into(),
            update,
            ctx: cc.egui_ctx.clone(),
        }
    }

    fn clicker_running(&self) -> bool {
        self.clicker.as_ref().is_some_and(Job::is_running)
    }

    fn player_running(&self) -> bool {
        self.player.as_ref().is_some_and(Job::is_running)
    }

    fn stop_clicker(&mut self) {
        if let Some(job) = self.clicker.take() {
            self.status = job.stop().unwrap_or_else(|| "Clicker stopped.".into());
        }
    }

    fn stop_player(&mut self) {
        if let Some(job) = self.player.take() {
            self.status = job.stop().unwrap_or_else(|| "Playback stopped.".into());
        }
    }

    fn toggle_clicker(&mut self) {
        if self.clicker.is_some() {
            self.stop_clicker();
            return;
        }
        if self.recording_since.is_some() {
            self.status = "Stop recording first.".into();
            return;
        }
        self.stop_player();
        let cfg = self.settings.clicker.clone();
        self.clicker = Some(Job::spawn(&self.ctx, move |p| clicker::run(&cfg, p)));
        self.status = "Clicking… press F6 to stop.".into();
    }

    fn toggle_recording(&mut self, from_ui_click: bool) {
        if self.recording_since.take().is_some() {
            let rec = hooks::stop_recording().finish(from_ui_click);
            if let Some(path) = settings::last_recording_path() {
                let _ = rec.save(&path);
            }
            self.status = format!(
                "Recorded {} events ({:.1} s).",
                rec.events.len(),
                rec.duration_ms() as f64 / 1000.0
            );
            self.recording = rec;
            return;
        }
        self.stop_clicker();
        self.stop_player();
        hooks::start_recording();
        self.recording_since = Some(Instant::now());
        self.status = "Recording… press F7 to stop.".into();
    }

    fn toggle_playback(&mut self) {
        if self.player.is_some() {
            self.stop_player();
            return;
        }
        if self.recording_since.is_some() {
            self.status = "Stop recording first.".into();
            return;
        }
        if self.recording.events.is_empty() {
            self.status = "Nothing to play yet. Record something first (F7).".into();
            return;
        }
        self.stop_clicker();
        let rec = self.recording.clone();
        let cfg = self.settings.playback.clone();
        self.player = Some(Job::spawn(&self.ctx, move |p| {
            recording::play(&rec, &cfg, p)
        }));
        self.status = "Playing… press F8 to stop.".into();
    }

    fn handle_hook_events(&mut self) {
        while let Ok(ev) = self.hook_rx.try_recv() {
            match ev {
                HookEvent::Hotkey(Hotkey::Clicker) => self.toggle_clicker(),
                HookEvent::Hotkey(Hotkey::Record) => self.toggle_recording(false),
                HookEvent::Hotkey(Hotkey::Play) => self.toggle_playback(),
                HookEvent::PickCancelled => {
                    self.picking = None;
                    self.status = "Pick cancelled.".into();
                }
                HookEvent::Picked(purpose, x, y) => {
                    let c = &mut self.settings.clicker;
                    self.picking = None;
                    match purpose {
                        PickPurpose::Point => {
                            c.point = (x, y);
                            self.status = format!("Picked spot ({x}, {y}).");
                        }
                        PickPurpose::AreaCorner1 => {
                            c.area.x1 = x;
                            c.area.y1 = y;
                            self.begin_pick(PickPurpose::AreaCorner2);
                        }
                        PickPurpose::AreaCorner2 => {
                            c.area.x2 = x;
                            c.area.y2 = y;
                            c.area = c.area.normalized();
                            self.status = "Picked area.".into();
                        }
                    }
                }
            }
        }
    }

    fn begin_pick(&mut self, purpose: PickPurpose) {
        hooks::begin_pick(purpose);
        self.picking = Some(purpose);
        self.status = match purpose {
            PickPurpose::Point => "Click the spot to use… (Esc to cancel)",
            PickPurpose::AreaCorner1 => "Click the first corner of the area… (Esc to cancel)",
            PickPurpose::AreaCorner2 => "Now click the opposite corner… (Esc to cancel)",
        }
        .into();
    }

    /// Collect jobs that finished on their own (limit reached, mouse moved, …).
    fn reap_jobs(&mut self) {
        if self.clicker.as_ref().is_some_and(|j| !j.is_running()) {
            self.stop_clicker();
        }
        if self.player.as_ref().is_some_and(|j| !j.is_running()) {
            self.stop_player();
        }
    }

    fn autosave_settings(&mut self) {
        if self.settings != self.saved_settings {
            let since = *self.changed_at.get_or_insert_with(Instant::now);
            if since.elapsed() > Duration::from_millis(800) {
                self.settings.save();
                self.saved_settings = self.settings.clone();
                self.changed_at = None;
            } else {
                self.ctx.request_repaint_after(Duration::from_millis(900));
            }
        }
    }

    // ---------------------------------------------------------------- UI

    fn update_banner(&mut self, ui: &mut egui::Ui) {
        let state = self.update.lock().unwrap().clone();
        match state {
            UpdateState::Available(release) => {
                egui::Frame::group(ui.style())
                    .fill(ui.visuals().extreme_bg_color)
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!("Version {} is available.", release.version))
                                    .strong(),
                            );
                            if ui.button("Update and restart").clicked() {
                                self.stop_clicker();
                                self.stop_player();
                                updater::spawn_install(
                                    self.update.clone(),
                                    release.clone(),
                                    self.ctx.clone(),
                                );
                            }
                            ui.hyperlink_to("What's new", &release.page_url);
                        });
                    });
                ui.add_space(4.0);
            }
            UpdateState::Installing => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Downloading update… the app will restart.");
                });
                ui.add_space(4.0);
            }
            _ => {}
        }
    }

    fn big_button(ui: &mut egui::Ui, running: bool, start: &str, stop: &str) -> bool {
        let (text, color) = if running {
            (stop, DANGER)
        } else {
            (start, ACCENT)
        };
        ui.add_sized(
            [ui.available_width(), 40.0],
            egui::Button::new(RichText::new(text).size(17.0).color(Color32::WHITE)).fill(color),
        )
        .clicked()
    }

    fn clicker_tab(&mut self, ui: &mut egui::Ui) {
        let running = self.clicker_running();
        let picking = self.picking.is_some();
        let mut pick = None;

        ui.add_enabled_ui(!running && !picking, |ui| {
            let c = &mut self.settings.clicker;

            section(ui, "Click");
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("button")
                    .selected_text(format!("{} button", c.button.label()))
                    .show_ui(ui, |ui| {
                        for b in MouseButton::ALL {
                            ui.selectable_value(&mut c.button, b, format!("{} button", b.label()));
                        }
                    });
                ui.radio_value(&mut c.double_click, false, "Single");
                ui.radio_value(&mut c.double_click, true, "Double");
            });

            section(ui, "How often");
            ui.horizontal(|ui| {
                ui.radio_value(&mut c.interval, Interval::Fixed, "Every");
                ui.add(ms_value(&mut c.fixed_ms));
            });
            ui.horizontal(|ui| {
                ui.radio_value(&mut c.interval, Interval::Random, "Random, between");
                ui.add(ms_value(&mut c.random_min_ms));
                ui.label("and");
                ui.add(ms_value(&mut c.random_max_ms));
            });
            let avg_ms = match c.interval {
                Interval::Fixed => c.fixed_ms as f64,
                Interval::Random => (c.random_min_ms + c.random_max_ms) as f64 / 2.0,
            }
            .max(1.0);
            ui.weak(format!("≈ {:.1} clicks per second", 1000.0 / avg_ms));

            section(ui, "Where");
            ui.radio_value(&mut c.target, Target::Cursor, "Wherever the cursor is");
            ui.horizontal(|ui| {
                ui.radio_value(&mut c.target, Target::Point, "Fixed spot");
                ui.add(DragValue::new(&mut c.point.0).prefix("x "));
                ui.add(DragValue::new(&mut c.point.1).prefix("y "));
                if ui.button("Pick…").clicked() {
                    c.target = Target::Point;
                    pick = Some(PickPurpose::Point);
                }
            });
            ui.horizontal(|ui| {
                ui.radio_value(&mut c.target, Target::Area, "Random spot in area");
                if ui.button("Pick area…").clicked() {
                    c.target = Target::Area;
                    pick = Some(PickPurpose::AreaCorner1);
                }
            });
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                ui.add(DragValue::new(&mut c.area.x1).prefix("x "));
                ui.add(DragValue::new(&mut c.area.y1).prefix("y "));
                ui.label("to");
                ui.add(DragValue::new(&mut c.area.x2).prefix("x "));
                ui.add(DragValue::new(&mut c.area.y2).prefix("y "));
            });
            ui.add_enabled(
                c.target != Target::Cursor,
                egui::Checkbox::new(&mut c.stop_on_mouse_move, "Stop if I move the mouse"),
            );

            section(ui, "How long");
            ui.horizontal(|ui| {
                ui.radio_value(&mut c.limit_enabled, false, "Until stopped");
                ui.radio_value(&mut c.limit_enabled, true, "Stop after");
                ui.add(DragValue::new(&mut c.limit).range(1..=10_000_000));
                ui.label("clicks");
            });
        });

        if let Some(p) = pick {
            self.begin_pick(p);
        }
        if self.picking.is_some() {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.colored_label(ACCENT, "Click anywhere on screen to pick…");
                if ui.button("Cancel").clicked() {
                    hooks::cancel_pick();
                    self.picking = None;
                    self.status = "Pick cancelled.".into();
                }
            });
        }

        ui.add_space(12.0);
        if Self::big_button(ui, running, "Start clicking  (F6)", "Stop  (F6)") {
            self.toggle_clicker();
        }
        if let Some(job) = &self.clicker {
            ui.label(format!("Clicks: {}", job.count()));
        }
    }

    fn recorder_tab(&mut self, ui: &mut egui::Ui) {
        let recording = self.recording_since.is_some();
        let playing = self.player_running();

        section(ui, "Record");
        ui.add_enabled_ui(!playing, |ui| {
            if Self::big_button(ui, recording, "●  Record  (F7)", "■  Stop recording  (F7)") {
                self.toggle_recording(true);
            }
        });
        if let Some(since) = self.recording_since {
            ui.label(
                RichText::new(format!(
                    "Recording… {} events, {:.0} s",
                    hooks::recorded_events(),
                    since.elapsed().as_secs_f64()
                ))
                .color(DANGER),
            );
            ui.weak("Tip: stop with F7 so the stop click isn't part of the recording.");
        } else if self.recording.events.is_empty() {
            ui.weak("Nothing recorded yet. Press Record (or F7), do your clicks, then press F7.");
        } else {
            ui.label(format!(
                "Current recording: {} clicks, {} events, {:.1} s",
                self.recording.clicks(),
                self.recording.events.len(),
                self.recording.duration_ms() as f64 / 1000.0
            ));
        }

        ui.add_enabled_ui(!recording && !playing, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !self.recording.events.is_empty(),
                        egui::Button::new("Save…"),
                    )
                    .clicked()
                {
                    self.save_recording_dialog();
                }
                if ui.button("Load…").clicked() {
                    self.load_recording_dialog();
                }
                if ui
                    .add_enabled(
                        !self.recording.events.is_empty(),
                        egui::Button::new("Clear"),
                    )
                    .clicked()
                {
                    self.recording = Recording::default();
                    if let Some(p) = settings::last_recording_path() {
                        let _ = std::fs::remove_file(p);
                    }
                }
            });
        });

        section(ui, "Play back");
        ui.add_enabled_ui(!playing && !recording, |ui| {
            let p = &mut self.settings.playback;
            ui.horizontal(|ui| {
                ui.label("Speed");
                ui.add(
                    egui::Slider::new(&mut p.speed, 0.25..=4.0)
                        .logarithmic(true)
                        .suffix("×"),
                );
            });
            ui.horizontal(|ui| {
                ui.radio_value(&mut p.repeat, Repeat::Once, "Once");
                ui.radio_value(&mut p.repeat, Repeat::Times, "");
                ui.add(DragValue::new(&mut p.times).range(1..=100_000));
                ui.label("times");
                ui.radio_value(&mut p.repeat, Repeat::Forever, "Loop forever");
            });
            ui.add_enabled_ui(p.repeat != Repeat::Once, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Pause between repeats");
                    ui.add(ms_value(&mut p.loop_delay_ms));
                });
            });
            ui.checkbox(&mut p.stop_on_mouse_move, "Stop if I move the mouse");
        });

        ui.add_space(12.0);
        ui.add_enabled_ui(!recording, |ui| {
            if Self::big_button(ui, playing, "▶  Play  (F8)", "■  Stop  (F8)") {
                self.toggle_playback();
            }
        });
        if let Some(job) = &self.player {
            ui.label(format!("Repeats done: {}", job.count()));
        }
    }

    fn save_recording_dialog(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("VibeClicker recording", &["json"])
            .set_file_name("recording.json")
            .save_file()
        else {
            return;
        };
        self.status = match self.recording.save(&path) {
            Ok(()) => format!("Saved to {}", path.display()),
            Err(e) => format!("Could not save: {e}"),
        };
    }

    fn load_recording_dialog(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("VibeClicker recording", &["json"])
            .pick_file()
        else {
            return;
        };
        match Recording::load(&path) {
            Ok(rec) => {
                if let Some(p) = settings::last_recording_path() {
                    let _ = rec.save(&p);
                }
                self.status = format!("Loaded {} events.", rec.events.len());
                self.recording = rec;
            }
            Err(e) => self.status = format!("Could not load: {e}"),
        }
    }

    fn settings_tab(&mut self, ui: &mut egui::Ui) {
        section(ui, "Updates");
        ui.label(format!("You have version {}.", updater::CURRENT_VERSION));
        ui.checkbox(
            &mut self.settings.check_updates_on_start,
            "Check for updates when the app starts",
        );
        let state = self.update.lock().unwrap().clone();
        ui.horizontal(|ui| {
            let busy = matches!(state, UpdateState::Checking | UpdateState::Installing);
            if ui
                .add_enabled(!busy, egui::Button::new("Check now"))
                .clicked()
            {
                updater::spawn_check(self.update.clone(), self.ctx.clone());
            }
            match &state {
                UpdateState::Idle => {}
                UpdateState::Checking => {
                    ui.spinner();
                    ui.label("Checking…");
                }
                UpdateState::UpToDate => {
                    ui.label("You're up to date.");
                }
                UpdateState::Available(r) => {
                    ui.label(format!("Version {} is available (see top).", r.version));
                }
                UpdateState::Installing => {
                    ui.spinner();
                    ui.label("Installing…");
                }
                UpdateState::Failed(e) => {
                    ui.colored_label(DANGER, format!("Update failed: {e}"));
                }
            }
        });
        ui.hyperlink_to(
            "All releases on GitHub",
            format!("https://github.com/{}/releases", updater::REPO),
        );

        section(ui, "Hotkeys");
        egui::Grid::new("hotkeys").num_columns(2).show(ui, |ui| {
            for (key, what) in [
                ("F6", "Start / stop the clicker"),
                ("F7", "Start / stop recording"),
                ("F8", "Play / stop the recording"),
                ("Esc", "Cancel picking a spot"),
            ] {
                ui.label(RichText::new(key).monospace().strong());
                ui.label(what);
                ui.end_row();
            }
        });
        ui.weak("Hotkeys work even when VibeClicker isn't the active window.");

        if let Some(dir) = settings::data_dir() {
            section(ui, "Data");
            ui.weak(format!("Settings and last recording: {}", dir.display()));
        }
    }
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(title).strong().size(15.0));
    ui.add_space(2.0);
}

fn ms_value(v: &mut u64) -> DragValue<'_> {
    DragValue::new(v)
        .range(1..=3_600_000)
        .speed(1.0)
        .suffix(" ms")
}

impl eframe::App for VibeApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_hook_events();
        self.reap_jobs();
        self.autosave_settings();
        if self.recording_since.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.add_space(4.0);
            ui.label(&self.status);
            ui.weak("F6 clicker  ·  F7 record  ·  F8 play");
            ui.add_space(4.0);
        });

        egui::CentralPanel::default().show(ui, |ui| {
            self.update_banner(ui);
            ui.horizontal(|ui| {
                for (tab, name) in [
                    (Tab::Clicker, "Clicker"),
                    (Tab::Recorder, "Recorder"),
                    (Tab::Settings, "Settings"),
                ] {
                    ui.selectable_value(&mut self.tab, tab, RichText::new(name).size(16.0));
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| match self.tab {
                Tab::Clicker => self.clicker_tab(ui),
                Tab::Recorder => self.recorder_tab(ui),
                Tab::Settings => self.settings_tab(ui),
            });
        });
    }

    fn on_exit(&mut self) {
        self.stop_clicker();
        self.stop_player();
        if self.recording_since.is_some() {
            self.toggle_recording(false);
        }
        self.settings.save();
    }
}
