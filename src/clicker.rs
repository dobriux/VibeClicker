//! The classic auto clicker.

use crate::breaks::{self, BreakClock, Breaks};
use crate::input::{self, MouseButton};
use crate::worker::{Progress, Wait, wait};
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClickKind {
    #[default]
    Single,
    Double,
    /// Press the button and keep it down until stopped.
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Interval {
    Fixed,
    Random,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    /// Click wherever the cursor is.
    Cursor,
    /// Click one fixed spot.
    Point,
    /// Click a random spot inside a rectangle.
    Area,
    /// Click a list of spots in order, each with its own button and wait.
    Sequence,
}

/// One click in a sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Step {
    pub x: i32,
    pub y: i32,
    pub button: MouseButton,
    pub double: bool,
    /// Pause after this click before the next step.
    pub wait_ms: u64,
}

impl Default for Step {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            button: MouseButton::Left,
            double: false,
            wait_ms: 500,
        }
    }
}

impl Step {
    /// A new step at (x, y) that copies the button and wait of `like`, so
    /// building a list of similar steps needs no retyping.
    pub fn at(x: i32, y: i32, like: Option<&Step>) -> Self {
        let base = like.copied().unwrap_or_default();
        Self { x, y, ..base }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x1: i32,
    pub y1: i32,
    pub x2: i32,
    pub y2: i32,
}

impl Rect {
    pub fn normalized(self) -> Rect {
        Rect {
            x1: self.x1.min(self.x2),
            y1: self.y1.min(self.y2),
            x2: self.x1.max(self.x2),
            y2: self.y1.max(self.y2),
        }
    }

