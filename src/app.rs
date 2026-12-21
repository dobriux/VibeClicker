//! The window: Clicker, Recorder and Settings tabs.

use crate::clicker::{self, ClickKind, ClickerConfig, Interval, Step, Target};
use crate::hooks::{self, HookEvent, PickPurpose};
use crate::input::MouseButton;
use crate::keys::{self, Action as KeyAction, Hotkeys};
use crate::recording::{self, Recording, Repeat};
use crate::settings::{self, Settings};
use crate::theme::{self as t, BigLook, Icon};
use crate::tray::{self, TrayCommand};
use crate::updater::{self, UpdateState};
use crate::worker::Job;
use egui::{Align, Frame, Layout, Margin, RichText, Ui, ViewportCommand, vec2};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What a captured key press is for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rebind {
    Action(KeyAction),
    /// The active profile's own hotkey.
    Profile,
}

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
    /// Which hotkey is waiting for a key press in Settings.
    rebinding: Option<Rebind>,
    /// Hotkeys last sent to the hook thread.
    active_hotkeys: Hotkeys,
    /// Whether the system lets us click and see hotkeys (macOS asks the user),
    /// and when that was last checked.
    access: (bool, Instant),
    /// Profile hotkeys last sent to the hook thread.
    active_profile_keys: Vec<Option<keys::Hotkey>>,
    /// The window is hidden to the tray.
    hidden: bool,
    /// Minimized state last frame, so we hide only when the window *becomes*
    /// minimized. Right after `show_window` it still reads as minimized for a
    /// frame or two, and hiding on the state alone would undo the show.
    was_minimized: bool,
    /// Mirrors the system setting ("Start with Windows" / "Open at login").
    autostart: bool,
    /// Frames left in which to re-hide a window started with `--tray`: eframe
    /// shows the window after painting its first frame whatever we asked for.
    hide_frames: u8,
    /// Started in the tray at an off-screen position; move it on screen once
    /// it is first shown and restored (Windows ignores moves while minimized).
    offscreen: bool,
    /// Profile row state: `Some(text)` while renaming.
    renaming: Option<String>,
    /// The Delete button was clicked once and waits for confirmation.
    confirm_delete: bool,
    ctx: egui::Context,
}

/// Width of the row labels in the Playback card.
const ROW_LABEL_W: f32 = 64.0;

