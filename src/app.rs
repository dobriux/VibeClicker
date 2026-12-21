//! The window: Clicker, Recorder and Settings tabs.

use crate::clicker::{self, Interval, Target};
use crate::hooks::{self, HookEvent, Hotkey, PickPurpose};
use crate::input::MouseButton;
use crate::recording::{self, Recording, Repeat};
use crate::settings::{self, Settings};
use crate::theme::{self as t, BigLook, Icon};
use crate::updater::{self, UpdateState};
use crate::worker::Job;
use egui::{Align, Frame, Layout, Margin, RichText, Ui, vec2};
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
    recording_name: String,
    picking: Option<PickPurpose>,
    status: String,
    update: Arc<Mutex<UpdateState>>,
    last_check: Option<Instant>,
    ctx: egui::Context,
}

/// Width of the row labels in the Playback card.
const ROW_LABEL_W: f32 = 64.0;

impl VibeApp {
    pub fn new(cc: &eframe::CreationContext<'_>, hook_rx: Receiver<HookEvent>) -> Self {
        t::install(&cc.egui_ctx);
        hooks::set_repaint_context(&cc.egui_ctx);
        let settings = Settings::load();
        let recording = settings::last_recording_path()
            .and_then(|p| Recording::load(&p).ok())
            .unwrap_or_default();
        let update = Arc::new(Mutex::new(UpdateState::Idle));
        let mut last_check = None;
        // Dev builds (`cargo run`) always look older than published releases.
        if settings.check_updates_on_start && !cfg!(debug_assertions) {
            updater::spawn_check(update.clone(), cc.egui_ctx.clone());
            last_check = Some(Instant::now());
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
            recording_name: "Last recording".into(),
            recording,
            picking: None,
            status: "Ready".into(),
            update,
            last_check,
            ctx: cc.egui_ctx.clone(),
        }
    }