    pub fn random_point(self) -> (i32, i32) {
        let r = self.normalized();
        (
            rand::random_range(r.x1..=r.x2),
            rand::random_range(r.y1..=r.y2),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClickerConfig {
    pub button: MouseButton,
    pub kind: ClickKind,
    pub interval: Interval,
    pub fixed_ms: u64,
    pub random_min_ms: u64,
    pub random_max_ms: u64,
    pub target: Target,
    pub point: (i32, i32),
    pub area: Rect,
    /// Stop after `limit` clicks instead of running until stopped.
    pub limit_enabled: bool,
    /// Clicks, or whole rounds through the list for a sequence.
    pub limit: u64,
    pub stop_on_mouse_move: bool,
    /// Humanize: land each click at a random spot within `jitter_px` of the fixed spot.
    pub jitter_enabled: bool,
    pub jitter_px: u32,
    /// Humanize: hold the button down for a random time instead of an instant tap.
    pub hold_random: bool,
    pub hold_min_ms: u64,
    pub hold_max_ms: u64,
    pub sequence: Vec<Step>,
    /// Humanize: vary each sequence wait by up to ± this percent.
    pub wait_jitter_enabled: bool,
    pub wait_jitter_pct: u32,
    /// Stop after `time_limit_min` minutes, in any mode.
    pub time_limit_enabled: bool,
    pub time_limit_min: u64,
    /// Every so often, stop for a while.
    pub breaks: Breaks,
    /// Settings from before v0.1.5 had `"double_click": true` instead of `kind`.
    /// Read only; see [`ClickerConfig::migrate`].
    #[serde(rename = "double_click", skip_serializing)]
    legacy_double_click: bool,
}

impl Default for ClickerConfig {
    fn default() -> Self {
        Self {
            button: MouseButton::Left,
            kind: ClickKind::Single,
            interval: Interval::Fixed,
            fixed_ms: 100,
            random_min_ms: 80,
            random_max_ms: 150,
            target: Target::Cursor,
            point: (500, 500),
            area: Rect {
                x1: 400,
                y1: 400,
                x2: 600,
                y2: 600,
            },
            limit_enabled: false,
            limit: 100,
            stop_on_mouse_move: true,
            jitter_enabled: false,
            jitter_px: 4,
            hold_random: false,
            hold_min_ms: 40,
            hold_max_ms: 90,
            sequence: Vec::new(),
            wait_jitter_enabled: false,
            wait_jitter_pct: 20,
            time_limit_enabled: false,
            time_limit_min: 30,
            breaks: Breaks::default(),
            legacy_double_click: false,
        }
    }
}

impl ClickerConfig {
    /// Carry settings saved by older versions over to the current fields.
    pub fn migrate(&mut self) {
        if std::mem::take(&mut self.legacy_double_click) && self.kind == ClickKind::Single {
            self.kind = ClickKind::Double;
        }
    }

    pub fn next_delay(&self) -> Duration {
        let ms = match self.interval {
            Interval::Fixed => self.fixed_ms,
            Interval::Random => {
                let (a, b) = (
                    self.random_min_ms.min(self.random_max_ms),
                    self.random_min_ms.max(self.random_max_ms),
                );
                rand::random_range(a..=b)
            }
        };
        Duration::from_millis(ms.max(1))
    }

    fn next_target(&self) -> Option<(i32, i32)> {
        match self.target {
            Target::Cursor => None,
            Target::Point if self.jitter_enabled => Some(jitter(self.point, self.jitter_px)),
            Target::Point => Some(self.point),
            Target::Area => Some(self.area.random_point()),
            // Each step has its own spot; see `run_sequence`.
            Target::Sequence => None,
        }
    }

    /// Where to click for `step`, with the Humanize offset if it is on.
    pub fn step_target(&self, step: &Step) -> (i32, i32) {
        if self.jitter_enabled {
            jitter((step.x, step.y), self.jitter_px)
        } else {
            (step.x, step.y)
        }
    }

    /// How long to wait after `step`, varied by the Humanize setting.
    pub fn step_wait(&self, step: &Step) -> Duration {
        let ms = if self.wait_jitter_enabled {
            vary_wait(step.wait_ms, self.wait_jitter_pct)
        } else {
            step.wait_ms
        };
        Duration::from_millis(ms.max(1))
    }

    /// When the run should end because of the time limit, if one is set.
    pub fn deadline(&self, start: Instant) -> Option<Instant> {
        self.time_limit_enabled
            .then(|| start + Duration::from_secs(self.time_limit_min.max(1) * 60))
    }

    /// Whether Hold mode applies (a sequence always clicks).
    pub fn holds(&self) -> bool {
        self.kind == ClickKind::Hold && self.target != Target::Sequence
    }

    /// How long to keep the button down for one click.
    pub fn hold_time(&self) -> Duration {
        if !self.hold_random {
            return Duration::ZERO;
        }
        let (a, b) = (
            self.hold_min_ms.min(self.hold_max_ms),
            self.hold_min_ms.max(self.hold_max_ms),
        );
        Duration::from_millis(rand::random_range(a..=b))
    }
}

/// A random point within `radius` px of `p`, evenly spread over the disc.
pub fn jitter(p: (i32, i32), radius: u32) -> (i32, i32) {
    if radius == 0 {
        return p;
    }
    let r = radius as f64 * rand::random_range(0.0f64..=1.0).sqrt();
    let a = rand::random_range(0.0..std::f64::consts::TAU);
    (
        p.0 + (r * a.cos()).round() as i32,
        p.1 + (r * a.sin()).round() as i32,
    )
}

/// `ms` changed by a random amount of up to ± `pct` percent (capped at 90%).
pub fn vary_wait(ms: u64, pct: u32) -> u64 {
    let delta = ms * u64::from(pct.min(90)) / 100;
    if delta == 0 {
        return ms;
    }
    rand::random_range(ms - delta..=ms + delta).max(1)
}

/// Wait until next, then take a break first if one is due.
fn wait_then_break(
    next: Instant,
    end: Option<Instant>,
    progress: &Progress,
    clock: &mut BreakClock,
) -> Wait {
    match wait(next, end, &progress.stop) {
        Wait::Go => clock.take_if_due(progress, end).unwrap_or(Wait::Go),
        other => other,
    }
}

/// Press and release, holding for `hold`.
fn press(button: input::MouseButton, hold: Duration) {
    input::button(button, true);
    if !hold.is_zero() {
        std::thread::sleep(hold);
    }
    input::button(button, false);
}

fn click_once(cfg: &ClickerConfig) {
    click_with(cfg, cfg.button, cfg.kind == ClickKind::Double);
}

fn click_with(cfg: &ClickerConfig, button: MouseButton, double: bool) {
    press(button, cfg.hold_time());
    if double {
        if cfg.hold_random {
            // A human double-click has a short, uneven gap.
            std::thread::sleep(Duration::from_millis(rand::random_range(45..=110)));
        }
        press(button, cfg.hold_time());
    }
}

const MOVE_TOLERANCE_PX: f64 = 8.0;

/// Hold mode: press once and keep the button down until stopped.
fn run_hold(cfg: &ClickerConfig, progress: &Progress) {
    let placed_at = cfg.next_target().inspect(|&(x, y)| input::move_to(x, y));
    input::button(cfg.button, true);
    let start = Instant::now();
    let end = cfg.deadline(start);
    let mut clock = BreakClock::new(&cfg.breaks, start);
    let mut down = true;
    let msg = loop {
        match wait(
            Instant::now() + Duration::from_millis(50),
            end,
            &progress.stop,
        ) {
            Wait::Go => {}
            Wait::Stopped => break "Released.".to_owned(),
            Wait::TimeUp => break "Time's up, released.".to_owned(),
        }
        if clock.due_now() {
            // A break: let go, rest, then press again in the same place.
            input::button(cfg.button, false);
            down = false;
            match clock.take_if_due(progress, end).unwrap_or(Wait::Go) {
                Wait::Go => {}
                Wait::Stopped => break "Released.".to_owned(),
                Wait::TimeUp => break "Time's up, released.".to_owned(),
            }
        }
        if cfg.stop_on_mouse_move
            && let Some(p) = placed_at
            && input::distance(input::cursor_pos(), p) > MOVE_TOLERANCE_PX
        {
            break "Released: you moved the mouse.".to_owned();
        }
        if !down {
            input::button(cfg.button, true);
            down = true;
        }
        progress
            .count
            .store(start.elapsed().as_secs(), Ordering::Relaxed);
        progress.repaint();
    };
    if down {
        input::button(cfg.button, false);
    }
    progress.finish(&format!(
        "{msg} Held for {:.1} s{}.",
        start.elapsed().as_secs_f64(),
        breaks::summary(clock.taken)
    ));
}

/// Sequence mode: click each step in order, wait, and start over.
fn run_sequence(cfg: &ClickerConfig, progress: &Progress) {
    if cfg.sequence.is_empty() {
        progress.finish("Add at least one step to the sequence first.");
        return;
    }
    let plural = |n: u64| if n == 1 { "" } else { "s" };
    let mut clicks: u64 = 0;
    let mut rounds: u64 = 0;
    let mut placed_at: Option<(i32, i32)> = None;
    let mut next_click = Instant::now();
    let end = cfg.deadline(next_click);
    let mut clock = BreakClock::new(&cfg.breaks, next_click);
    loop {
        if cfg.limit_enabled && rounds >= cfg.limit {
            progress.finish(&format!(
                "Done: {rounds} round{} ({clicks} clicks{}).",
                plural(rounds),
                breaks::summary(clock.taken)
            ));
            return;
        }
        for step in &cfg.sequence {
            match wait_then_break(next_click, end, progress, &mut clock) {
                Wait::Go => {}
                Wait::Stopped => {
                    progress.finish(&format!(
                        "Stopped after {rounds} full round{} ({clicks} clicks{}).",
                        plural(rounds),
                        breaks::summary(clock.taken)
                    ));
                    return;
                }
                Wait::TimeUp => {
                    progress.finish(&format!(
                        "Time's up: {rounds} full round{} ({clicks} clicks{}).",
                        plural(rounds),
                        breaks::summary(clock.taken)
                    ));
                    return;
                }
            }
            if cfg.stop_on_mouse_move
                && let Some(p) = placed_at
                && input::distance(input::cursor_pos(), p) > MOVE_TOLERANCE_PX
            {
                progress.finish(&format!(
                    "Stopped after {clicks} clicks: you moved the mouse."
                ));
                return;
            }
            let (x, y) = cfg.step_target(step);
            input::move_to(x, y);
            placed_at = Some((x, y));
            click_with(cfg, step.button, step.double);
            clicks += 1;
            progress.count.store(clicks, Ordering::Relaxed);
            progress.repaint();
            next_click = (next_click + cfg.step_wait(step)).max(Instant::now());
        }
        rounds += 1;
    }
}

/// Runs on a worker thread until done or `progress.stop` is set.
pub fn run(cfg: &ClickerConfig, progress: &Progress) {
    if cfg.target == Target::Sequence {
        run_sequence(cfg, progress);
        return;
    }
    if cfg.holds() {
        run_hold(cfg, progress);
        return;
    }
    let mut placed_at: Option<(i32, i32)> = None;
    let mut next_click = Instant::now();
    let end = cfg.deadline(next_click);
    let mut done: u64 = 0;
    let mut clock = BreakClock::new(&cfg.breaks, next_click);

    loop {
        if cfg.limit_enabled && done >= cfg.limit {
            progress.finish(&format!(
                "Done: {done} clicks{}.",
                breaks::summary(clock.taken)
            ));
            return;
        }
        match wait_then_break(next_click, end, progress, &mut clock) {
            Wait::Go => {}
            Wait::Stopped => {
                progress.finish(&format!(
                    "Stopped after {done} clicks{}.",
                    breaks::summary(clock.taken)
                ));
                return;
            }
            Wait::TimeUp => {
                progress.finish(&format!(
                    "Time's up: {done} clicks{}.",
                    breaks::summary(clock.taken)
                ));
                return;
            }
        }
        if cfg.stop_on_mouse_move
            && let Some(p) = placed_at
            && input::distance(input::cursor_pos(), p) > MOVE_TOLERANCE_PX
        {
            progress.finish(&format!(
                "Stopped after {done} clicks: you moved the mouse."
            ));
            return;
        }

        if let Some((x, y)) = cfg.next_target() {
            input::move_to(x, y);
            placed_at = Some((x, y));
        }
        click_once(cfg);
        done += 1;
        progress.count.store(done, Ordering::Relaxed);
        progress.repaint();

        // Schedule from the previous deadline so timing doesn't drift,
        // but never try to "catch up" after a long stall.
        next_click = (next_click + cfg.next_delay()).max(Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn random_delay_stays_in_range() {
        let cfg = ClickerConfig {
            interval: Interval::Random,
            random_min_ms: 150, // deliberately swapped
            random_max_ms: 80,
            ..Default::default()
        };
        for _ in 0..1000 {
            let d = cfg.next_delay().as_millis();
            assert!((80..=150).contains(&d), "{d}");
        }
    }

    #[test]
    fn varied_wait_stays_in_range() {
        assert_eq!(vary_wait(1000, 0), 1000);
        for _ in 0..1000 {
            let ms = vary_wait(1000, 20);
            assert!((800..=1200).contains(&ms), "{ms}");
        }
        // Capped at ±90% so a wait never drops to zero.
        for _ in 0..1000 {
            assert!(vary_wait(100, 500) >= 10);
        }
    }

    #[test]
    fn step_wait_uses_jitter_only_when_on() {
        let mut cfg = ClickerConfig::default();
        let step = Step::at(0, 0, None);
        assert_eq!(cfg.step_wait(&step), Duration::from_millis(500));
        cfg.wait_jitter_enabled = true;
        cfg.wait_jitter_pct = 10;
        for _ in 0..200 {
            let ms = cfg.step_wait(&step).as_millis();
            assert!((450..=550).contains(&ms), "{ms}");
        }
    }

    #[test]
    fn deadline_only_when_enabled() {
        let mut cfg = ClickerConfig::default();
        let t = Instant::now();
        assert_eq!(cfg.deadline(t), None);
        cfg.time_limit_enabled = true;
        cfg.time_limit_min = 2;
        assert_eq!(cfg.deadline(t), Some(t + Duration::from_secs(120)));
    }

    #[test]
    fn wait_ends_early_at_time_limit_or_stop() {
        let stop = AtomicBool::new(false);
        let now = Instant::now();
        let far = now + Duration::from_secs(5);
        assert_eq!(
            wait(far, Some(now + Duration::from_millis(20)), &stop),
            Wait::TimeUp
        );
        assert!(now.elapsed() < Duration::from_secs(1));
        assert_eq!(wait(Instant::now(), None, &stop), Wait::Go);
        stop.store(true, Ordering::SeqCst);
        assert_eq!(wait(far, None, &stop), Wait::Stopped);
    }

    #[test]
    fn new_step_copies_button_and_wait() {
        let first = Step {
            x: 1,
            y: 2,
            button: MouseButton::Right,
            double: true,
            wait_ms: 1200,
        };
        let next = Step::at(50, 60, Some(&first));
        assert_eq!((next.x, next.y), (50, 60));
        assert_eq!(next.button, MouseButton::Right);
        assert!(next.double);
        assert_eq!(next.wait_ms, 1200);
        assert_eq!(Step::at(5, 6, None).wait_ms, Step::default().wait_ms);
    }

    #[test]
    fn sequence_never_holds_and_jitters_each_step() {
        let mut cfg = ClickerConfig {
            target: Target::Sequence,
            kind: ClickKind::Hold,
            ..Default::default()
        };
        assert!(!cfg.holds());
        let step = Step::at(300, 400, None);
        assert_eq!(cfg.step_target(&step), (300, 400));
        cfg.jitter_enabled = true;
        cfg.jitter_px = 3;
        for _ in 0..500 {
            let p = cfg.step_target(&step);
            assert!(input::distance(p, (300, 400)) <= 3.75, "{p:?}");
        }
    }

    #[test]
    fn old_settings_without_sequence_load() {
        let cfg: ClickerConfig = serde_json::from_str(r#"{"target": "Point"}"#).unwrap();
        assert!(cfg.sequence.is_empty());
        assert_eq!(cfg.target, Target::Point);
    }

    #[test]
    fn jitter_stays_within_radius() {
        for _ in 0..2000 {
            let p = jitter((100, 200), 5);
            assert!(input::distance(p, (100, 200)) <= 5.0 + 0.75, "{p:?}");
        }
        assert_eq!(jitter((7, 8), 0), (7, 8));
    }

    #[test]
    fn hold_time_in_range_or_zero() {
        let mut cfg = ClickerConfig::default();
        assert_eq!(cfg.hold_time(), Duration::ZERO);
        cfg.hold_random = true;
        cfg.hold_min_ms = 90;
        cfg.hold_max_ms = 40;
        for _ in 0..500 {
            let ms = cfg.hold_time().as_millis();
            assert!((40..=90).contains(&ms), "{ms}");
        }
    }

    #[test]
    fn random_point_stays_in_area() {
        let r = Rect {
            x1: 300,
            y1: 50,
            x2: 100,
            y2: 60,
        };
        for _ in 0..1000 {
            let (x, y) = r.random_point();
            assert!((100..=300).contains(&x) && (50..=60).contains(&y));
        }
    }
}