impl VibeApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        hook_rx: Receiver<HookEvent>,
        start_hidden: bool,
    ) -> Self {
        t::install(&cc.egui_ctx);
        hooks::set_repaint_context(&cc.egui_ctx);
        // The macOS menu bar icon belongs to the main thread, which this is.
        #[cfg(target_os = "macos")]
        tray::create();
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
        hooks::set_hotkeys(settings.hotkeys);
        if start_hidden {
            // Keep the brief first-frame show (see `hide_frames`) off the screen.
            cc.egui_ctx
                .send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        Self {
            active_hotkeys: settings.hotkeys,
            access: (hooks::access_granted(), Instant::now()),
            active_profile_keys: Vec::new(),
            rebinding: None,
            hidden: start_hidden,
            was_minimized: false,
            autostart: crate::autostart::is_enabled(),
            hide_frames: if start_hidden { 3 } else { 0 },
            offscreen: start_hidden,
            renaming: None,
            confirm_delete: false,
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
        let cfg = self.settings.clicker.clone();
        if cfg.target == Target::Sequence && cfg.sequence.is_empty() {
            self.tab = Tab::Clicker;
            self.status = "Add at least one step to the sequence first.".into();
            return;
        }
        self.stop_player();
        let what = if cfg.target == Target::Sequence {
            "Running the sequence"
        } else if cfg.holds() {
            "Holding"
        } else {
            "Clicking"
        };
        self.status = format!(
            "{what}… press {} to stop",
            self.key_label(KeyAction::Clicker)
        );
        self.clicker = Some(Job::spawn(&self.ctx, move |p| clicker::run(&cfg, p)));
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
                HookEvent::Hotkey(KeyAction::Clicker) => self.toggle_clicker(),
                HookEvent::Hotkey(KeyAction::Record) => self.toggle_recording(false),
                HookEvent::Hotkey(KeyAction::Play) => self.toggle_playback(),
                HookEvent::KeyCaptured(key) => self.finish_rebind(key),
                HookEvent::ProfileHotkey(i) => self.profile_hotkey(i),
                HookEvent::Tray(cmd) => match cmd {
                    TrayCommand::Show => self.show_window(),
                    TrayCommand::ToggleClicker => self.toggle_clicker(),
                    TrayCommand::ToggleRecord => self.toggle_recording(false),
                    TrayCommand::TogglePlay => self.toggle_playback(),
                    TrayCommand::Quit => {
                        self.show_window();
                        self.ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                },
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
                        PickPurpose::Step(i) => {
                            if let Some(step) = c.sequence.get_mut(i) {
                                step.x = x;
                                step.y = y;
                                self.status = format!("Step {} moved to ({x}, {y})", i + 1);
                            }
                        }
                        PickPurpose::NewStep => {
                            let step = Step::at(x, y, c.sequence.last());
                            c.sequence.push(step);
                            self.status = format!("Added step {} at ({x}, {y})", c.sequence.len());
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
            PickPurpose::Step(_) => "Click the new spot for this step… (Esc to cancel)",
            PickPurpose::NewStep => "Click the spot for the new step… (Esc to cancel)",
        }
        .into();
    }

    fn key_label(&self, a: KeyAction) -> String {
        self.settings.hotkeys.get(a).label()
    }

    fn begin_rebind(&mut self, target: Rebind) {
        self.rebinding = Some(target);
        hooks::capture_next_key(true);
        let what = match target {
            Rebind::Action(a) => a.describe().to_owned(),
            Rebind::Profile => format!("profile {}", self.settings.profile_name()),
        };
        self.status = format!("Press the new key for \"{what}\"… (Esc cancels)");
    }

    fn cancel_rebind(&mut self) {
        self.rebinding = None;
        hooks::capture_next_key(false);
        self.status = "Hotkey unchanged".into();
    }

    fn finish_rebind(&mut self, key: Option<keys::Hotkey>) {
        let Some(target) = self.rebinding.take() else {
            return;
        };
        let Some(key) = key else {
            self.status = "Hotkey unchanged".into();
            return;
        };
        let action = match target {
            Rebind::Action(a) => a,
            Rebind::Profile => {
                let name = self.settings.profile_name().to_owned();
                self.status = match self.settings.set_profile_hotkey(Some(key)) {
                    Ok(None) => format!("{} now starts \"{name}\"", key.label()),
                    Ok(Some(from)) => {
                        format!(
                            "{} now starts \"{name}\" (removed from \"{from}\")",
                            key.label()
                        )
                    }
                    Err(e) => e,
                };
                return;
            }
        };
        // A main hotkey takes the key away from a profile that had it.
        let from_profile = self.settings.clear_profile_hotkey(key, None);
        self.status = match self.settings.hotkeys.rebind(action, key) {
            Some((other, moved_to)) => format!(
                "{} is now \"{}\"; \"{}\" moved to {}",
                key.label(),
                action.describe(),
                other.describe(),
                moved_to.label()
            ),
            None => format!("{} is now \"{}\"", key.label(), action.describe()),
        };
        if let Some(name) = from_profile {
            self.status
                .push_str(&format!(" (removed from profile \"{name}\")"));
        }
    }

    /// A profile's own hotkey: start that profile, or stop the clicker if it runs.
    fn profile_hotkey(&mut self, index: usize) {
        if self.clicker_running() {
            self.stop_clicker();
            return;
        }
        if index >= self.settings.profiles.len() || self.recording_since.is_some() {
            return;
        }
        self.settings.switch_profile(index);
        self.toggle_clicker();
    }

    fn show_window(&mut self) {
        self.hidden = false;
        self.hide_frames = 0;
        self.ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        self.ctx
            .send_viewport_cmd(ViewportCommand::Minimized(false));
        self.ctx.send_viewport_cmd(ViewportCommand::Focus);
    }

    /// (dot color, short state) when something is running.
    fn activity(&self) -> Option<(egui::Color32, String)> {
        if let Some(since) = self.recording_since {
            let secs = since.elapsed().as_secs();
            return Some((
                t::DANGER,
                format!("Recording {:02}:{:02}", secs / 60, secs % 60),
            ));
        }
        if let Some(job) = self.clicker.as_ref().filter(|j| j.is_running()) {
            let text = if let Some(left) = job.break_left() {
                on_break(left)
            } else if self.settings.clicker.holds() {
                format!("Holding · {} s", job.count())
            } else {
                format!("Clicking · {} clicks", job.count())
            };
            // Name the profile once there is more than one to tell apart.
            let text = if self.settings.profiles.len() > 1 {
                format!("{} · {text}", self.settings.profile_name())
            } else {
                text
            };
            return Some((t::ACCENT, text));
        }
        if let Some(job) = self.player.as_ref().filter(|j| j.is_running()) {
            if let Some(left) = job.break_left() {
                return Some((t::ACCENT, on_break(left)));
            }
            return Some((t::ACCENT, format!("Playing · {} repeats done", job.count())));
        }
        None
    }

    /// Keep the tray tooltip and menu labels in step with the app.
    fn update_tray(&self) {
        let tip = match self.activity() {
            Some((_, s)) => format!("VibeClicker — {s}"),
            None => "VibeClicker".into(),
        };
        tray::set_tooltip(&tip);
        let clicking = self.clicker_running();
        let what = if self.settings.clicker.holds() {
            "holding"
        } else if self.settings.clicker.target == Target::Sequence {
            "the sequence"
        } else {
            "clicking"
        };
        tray::set_menu_labels([
            format!(
                "{} {what}\t{}",
                if clicking { "Stop" } else { "Start" },
                self.key_label(KeyAction::Clicker)
            ),
            format!(
                "{}\t{}",
                if self.recording_since.is_some() {
                    "Stop recording"
                } else {
                    "Record"
                },
                self.key_label(KeyAction::Record)
            ),
            format!(
                "{}\t{}",
                if self.player_running() {
                    "Stop playback"
                } else {
                    "Play recording"
                },
                self.key_label(KeyAction::Play)
            ),
        ]);
    }

    /// The small always-on-top status badge.
    fn overlay(&self, ctx: &egui::Context) {
        let Some((dot, text)) = self.activity() else {
            return;
        };
        let stop_key = if self.recording_since.is_some() {
            self.key_label(KeyAction::Record)
        } else if self.player_running() {
            self.key_label(KeyAction::Play)
        } else {
            self.key_label(KeyAction::Clicker)
        };
        let size = vec2(300.0, 40.0);
        let monitor_w = ctx
            .input(|i| i.viewport().monitor_size)
            .map_or(1280.0, |m| m.x);
        let builder = egui::ViewportBuilder::default()
            .with_title("VibeClicker status")
            .with_inner_size(size)
            .with_position([(monitor_w - size.x) / 2.0, 14.0])
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_active(false)
            .with_mouse_passthrough(true);
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("status-overlay"),
            builder,
            |ui, _class| {
                let rect = ui.max_rect();
                let p = ui.painter();
                p.rect_filled(rect, 20, t::CARD);
                p.rect_stroke(
                    rect.shrink(0.5),
                    20,
                    egui::Stroke::new(1.0, t::RAISED_BORDER),
                    egui::StrokeKind::Inside,
                );
                p.circle_filled(rect.left_center() + vec2(20.0, 0.0), 5.0, dot);
                p.text(
                    rect.left_center() + vec2(34.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    &text,
                    t::semibold(13.0),
                    t::TEXT_STRONG,
                );
                p.text(
                    rect.right_center() - vec2(16.0, 0.0),
                    egui::Align2::RIGHT_CENTER,
                    format!("{stop_key} stops"),
                    t::mono(11.5),
                    t::MUTED,
                );
            },
        );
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
        self.access_card(ui);
    }

    /// macOS: until the user allows VibeClicker under Accessibility it can't
    /// click or see hotkeys. Explain that and link to the setting.
    fn access_card(&mut self, ui: &mut Ui) {
        if self.access.1.elapsed() > Duration::from_secs(1) {
            self.access = (hooks::access_granted(), Instant::now());
        }
        if self.access.0 {
            return;
        }
        ui.ctx().request_repaint_after(Duration::from_secs(1));
        ui.add_space(12.0);
        t::card(ui, &t::CARD_ACCENT, Some("One more step"), None, |ui| {
            ui.label(
                RichText::new(
                    "To click for you and see your hotkeys, VibeClicker needs Accessibility                      access. Turn on VibeClicker under Privacy & Security → Accessibility.                      This card goes away once it's on.",
                )
                .font(t::regular(13.0))
                .color(t::TEXT_SOFT),
            );
            ui.add_space(6.0);
            if t::ghost_button(ui, "Open Accessibility settings").clicked() {
                hooks::request_access();
            }
        });
    }

    fn footer(&mut self, ui: &mut Ui) {
        let k_click = self.key_label(KeyAction::Clicker);
        let k_record = self.key_label(KeyAction::Record);
        let k_play = self.key_label(KeyAction::Play);
        let start_label = if self.settings.clicker.target == Target::Sequence {
            "Start sequence"
        } else if self.settings.clicker.holds() {
            "Start holding"
        } else {
            "Start clicking"
        };
        match self.tab {
            Tab::Clicker => {
                let running = self.clicker_running();
                let clicked = if running {
                    t::big_button(
                        ui,
                        BigLook::Danger,
                        Some(Icon::Stop),
                        "Stop",
                        Some(&k_click),
                        52.0,
                    )
                } else {
                    t::big_button(
                        ui,
                        BigLook::Primary,
                        Some(Icon::Play),
                        start_label,
                        Some(&k_click),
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
                        Some(&k_play),
                        52.0,
                    )
                } else {
                    let look = if self.recording_since.is_some() || self.recording.events.is_empty()
                    {
                        BigLook::Disabled
                    } else {
                        BigLook::Primary
                    };
                    t::big_button(ui, look, Some(Icon::Play), "Play", Some(&k_play), 52.0)
                };
                if clicked {
                    self.toggle_playback();
                }
                ui.add_space(4.0);
            }
            Tab::Settings => {}
        }
        // Key chips on the right first, then the status fills (and truncates in) what is left.
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            for (word, key) in [
                ("play", &k_play),
                ("record", &k_record),
                ("click", &k_click),
            ] {
                ui.label(RichText::new(word).font(t::regular(12.0)).color(t::MUTED));
                t::kbd(ui, key);
                ui.add_space(4.0);
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(&self.status)
                            .font(t::regular(12.0))
                            .color(t::MUTED),
                    )
                    .truncate(),
                )
                .on_hover_text(&self.status);
            });
        });
    }

    // ------------------------------------------------------------ tabs

    fn clicker_tab(&mut self, ui: &mut Ui) {
        let running = self.clicker_running();
        let picking = self.picking.is_some();
        let mut pick = None;

        ui.add_enabled_ui(!running && !picking, |ui| self.profile_card(ui));

        ui.add_enabled_ui(!running && !picking, |ui| {
            let c = &mut self.settings.clicker;
            let seq = c.target == Target::Sequence;
            let hold = c.holds();

            // A sequence sets button, click type and wait per step, so the
            // Click and Speed cards are hidden while it is selected.
            if !seq {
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
                            &mut c.kind,
                            &[
                                (ClickKind::Single, "Single"),
                                (ClickKind::Double, "Double"),
                                (ClickKind::Hold, "Hold"),
                            ],
                            Some(half),
                        );
                    });
                });
            }

            let avg_ms = match c.interval {
                Interval::Fixed => c.fixed_ms as f64,
                Interval::Random => (c.random_min_ms + c.random_max_ms) as f64 / 2.0,
            }
            .max(1.0);
            let rate = if hold {
                "Not used when holding".to_owned()
            } else {
                format!("≈ {:.1} clicks / sec", 1000.0 / avg_ms)
            };
            let rate = RichText::new(rate).font(t::regular(12.0)).color(t::MUTED);
            if !seq {
                ui.add_enabled_ui(!hold, |ui| {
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
                                    t::number_field(
                                        ui,
                                        &mut c.random_min_ms,
                                        1..=3_600_000,
                                        "ms",
                                        w,
                                    );
                                    ui.label(
                                        RichText::new("to").font(t::regular(12.0)).color(t::FAINT),
                                    );
                                    t::number_field(
                                        ui,
                                        &mut c.random_max_ms,
                                        1..=3_600_000,
                                        "ms",
                                        w,
                                    );
                                }
                            }
                        });
                    })
                });
            }

            t::card(ui, &t::CARD_PLAIN, Some("Where"), None, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let w = (ui.available_width() - 24.0) / 4.0;
                    for (target, icon, label) in [
                        (Target::Cursor, Icon::Cursor, "At cursor"),
                        (Target::Point, Icon::Crosshair, "Fixed spot"),
                        (Target::Area, Icon::Area, "Random area"),
                        (Target::Sequence, Icon::Sequence, "Sequence"),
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
                    Target::Sequence => sequence_editor(ui, c, &mut pick),
                }
            });

            let humanize_note = RichText::new("Makes clicks look less robotic")
                .font(t::regular(12.0))
                .color(t::MUTED);
            t::card(
                ui,
                &t::CARD_PLAIN,
                Some("Humanize"),
                Some(humanize_note),
                |ui| {
                    ui.add_enabled_ui(!hold, |ui| {
                        t::switch_row(ui, &mut c.hold_random, "Vary how long each click is held");
                        ui.add_enabled_ui(c.hold_random, |ui| {
                            ui.horizontal(|ui| {
                                let w = (ui.available_width() - 40.0) / 2.0;
                                t::number_field(ui, &mut c.hold_min_ms, 1..=2_000, "ms", w);
                                ui.label(
                                    RichText::new("to").font(t::regular(12.0)).color(t::FAINT),
                                );
                                t::number_field(ui, &mut c.hold_max_ms, 1..=2_000, "ms", w);
                            });
                        });
                    });
                    ui.add_enabled_ui(matches!(c.target, Target::Point | Target::Sequence), |ui| {
                        t::switch_row(
                            ui,
                            &mut c.jitter_enabled,
                            "Vary the spot slightly (fixed spot, sequence)",
                        );
                        ui.add_enabled_ui(c.jitter_enabled, |ui| {
                            ui.horizontal(|ui| {
                                let w = ui.available_width();
                                t::number_field(
                                    ui,
                                    &mut c.jitter_px,
                                    1..=200,
                                    "px around the spot",
                                    w,
                                );
                            });
                        });
                    });
                    ui.add_enabled_ui(seq, |ui| {
                        t::switch_row(
                            ui,
                            &mut c.wait_jitter_enabled,
                            "Vary each step's wait (sequence)",
                        );
                        ui.add_enabled_ui(c.wait_jitter_enabled, |ui| {
                            ui.horizontal(|ui| {
                                let w = ui.available_width();
                                t::number_field(
                                    ui,
                                    &mut c.wait_jitter_pct,
                                    1..=90,
                                    "% longer or shorter, at random",
                                    w,
                                );
                            });
                        });
                    });
                    breaks_ui(ui, &mut c.breaks);
                },
            );

            let count = self.clicker.as_ref().map(|j| {
                let unit = if hold { "s held" } else { "clicks" };
                RichText::new(format!("{} {unit}", j.count()))
                    .font(t::mono(12.0))
                    .color(t::ACCENT)
            });
            t::card(ui, &t::CARD_PLAIN, Some("Run"), count, |ui| {
                ui.add_enabled_ui(!hold, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        let w = ui.available_width() - 100.0;
                        t::segmented(
                            ui,
                            &mut c.limit_enabled,
                            &[
                                (false, "Until stopped"),
                                (true, if seq { "Round limit" } else { "Click limit" }),
                            ],
                            Some(w),
                        );
                        ui.add_enabled_ui(c.limit_enabled, |ui| {
                            t::number_field(ui, &mut c.limit, 1..=10_000_000, "", 90.0);
                        });
                    })
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let w = ui.available_width() - 100.0;
                    t::segmented(
                        ui,
                        &mut c.time_limit_enabled,
                        &[(false, "No time limit"), (true, "Stop after")],
                        Some(w),
                    );
                    ui.add_enabled_ui(c.time_limit_enabled, |ui| {
                        t::number_field(ui, &mut c.time_limit_min, 1..=1440, "min", 90.0);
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

    /// Pick, create, duplicate, rename or delete Clicker profiles.
    fn profile_card(&mut self, ui: &mut Ui) {
        enum Act {
            Switch(usize),
            New,
            Duplicate,
            StartRename,
            SaveRename,
            CancelRename,
            AskDelete,
            Delete,
            CancelDelete,
            SetKey,
            CancelKey,
            ClearKey,
        }
        let rename_id = egui::Id::unique("profile-rename");
        let mut act = None;
        let name = self.settings.profile_name().to_owned();
        let count = self.settings.profiles.len();
        let aside = RichText::new(if count == 1 {
            "Save setups to switch between".to_owned()
        } else {
            format!("{count} saved")
        })
        .font(t::regular(12.0))
        .color(t::MUTED);

        t::card(ui, &t::CARD_PLAIN, Some("Profile"), Some(aside), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if let Some(text) = &mut self.renaming {
                    let w = ui.available_width() - 150.0;
                    let resp = ui.add_sized(
                        [w, 34.0],
                        egui::TextEdit::singleline(text)
                            .id(rename_id)
                            .font(t::regular(13.5))
                            .char_limit(40)
                            .hint_text("Profile name"),
                    );
                    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if t::ghost_button(ui, "Save").clicked() || enter {
                        act = Some(Act::SaveRename);
                    }
                    if t::ghost_button(ui, "Cancel").clicked()
                        || ui.input(|i| i.key_pressed(egui::Key::Escape))
                    {
                        act = Some(Act::CancelRename);
                    }
                } else if self.confirm_delete {
                    let w = ui.available_width() - 160.0;
                    ui.add_sized(
                        [w, 34.0],
                        egui::Label::new(
                            RichText::new(format!("Delete \"{name}\"?"))
                                .font(t::semibold(13.5))
                                .color(t::DANGER),
                        )
                        .truncate(),
                    );
                    let delete = egui::Button::new(
                        RichText::new("Delete").font(t::semibold(13.0)).color(t::BG),
                    )
                    .fill(t::DANGER)
                    .corner_radius(8)
                    .min_size(vec2(70.0, 34.0));
                    if ui.add(delete).clicked() {
                        act = Some(Act::Delete);
                    }
                    if t::ghost_button(ui, "Cancel").clicked() {
                        act = Some(Act::CancelDelete);
                    }
                } else {
                    let w = ui.available_width() - 136.0;
                    let active = self.settings.active_profile;
                    egui::ComboBox::from_id_salt("profile-picker")
                        .width(w)
                        .height(320.0)
                        .selected_text(
                            RichText::new(&name)
                                .font(t::semibold(13.5))
                                .color(t::TEXT_STRONG),
                        )
                        .show_ui(ui, |ui| {
                            for (i, p) in self.settings.profiles.iter().enumerate() {
                                let label = RichText::new(&p.name).font(t::regular(13.5));
                                if ui
                                    .add(egui::Button::selectable(i == active, label))
                                    .clicked()
                                {
                                    act = Some(Act::Switch(i));
                                }
                            }
                        });
                    if t::ghost_button(ui, "New")
                        .on_hover_text("New profile with default settings")
                        .clicked()
                    {
                        act = Some(Act::New);
                    }
                    egui::containers::menu::MenuButton::from_button(t::ghost("More")).ui(
                        ui,
                        |ui| {
                            if ui.button("Duplicate").clicked() {
                                act = Some(Act::Duplicate);
                                ui.close();
                            }
                            if ui.button("Rename…").clicked() {
                                act = Some(Act::StartRename);
                                ui.close();
                            }
                            ui.add_enabled_ui(count > 1, |ui| {
                                if ui
                                    .button("Delete…")
                                    .on_disabled_hover_text("The last profile can't be deleted")
                                    .clicked()
                                {
                                    act = Some(Act::AskDelete);
                                    ui.close();
                                }
                            });
                        },
                    );
                }
            });
            if self.renaming.is_none() && !self.confirm_delete {
                ui.horizontal(|ui| {
                    ui.spacing_mut().interact_size.y = 28.0;
                    ui.label(
                        RichText::new("Start this profile with")
                            .font(t::regular(13.0))
                            .color(t::TEXT_SOFT),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let key = self
                            .settings
                            .profiles
                            .get(self.settings.active_profile)
                            .and_then(|p| p.hotkey);
                        let waiting = self.rebinding == Some(Rebind::Profile);
                        if key.is_some()
                            && !waiting
                            && t::icon_button(ui, Icon::Remove, "Remove this profile's hotkey")
                                .clicked()
                        {
                            act = Some(Act::ClearKey);
                        }
                        let label = match (waiting, key) {
                            (true, _) => "Press a key…".to_owned(),
                            (false, Some(k)) => k.label(),
                            (false, None) => "Set a key".to_owned(),
                        };
                        if t::key_button(ui, &label, waiting)
                            .on_hover_text("Press it in any window to start or stop this profile")
                            .clicked()
                        {
                            act = Some(if waiting { Act::CancelKey } else { Act::SetKey });
                        }
                    });
                });
            }
        });

        if act.is_some() {
            ui.ctx().request_repaint();
        }
        match act {
            Some(Act::Switch(i)) => {
                self.settings.switch_profile(i);
                self.status = format!("Profile \"{}\"", self.settings.profile_name());
            }
            Some(Act::New) => {
                self.settings.new_profile();
                self.status = format!("Created \"{}\"", self.settings.profile_name());
            }
            Some(Act::Duplicate) => {
                self.settings.duplicate_profile();
                self.status = format!("Created \"{}\"", self.settings.profile_name());
            }
            Some(Act::StartRename) => {
                self.renaming = Some(name);
                ui.memory_mut(|m| m.request_focus(rename_id));
            }
            Some(Act::SaveRename) => {
                if let Some(text) = self.renaming.take() {
                    self.settings.rename_profile(&text);
                    self.status = format!("Renamed to \"{}\"", self.settings.profile_name());
                }
            }
            Some(Act::CancelRename) => self.renaming = None,
            Some(Act::AskDelete) => self.confirm_delete = true,
            Some(Act::Delete) => {
                self.confirm_delete = false;
                if self.settings.delete_profile() {
                    self.status = format!(
                        "Deleted \"{name}\"; now on \"{}\"",
                        self.settings.profile_name()
                    );
                }
            }
            Some(Act::CancelDelete) => self.confirm_delete = false,
            Some(Act::SetKey) => self.begin_rebind(Rebind::Profile),
            Some(Act::CancelKey) => self.cancel_rebind(),
            Some(Act::ClearKey) => {
                let _ = self.settings.set_profile_hotkey(None);
                self.status = format!("\"{name}\" has no hotkey now");
            }
            None => {}
        }
    }

    fn recorder_tab(&mut self, ui: &mut Ui) {
        let playing = self.player_running();
        let k_record = self.key_label(KeyAction::Record);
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
                    Some(&k_record),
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
                    if t::big_button(
                        ui,
                        look,
                        Some(Icon::Record),
                        "Record",
                        Some(&k_record),
                        44.0,
                    ) {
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

        let humanize_note = RichText::new("Makes playback look less robotic")
            .font(t::regular(12.0))
            .color(t::FAINT);
        t::card(
            ui,
            &t::CARD_PLAIN,
            Some("Humanize"),
            Some(humanize_note),
            |ui| {
                ui.add_enabled_ui(!busy, |ui| {
                    let p = &mut self.settings.playback;
                    t::switch_row(ui, &mut p.vary_timing, "Vary the timing");
                    ui.add_enabled_ui(p.vary_timing, |ui| {
                        ui.horizontal(|ui| {
                            let w = ui.available_width();
                            t::number_field(
                                ui,
                                &mut p.timing_pct,
                                1..=50,
                                "% quicker or slower, at random",
                                w,
                            );
                        });
                    });
                    t::switch_row(ui, &mut p.vary_position, "Vary where each click lands");
                    ui.add_enabled_ui(p.vary_position, |ui| {
                        ui.horizontal(|ui| {
                            let w = ui.available_width();
                            t::number_field(
                                ui,
                                &mut p.position_px,
                                1..=50,
                                "px around the spot",
                                w,
                            );
                        });
                    });
                    breaks_ui(ui, &mut p.breaks);
                });
            },
        );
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
                                RichText::new("Release page").font(t::regular(13.0)),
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
                    if !release.notes.is_empty() {
                        release_notes(ui, &release.notes);
                    }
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

        let reset_note = RichText::new("Click a key to change it")
            .font(t::regular(12.0))
            .color(t::MUTED);
        t::card(
            ui,
            &t::CARD_PLAIN,
            Some("Hotkeys"),
            Some(reset_note),
            |ui| {
                ui.spacing_mut().interact_size.y = 28.0;
                for action in KeyAction::ALL {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(action.describe())
                                .font(t::regular(13.5))
                                .color(t::TEXT_SOFT),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let waiting = self.rebinding == Some(Rebind::Action(action));
                            let label = if waiting {
                                "Press a key…".to_owned()
                            } else {
                                self.key_label(action)
                            };
                            if t::key_button(ui, &label, waiting).clicked() {
                                if waiting {
                                    self.cancel_rebind();
                                } else {
                                    self.begin_rebind(Rebind::Action(action));
                                }
                            }
                        });
                    });
                }
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Cancel picking a spot")
                            .font(t::regular(13.5))
                            .color(t::TEXT_SOFT),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| t::kbd(ui, "Esc"));
                });
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Work even when another window is focused.")
                            .font(t::regular(12.0))
                            .color(t::MUTED),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let is_default = self.settings.hotkeys == Hotkeys::default();
                        if ui
                            .add_enabled_ui(!is_default, |ui| t::ghost_button(ui, "Reset"))
                            .inner
                            .clicked()
                        {
                            self.settings.hotkeys = Hotkeys::default();
                            self.status = "Hotkeys reset to F6 / F7 / F8".into();
                        }
                    });
                });
            },
        );

        t::card(ui, &t::CARD_PLAIN, Some("Window"), None, |ui| {
            t::switch_row(
                ui,
                &mut self.settings.minimize_to_tray,
                if cfg!(target_os = "macos") {
                    "Minimize to the menu bar"
                } else {
                    "Minimize to the tray (notification area)"
                },
            );
            t::switch_row(
                ui,
                &mut self.settings.show_overlay,
                "Show a status badge while running in the background",
            );
            let before = self.autostart;
            t::switch_row(ui, &mut self.autostart, crate::autostart::SWITCH_LABEL);
            if self.autostart != before {
                match crate::autostart::set(self.autostart) {
                    Ok(()) => {
                        self.status = crate::autostart::changed_message(self.autostart).into();
                    }
                    Err(e) => {
                        self.autostart = before;
                        self.status = format!("Couldn't change that setting: {e}");
                    }
                }
            }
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

/// "What's new" in the update banner: commit headings with their bullet points.
fn release_notes(ui: &mut Ui, notes: &[updater::Note]) {
    ui.add_space(2.0);
    ui.label(
        RichText::new("WHAT'S NEW")
            .font(t::semibold(11.0))
            .color(t::ACCENT_CARD_TEXT),
    );
    egui::ScrollArea::vertical()
        .id_salt("release-notes")
        .max_height(170.0)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for note in notes {
                match note {
                    updater::Note::Heading(h) => {
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(h)
                                .font(t::semibold(13.0))
                                .color(t::TEXT_STRONG),
                        );
                    }
                    updater::Note::Item(text) => {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(RichText::new("•").font(t::regular(12.5)).color(t::ACCENT));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(text)
                                        .font(t::regular(12.5))
                                        .color(t::TEXT_SOFT),
                                )
                                .wrap(),
                            );
                        });
                    }
                }
            }
        });
}