    // ------------------------------------------------------------ actions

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
        self.status = "Clicking… press F6 to stop".into();
    }

    fn toggle_recording(&mut self, from_ui_click: bool) {
        if self.recording_since.take().is_some() {
            let rec = hooks::stop_recording().finish(from_ui_click);
            if let Some(path) = settings::last_recording_path() {
                let _ = rec.save(&path);
            }
            self.status = format!(
                "Recorded {} events ({:.1} s)",
                rec.events.len(),
                rec.duration_ms() as f64 / 1000.0
            );
            self.recording = rec;
            self.recording_name = "New recording (not saved)".into();
            return;
        }
        self.stop_clicker();
        self.stop_player();
        hooks::start_recording();
        self.recording_since = Some(Instant::now());
        self.status = "Press F7 to stop — the stop key isn't recorded".into();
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
        self.status = "Playing… press F8 to stop".into();
    }

    fn handle_hook_events(&mut self) {
        while let Ok(ev) = self.hook_rx.try_recv() {
            match ev {
                HookEvent::Hotkey(Hotkey::Clicker) => self.toggle_clicker(),
                HookEvent::Hotkey(Hotkey::Record) => self.toggle_recording(false),
                HookEvent::Hotkey(Hotkey::Play) => self.toggle_playback(),
                HookEvent::PickCancelled => {
                    self.picking = None;
                    self.status = "Pick cancelled".into();
                }
                HookEvent::Picked(purpose, x, y) => {
                    let c = &mut self.settings.clicker;
                    self.picking = None;
                    match purpose {
                        PickPurpose::Point => {
                            c.point = (x, y);
                            self.status = format!("Picked spot ({x}, {y})");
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
                            self.status = "Picked area".into();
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

    fn cancel_pick(&mut self) {
        hooks::cancel_pick();
        self.picking = None;
        self.status = "Pick cancelled".into();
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

    fn check_for_updates(&mut self) {
        updater::spawn_check(self.update.clone(), self.ctx.clone());
        self.last_check = Some(Instant::now());
    }

    fn save_recording_dialog(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("VibeClicker recording", &["json"])
            .set_file_name("recording.json")
            .save_file()
        else {
            return;
        };
        match self.recording.save(&path) {
            Ok(()) => {
                self.recording_name = file_name(&path);
                self.status = format!("Saved {}", self.recording_name);
            }
            Err(e) => self.status = format!("Could not save: {e}"),
        }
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
                self.recording_name = file_name(&path);
                self.status = format!("Loaded {}", self.recording_name);
                self.recording = rec;
            }
            Err(e) => self.status = format!("Could not load: {e}"),
        }
    }

    // ------------------------------------------------------------ header & footer

    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            t::logo(ui, 28.0);
            ui.label(
                RichText::new("VibeClicker")
                    .font(t::bold(17.0))
                    .color(t::TEXT_STRONG),
            );
            ui.label(
                RichText::new(format!("v{}", updater::CURRENT_VERSION))
                    .font(t::mono(11.0))
                    .color(t::MUTED),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (dot, text, color, glow) = if self.recording_since.is_some() {
                    (t::DANGER, "Recording", t::DANGER_TEXT, true)
                } else if self.clicker_running() {
                    (t::ACCENT, "Clicking", t::ACCENT, true)
                } else if self.player_running() {
                    (t::ACCENT, "Playing", t::ACCENT, true)
                } else if self.picking.is_some() {
                    (t::ACCENT, "Picking", t::ACCENT, false)
                } else {
                    (t::IDLE_DOT, "Idle", t::MUTED, false)
                };
                t::status_dot(ui, dot, text, color, glow);

                let update_ready =
                    matches!(*self.update.lock().unwrap(), UpdateState::Available(_));
                if update_ready && self.tab != Tab::Settings {
                    ui.add_space(8.0);
                    let b = egui::Button::new(
                        RichText::new("Update ready")
                            .font(t::semibold(12.0))
                            .color(t::ACCENT),
                    )
                    .fill(t::ACCENT_CARD)
                    .stroke(egui::Stroke::new(1.0, t::ACCENT_CARD_BORDER))
                    .corner_radius(12)
                    .min_size(vec2(0.0, 24.0));
                    if ui.add(b).clicked() {
                        self.tab = Tab::Settings;
                    }
                }
            });
        });
        ui.add_space(12.0);
        t::segmented(
            ui,
            &mut self.tab,
            &[
                (Tab::Clicker, "Clicker"),
                (Tab::Recorder, "Recorder"),
                (Tab::Settings, "Settings"),
            ],
            None,
        );
    }

    fn footer(&mut self, ui: &mut Ui) {
        match self.tab {
            Tab::Clicker => {
                let running = self.clicker_running();
                let clicked = if running {
                    t::big_button(
                        ui,
                        BigLook::Danger,
                        Some(Icon::Stop),
                        "Stop",
                        Some("F6"),
                        52.0,
                    )
                } else {
                    t::big_button(
                        ui,
                        BigLook::Primary,
                        Some(Icon::Play),
                        "Start clicking",
                        Some("F6"),
                        52.0,
                    )
                };
                if clicked {
                    self.toggle_clicker();
                }
                ui.add_space(4.0);
            }
            Tab::Recorder => {
                let playing = self.player_running();
                let clicked = if playing {
                    t::big_button(
                        ui,
                        BigLook::Danger,
                        Some(Icon::Stop),
                        "Stop",
                        Some("F8"),
                        52.0,
                    )
                } else {
                    let look = if self.recording_since.is_some() || self.recording.events.is_empty()
                    {
                        BigLook::Disabled
                    } else {
                        BigLook::Primary
                    };
                    t::big_button(ui, look, Some(Icon::Play), "Play", Some("F8"), 52.0)
                };
                if clicked {
                    self.toggle_playback();
                }
                ui.add_space(4.0);
            }
            Tab::Settings => {}
        }
        ui.horizontal(|ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(&self.status)
                        .font(t::regular(12.0))
                        .color(t::MUTED),
                )
                .truncate(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                for (word, key) in [("play", "F8"), ("record", "F7"), ("click", "F6")] {
                    ui.label(RichText::new(word).font(t::regular(12.0)).color(t::MUTED));
                    t::kbd(ui, key);
                    ui.add_space(4.0);
                }
            });
        });
    }

    // ------------------------------------------------------------ tabs

    fn clicker_tab(&mut self, ui: &mut Ui) {
        let running = self.clicker_running();
        let picking = self.picking.is_some();
        let mut pick = None;

        ui.add_enabled_ui(!running && !picking, |ui| {
            let c = &mut self.settings.clicker;

            t::card(ui, &t::CARD_PLAIN, Some("Click"), None, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let half = (ui.available_width() - 10.0) / 2.0;
                    t::segmented(
                        ui,
                        &mut c.button,
                        &[
                            (MouseButton::Left, "Left"),
                            (MouseButton::Right, "Right"),
                            (MouseButton::Middle, "Middle"),
                        ],
                        Some(half),
                    );
                    t::segmented(
                        ui,
                        &mut c.double_click,
                        &[(false, "Single"), (true, "Double")],
                        Some(half),
                    );
                });
            });

            let avg_ms = match c.interval {
                Interval::Fixed => c.fixed_ms as f64,
                Interval::Random => (c.random_min_ms + c.random_max_ms) as f64 / 2.0,
            }
            .max(1.0);
            let rate = RichText::new(format!("≈ {:.1} clicks / sec", 1000.0 / avg_ms))
                .font(t::regular(12.0))
                .color(t::MUTED);
            t::card(ui, &t::CARD_PLAIN, Some("Speed"), Some(rate), |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    t::segmented(
                        ui,
                        &mut c.interval,
                        &[(Interval::Fixed, "Fixed"), (Interval::Random, "Random")],
                        Some(150.0),
                    );
                    match c.interval {
                        Interval::Fixed => {
                            let w = ui.available_width();
                            t::number_field(ui, &mut c.fixed_ms, 1..=3_600_000, "ms", w);
                        }
                        Interval::Random => {
                            let w = (ui.available_width() - 40.0) / 2.0;
                            t::number_field(ui, &mut c.random_min_ms, 1..=3_600_000, "ms", w);
                            ui.label(RichText::new("to").font(t::regular(12.0)).color(t::FAINT));
                            t::number_field(ui, &mut c.random_max_ms, 1..=3_600_000, "ms", w);
                        }
                    }
                });
            });

            t::card(ui, &t::CARD_PLAIN, Some("Where"), None, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let w = (ui.available_width() - 16.0) / 3.0;
                    for (target, icon, label) in [
                        (Target::Cursor, Icon::Cursor, "At cursor"),
                        (Target::Point, Icon::Crosshair, "Fixed spot"),
                        (Target::Area, Icon::Area, "Random in area"),
                    ] {
                        if t::tile(ui, c.target == target, icon, label, w).clicked() {
                            c.target = target;
                        }
                    }
                });
                match c.target {
                    Target::Cursor => {
                        ui.label(
                            RichText::new("Clicks wherever your mouse pointer is.")
                                .font(t::regular(12.5))
                                .color(t::MUTED),
                        );
                    }
                    Target::Point => {
                        ui.horizontal(|ui| {
                            let w = (ui.available_width() - 140.0) / 2.0;
                            coord(ui, "X", &mut c.point.0, w);
                            coord(ui, "Y", &mut c.point.1, w);
                            if t::ghost_button(ui, "Pick on screen").clicked() {
                                pick = Some(PickPurpose::Point);
                            }
                        });
                    }
                    Target::Area => {
                        ui.horizontal(|ui| {
                            let w = (ui.available_width() - 140.0) / 2.0;
                            coord(ui, "X1", &mut c.area.x1, w);
                            coord(ui, "Y1", &mut c.area.y1, w);
                            if t::ghost_button(ui, "Pick area").clicked() {
                                pick = Some(PickPurpose::AreaCorner1);
                            }
                        });
                        ui.horizontal(|ui| {
                            let w = (ui.available_width() - 140.0) / 2.0;
                            coord(ui, "X2", &mut c.area.x2, w);
                            coord(ui, "Y2", &mut c.area.y2, w);
                        });
                    }
                }
            });

            let count = self.clicker.as_ref().map(|j| {
                RichText::new(format!("{} clicks", j.count()))
                    .font(t::mono(12.0))
                    .color(t::ACCENT)
            });
            t::card(ui, &t::CARD_PLAIN, Some("Run"), count, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let w = ui.available_width() - 100.0;
                    t::segmented(
                        ui,
                        &mut c.limit_enabled,
                        &[(false, "Until stopped"), (true, "Click limit")],
                        Some(w),
                    );
                    ui.add_enabled_ui(c.limit_enabled, |ui| {
                        t::number_field(ui, &mut c.limit, 1..=10_000_000, "", 90.0);
                    });
                });
                ui.add_enabled_ui(c.target != Target::Cursor, |ui| {
                    t::switch_row(ui, &mut c.stop_on_mouse_move, "Stop if I move the mouse");
                });
            });
        });

        if let Some(p) = pick {
            self.begin_pick(p);
        }
        if self.picking.is_some() {
            ui.add_space(2.0);
            t::card(ui, &t::CARD_ACCENT, None, None, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Click anywhere on screen to pick…  Esc cancels")
                            .font(t::semibold(13.0))
                            .color(t::ACCENT_TINT_TEXT),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if t::ghost_button(ui, "Cancel").clicked() {
                            self.cancel_pick();
                        }
                    });
                });
            });
        }
    }

    fn recorder_tab(&mut self, ui: &mut Ui) {
        let playing = self.player_running();
        let source = RichText::new("Mouse moves, clicks, drags, scroll")
            .font(t::regular(12.0))
            .color(t::MUTED);

        if let Some(since) = self.recording_since {
            let aside = source.clone().color(t::DANGER_CARD_TEXT);
            t::card(ui, &t::CARD_DANGER, Some("Recording"), Some(aside), |ui| {
                let (events, clicks) = hooks::recorded_stats();
                ui.horizontal(|ui| {
                    let secs = since.elapsed().as_secs_f64();
                    ui.label(
                        RichText::new(format!("{:02}:{:04.1}", (secs / 60.0) as u64, secs % 60.0))
                            .font(t::mono(38.0))
                            .color(t::TEXT_STRONG),
                    );
                    ui.with_layout(Layout::top_down(Align::Max), |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.add_space(6.0);
                        stat(ui, events, "events", t::DANGER_CARD_TEXT);
                        stat(ui, clicks, "clicks", t::DANGER_CARD_TEXT);
                    });
                });
                if t::big_button(
                    ui,
                    BigLook::DangerOutline,
                    Some(Icon::Stop),
                    "Stop recording",
                    Some("F7"),
                    44.0,
                ) {
                    self.toggle_recording(true);
                }
            });
        } else {
            t::card(ui, &t::CARD_PLAIN, Some("Record"), Some(source), |ui| {
                ui.label(
                    RichText::new("Press Record (or F7), do your clicks, then press F7 to stop.")
                        .font(t::regular(12.5))
                        .color(t::MUTED),
                );
                ui.add_enabled_ui(!playing, |ui| {
                    let look = if playing {
                        BigLook::Disabled
                    } else {
                        BigLook::DangerOutline
                    };
                    if t::big_button(ui, look, Some(Icon::Record), "Record", Some("F7"), 44.0) {
                        self.toggle_recording(true);
                    }
                });
            });
        }

        let busy = playing || self.recording_since.is_some();
        t::card(ui, &t::CARD_PLAIN, Some("Saved recording"), None, |ui| {
            ui.add_enabled_ui(!busy, |ui| {
                ui.horizontal(|ui| {
                    let has = !self.recording.events.is_empty();
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let (title, sub) = if has {
                            (
                                self.recording_name.clone(),
                                format!(
                                    "{} clicks · {} events · {:.1} s",
                                    self.recording.clicks(),
                                    self.recording.events.len(),
                                    self.recording.duration_ms() as f64 / 1000.0
                                ),
                            )
                        } else {
                            ("Nothing recorded yet".into(), "Record or load one".into())
                        };
                        ui.label(
                            RichText::new(title)
                                .font(t::semibold(14.0))
                                .color(t::TEXT_STRONG),
                        );
                        ui.label(RichText::new(sub).font(t::regular(12.0)).color(t::MUTED));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if has && t::ghost_button(ui, "Clear").clicked() {
                            self.recording = Recording::default();
                            if let Some(p) = settings::last_recording_path() {
                                let _ = std::fs::remove_file(p);
                            }
                            self.status = "Recording cleared".into();
                        }
                        if t::ghost_button(ui, "Load").clicked() {
                            self.load_recording_dialog();
                        }
                        if has && t::ghost_button(ui, "Save").clicked() {
                            self.save_recording_dialog();
                        }
                    });
                });
            });
        });

        let progress = self.player.as_ref().map(|j| {
            RichText::new(format!("{} repeats done", j.count()))
                .font(t::mono(12.0))
                .color(t::ACCENT)
        });
        t::card(ui, &t::CARD_PLAIN, Some("Playback"), progress, |ui| {
            ui.add_enabled_ui(!busy, |ui| {
                let p = &mut self.settings.playback;
                ui.horizontal(|ui| {
                    row_label(ui, "Speed");
                    ui.spacing_mut().slider_width = ui.available_width() - 78.0;
                    ui.add(
                        egui::Slider::new(&mut p.speed, 0.25..=4.0)
                            .logarithmic(true)
                            .show_value(false),
                    );
                    ui.scope(|ui| {
                        ui.style_mut().override_font_id = Some(t::mono(13.0));
                        ui.add_sized(
                            [64.0, 34.0],
                            egui::DragValue::new(&mut p.speed)
                                .range(0.25..=4.0)
                                .speed(0.01)
                                .fixed_decimals(2)
                                .suffix("×"),
                        );
                    });
                });
                ui.horizontal(|ui| {
                    row_label(ui, "Repeat");
                    let w = ui.available_width() - 74.0;
                    t::segmented(
                        ui,
                        &mut p.repeat,
                        &[
                            (Repeat::Once, "Once"),
                            (Repeat::Times, "Times"),
                            (Repeat::Forever, "Loop"),
                        ],
                        Some(w),
                    );
                    ui.add_enabled_ui(p.repeat == Repeat::Times, |ui| {
                        t::number_field(ui, &mut p.times, 1..=100_000, "", 64.0);
                    });
                });
                ui.add_enabled_ui(p.repeat != Repeat::Once, |ui| {
                    ui.horizontal(|ui| {
                        row_label(ui, "Pause");
                        let w = ui.available_width();
                        t::number_field(
                            ui,
                            &mut p.loop_delay_ms,
                            0..=3_600_000,
                            "ms between repeats",
                            w,
                        );
                    });
                });
                t::switch_row(ui, &mut p.stop_on_mouse_move, "Stop if I move the mouse");
            });
        });
    }

    fn settings_tab(&mut self, ui: &mut Ui) {
        let state = self.update.lock().unwrap().clone();
        match &state {
            UpdateState::Available(release) => {
                t::card(ui, &t::CARD_ACCENT, None, None, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        let (rect, _) =
                            ui.allocate_exact_size(vec2(36.0, 36.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 10, t::ACCENT);
                        t::paint_icon(ui.painter(), Icon::Download, rect.center(), 18.0, t::BG);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(
                                RichText::new(format!("Version {} is available", release.version))
                                    .font(t::semibold(14.0))
                                    .color(t::TEXT_STRONG),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "You have {} · takes a few seconds",
                                    updater::CURRENT_VERSION
                                ))
                                .font(t::regular(12.0))
                                .color(t::ACCENT_CARD_TEXT),
                            );
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(6.0);
                            ui.hyperlink_to(
                                RichText::new("What's new").font(t::regular(13.0)),
                                &release.page_url,
                            );
                            ui.add_space(10.0);
                            if t::big_button(
                                ui,
                                BigLook::Primary,
                                None,
                                "Update and restart",
                                None,
                                40.0,
                            ) {
                                self.stop_clicker();
                                self.stop_player();
                                updater::spawn_install(
                                    self.update.clone(),
                                    release.clone(),
                                    self.ctx.clone(),
                                );
                            }
                        });
                    });
                });
            }
            UpdateState::Installing => {
                t::card(ui, &t::CARD_ACCENT, None, None, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            RichText::new("Downloading update… the app will restart.")
                                .font(t::semibold(13.5))
                                .color(t::ACCENT_TINT_TEXT),
                        );
                    });
                });
            }
            _ => {}
        }

        t::card(ui, &t::CARD_PLAIN, Some("Updates"), None, |ui| {
            t::switch_row(
                ui,
                &mut self.settings.check_updates_on_start,
                "Check for updates when the app starts",
            );
            ui.horizontal(|ui| {
                let busy = matches!(state, UpdateState::Checking | UpdateState::Installing);
                let ago = self
                    .last_check
                    .map(|t| ago(t.elapsed()))
                    .unwrap_or_default();
                let (text, color) = match &state {
                    UpdateState::Idle => ("Not checked yet".to_owned(), t::MUTED),
                    UpdateState::Checking => ("Checking…".to_owned(), t::MUTED),
                    UpdateState::UpToDate => (format!("Up to date · checked {ago}"), t::MUTED),
                    UpdateState::Available(_) => {
                        (format!("Update found · checked {ago}"), t::ACCENT)
                    }
                    UpdateState::Installing => ("Installing…".to_owned(), t::MUTED),
                    UpdateState::Failed(e) => (format!("Failed: {e}"), t::DANGER_TEXT),
                };
                if matches!(state, UpdateState::Checking) {
                    ui.spinner();
                }
                ui.add(
                    egui::Label::new(RichText::new(text).font(t::regular(12.0)).color(color))
                        .truncate(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled_ui(!busy, |ui| t::ghost_button(ui, "Check now"))
                        .inner
                        .clicked()
                    {
                        self.check_for_updates();
                    }
                });
            });
        });

        t::card(ui, &t::CARD_PLAIN, Some("Hotkeys"), None, |ui| {
            ui.spacing_mut().interact_size.y = 24.0;
            for (what, key) in [
                ("Start / stop the clicker", "F6"),
                ("Start / stop recording", "F7"),
                ("Play / stop the recording", "F8"),
                ("Cancel picking a spot", "Esc"),
            ] {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(what)
                            .font(t::regular(13.5))
                            .color(t::TEXT_SOFT),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| t::kbd(ui, key));
                });
            }
            ui.label(
                RichText::new("Work even when another window is focused.")
                    .font(t::regular(12.0))
                    .color(t::MUTED),
            );
        });

        if let Some(dir) = settings::data_dir() {
            t::card(ui, &t::CARD_PLAIN, Some("Data"), None, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(dir.display().to_string())
                                .font(t::mono(12.0))
                                .color(t::TEXT_DIM),
                        )
                        .truncate(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if t::ghost_button(ui, "Open folder").clicked() {
                            let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                        }
                    });
                });
            });
        }
    }
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn ago(d: Duration) -> String {
    match d.as_secs() {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", d.as_secs() / 60),
        _ => format!("{} h ago", d.as_secs() / 3600),
    }
}

