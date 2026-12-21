//! The classic auto clicker.

use crate::input::{self, MouseButton};
use crate::worker::{Progress, sleep_until};
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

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
    pub double_click: bool,
    pub interval: Interval,
    pub fixed_ms: u64,
    pub random_min_ms: u64,
    pub random_max_ms: u64,
    pub target: Target,
    pub point: (i32, i32),
    pub area: Rect,
    /// Stop after `limit` clicks instead of running until stopped.
    pub limit_enabled: bool,
    pub limit: u64,
    pub stop_on_mouse_move: bool,
}

impl Default for ClickerConfig {
    fn default() -> Self {
        Self {
            button: MouseButton::Left,
            double_click: false,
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
        }
    }
}

impl ClickerConfig {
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
            Target::Point => Some(self.point),
            Target::Area => Some(self.area.random_point()),
        }
    }
}

const MOVE_TOLERANCE_PX: f64 = 8.0;

/// Runs on a worker thread until done or `progress.stop` is set.
pub fn run(cfg: &ClickerConfig, progress: &Progress) {
    let mut placed_at: Option<(i32, i32)> = None;
    let mut next_click = Instant::now();
    let mut done: u64 = 0;

    loop {
        if cfg.limit_enabled && done >= cfg.limit {
            progress.finish(&format!("Done: {done} clicks."));
            return;
        }
        if !sleep_until(next_click, &progress.stop) {
            progress.finish(&format!("Stopped after {done} clicks."));
            return;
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
        input::click(cfg.button, cfg.double_click);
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