/// The list of steps shown when "Sequence" is selected in the Where card.
fn sequence_editor(ui: &mut Ui, c: &mut ClickerConfig, pick: &mut Option<PickPurpose>) {
    enum Edit {
        Up(usize),
        Down(usize),
        Remove(usize),
    }
    let mut edit = None;
    let n = c.sequence.len();
    if n == 0 {
        ui.label(
            RichText::new(
                "No steps yet. Add a step, then click its spot on screen. \
                 Steps run top to bottom, then start over.",
            )
            .font(t::regular(12.5))
            .color(t::MUTED),
        );
    }
    for (i, step) in c.sequence.iter_mut().enumerate() {
        Frame::new()
            .fill(t::WELL)
            .stroke(egui::Stroke::new(1.0, t::CARD_BORDER))
            .corner_radius(8)
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [20.0, 34.0],
                        egui::Label::new(
                            RichText::new((i + 1).to_string())
                                .font(t::semibold(13.5))
                                .color(t::ACCENT),
                        ),
                    );
                    let w =
                        ((ui.available_width() - 52.0 - 3.0 * 28.0 - 5.0 * 6.0) / 2.0).max(56.0);
                    coord(ui, "X", &mut step.x, w);
                    coord(ui, "Y", &mut step.y, w);
                    if t::ghost_button(ui, "Pick")
                        .on_hover_text("Click the spot on screen")
                        .clicked()
                    {
                        *pick = Some(PickPurpose::Step(i));
                    }
                    ui.add_enabled_ui(i > 0, |ui| {
                        if t::icon_button(ui, Icon::Up, "Move up").clicked() {
                            edit = Some(Edit::Up(i));
                        }
                    });
                    ui.add_enabled_ui(i + 1 < n, |ui| {
                        if t::icon_button(ui, Icon::Down, "Move down").clicked() {
                            edit = Some(Edit::Down(i));
                        }
                    });
                    if t::icon_button(ui, Icon::Remove, "Remove step").clicked() {
                        edit = Some(Edit::Remove(i));
                    }
                });
                ui.horizontal(|ui| {
                    ui.add_space(26.0);
                    let w = ui.available_width() - 12.0;
                    t::segmented(
                        ui,
                        &mut step.button,
                        &[
                            (MouseButton::Left, "Left"),
                            (MouseButton::Right, "Right"),
                            (MouseButton::Middle, "Mid"),
                        ],
                        Some(w * 0.40),
                    );
                    t::segmented(
                        ui,
                        &mut step.double,
                        &[(false, "1×"), (true, "2×")],
                        Some(w * 0.22),
                    );
                    t::number_field(ui, &mut step.wait_ms, 1..=3_600_000, "ms wait", w * 0.38);
                });
            });
    }
    match edit {
        Some(Edit::Up(i)) => c.sequence.swap(i, i - 1),
        Some(Edit::Down(i)) => c.sequence.swap(i, i + 1),
        Some(Edit::Remove(i)) => {
            c.sequence.remove(i);
        }
        None => {}
    }
    ui.horizontal(|ui| {
        if t::ghost_button(ui, "+ Add step")
            .on_hover_text("Then click the spot on screen")
            .clicked()
        {
            *pick = Some(PickPurpose::NewStep);
        }
        if !c.sequence.is_empty() {
            let round_ms: u64 = c.sequence.iter().map(|s| s.wait_ms).sum();
            let steps = c.sequence.len();
            ui.label(
                RichText::new(format!(
                    "{steps} step{} · one round ≈ {:.1} s",
                    if steps == 1 { "" } else { "s" },
                    round_ms as f64 / 1000.0
                ))
                .font(t::regular(12.0))
                .color(t::MUTED),
            );
        }
    });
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