fn row_label(ui: &mut Ui, text: &str) {
    ui.add_sized(
        [ROW_LABEL_W, 34.0],
        egui::Label::new(
            RichText::new(text)
                .font(t::regular(13.5))
                .color(t::TEXT_SOFT),
        ),
    );
}

fn coord(ui: &mut Ui, axis: &str, v: &mut i32, width: f32) {
    ui.scope(|ui| {
        ui.style_mut().override_font_id = Some(t::mono(13.0));
        ui.add_sized(
            [width, 34.0],
            egui::DragValue::new(v).prefix(format!("{axis}  ")),
        );
    });
}

fn stat(ui: &mut Ui, n: usize, what: &str, color: egui::Color32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(what).font(t::regular(12.0)).color(color));
            ui.label(
                RichText::new(n.to_string())
                    .font(t::semibold(12.0))
                    .color(t::TEXT_STRONG),
            );
        });
    });
}

impl eframe::App for VibeApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_hook_events();
        self.reap_jobs();
        self.autosave_settings();
        if self.recording_since.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let pad = |top: i8, bottom: i8| Margin {
            left: 20,
            right: 20,
            top,
            bottom,
        };
        egui::Panel::top("header")
            .frame(Frame::new().fill(t::BG).inner_margin(pad(16, 14)))
            .show_separator_line(false)
            .show(ui, |ui| self.header(ui));
        egui::Panel::bottom("footer")
            .frame(Frame::new().fill(t::BG).inner_margin(pad(12, 12)))
            .show_separator_line(false)
            .show(ui, |ui| self.footer(ui));
        egui::CentralPanel::no_frame()
            .frame(Frame::new().fill(t::BG).inner_margin(pad(0, 0)))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    match self.tab {
                        Tab::Clicker => self.clicker_tab(ui),
                        Tab::Recorder => self.recorder_tab(ui),
                        Tab::Settings => self.settings_tab(ui),
                    }
                    ui.add_space(4.0);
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