/// "On a break · back in 1:05" (or "42 s" under a minute).
fn on_break(left: Duration) -> String {
    let s = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    if s >= 60 {
        format!("On a break · back in {}:{:02}", s / 60, s % 60)
    } else {
        format!("On a break · back in {s} s")
    }
}

/// The "Take random breaks" switch and its two ranges.
fn breaks_ui(ui: &mut Ui, b: &mut crate::breaks::Breaks) {
    t::switch_row(ui, &mut b.enabled, "Take random breaks");
    ui.add_enabled_ui(b.enabled, |ui| {
        let range = |ui: &mut Ui, label: &str, lo: &mut u32, hi: &mut u32, max: u32, unit: &str| {
            ui.horizontal(|ui| {
                row_label(ui, label);
                let w = (ui.available_width() - 40.0) / 2.0;
                t::number_field(ui, lo, 1..=max, unit, w);
                ui.label(RichText::new("to").font(t::regular(12.0)).color(t::FAINT));
                t::number_field(ui, hi, 1..=max, unit, w);
            });
        };
        range(
            ui,
            "Every",
            &mut b.every_min,
            &mut b.every_max,
            1_440,
            "min",
        );
        range(ui, "For", &mut b.length_min, &mut b.length_max, 3_600, "s");
    });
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
        if self.hide_frames > 0 {
            self.hide_frames -= 1;
            if self.hidden {
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                ctx.request_repaint();
            }
        }
        self.settings.sync_profile();
        self.autosave_settings();
        let profile_keys = self.settings.profile_hotkeys();
        if profile_keys != self.active_profile_keys {
            hooks::set_profile_hotkeys(profile_keys.clone());
            self.active_profile_keys = profile_keys;
        }
        if self.settings.hotkeys != self.active_hotkeys {
            self.active_hotkeys = self.settings.hotkeys;
            hooks::set_hotkeys(self.active_hotkeys);
        }
        self.update_tray();

        let (minimized, focused) = ctx.input(|i| {
            (
                i.viewport().minimized.unwrap_or(false),
                i.viewport().focused.unwrap_or(true),
            )
        });
        let just_minimized = minimized && !self.was_minimized;
        self.was_minimized = minimized;
        if self.settings.minimize_to_tray && just_minimized && !self.hidden {
            self.hidden = true;
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            self.status = if cfg!(target_os = "macos") {
                "Running in the menu bar".into()
            } else {
                "Running in the tray".into()
            };
        }

        if self.offscreen && !self.hidden && !minimized {
            self.offscreen = false;
            // Centre on the monitor; if Windows can't tell which one, fall back
            // to near the top-left of the main one.
            let place = ViewportCommand::center_on_screen(ctx)
                .unwrap_or(ViewportCommand::OuterPosition(egui::pos2(120.0, 80.0)));
            ctx.send_viewport_cmd(place);
        }

        let busy = self.activity().is_some();
        if busy {
            ctx.request_repaint_after(Duration::from_millis(if self.hidden || minimized {
                250
            } else {
                100
            }));
        }
        // Keep `ui` (and so the overlay) running while the window is hidden.
        if busy && self.settings.show_overlay && (self.hidden || minimized || !focused) {
            ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let (minimized, focused) = ctx.input(|i| {
            (
                i.viewport().minimized.unwrap_or(false),
                i.viewport().focused.unwrap_or(true),
            )
        });
        if self.settings.show_overlay && (self.hidden || minimized || !focused) {
            self.overlay(&ctx);
        }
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
        self.settings.sync_profile();
        self.settings.save();
        tray::remove();
    }
}
