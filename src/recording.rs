//! Recorded mouse macros: data format, clean-up and playback.

use crate::input::{self, MouseButton};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::worker::{Progress, sleep_until};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Action {
    Move {
        x: i32,
        y: i32,
    },
    Down {
        button: MouseButton,
        x: i32,
        y: i32,
    },
    Up {
        button: MouseButton,
        x: i32,
        y: i32,
    },
    Wheel {
        x: i32,
        y: i32,
        delta: i32,
        horizontal: bool,
    },
}

impl Action {
    pub fn pos(&self) -> (i32, i32) {
        match *self {
            Action::Move { x, y }
            | Action::Down { x, y, .. }
            | Action::Up { x, y, .. }
            | Action::Wheel { x, y, .. } => (x, y),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// Milliseconds since the start of the recording.
    pub t_ms: u64,
    #[serde(flatten)]
    pub action: Action,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Recording {
    pub format: u32,
    pub events: Vec<Event>,
}

/// Mouse moves closer together than this are merged while recording.
const MOVE_COALESCE_MS: u64 = 4;

impl Recording {
    pub fn duration_ms(&self) -> u64 {
        self.events.last().map_or(0, |e| e.t_ms)
    }

    pub fn clicks(&self) -> usize {
        self.events
            .iter()
            .filter(|e| matches!(e.action, Action::Down { .. }))
            .count()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string(self).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| e.to_string())
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let data = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        serde_json::from_str(&data).map_err(|e| format!("Not a VibeClicker recording: {e}"))
    }

    /// Append an event while recording. Mouse moves are thinned out to roughly
    /// one every `MOVE_COALESCE_MS`: a new move replaces the previous move if
    /// that one came less than `MOVE_COALESCE_MS` after the event before it.
    pub fn push(&mut self, ev: Event) {
        let n = self.events.len();
        if matches!(ev.action, Action::Move { .. })
            && n >= 2
            && matches!(self.events[n - 1].action, Action::Move { .. })
            && ev.t_ms.saturating_sub(self.events[n - 2].t_ms) < MOVE_COALESCE_MS
        {
            self.events[n - 1] = ev;
            return;
        }
        self.events.push(ev);
    }

    /// Clean up a raw capture:
    /// * if recording was stopped with the on-screen button, drop that final click;
    /// * drop button releases whose press happened before recording started;
    /// * release any button still held at the end;
    /// * trim idle time before the first event.
    pub fn finish(mut self, stopped_by_ui_click: bool) -> Self {
        if stopped_by_ui_click
            && let Some(i) = self
                .events
                .iter()
                .rposition(|e| matches!(e.action, Action::Down { .. }))
        {
            self.events.truncate(i);
        }

        let mut held: HashSet<MouseButton> = HashSet::new();
        self.events.retain(|e| match e.action {
            Action::Down { button, .. } => {
                held.insert(button);
                true
            }
            Action::Up { button, .. } => held.remove(&button),
            _ => true,
        });
        if let Some(last) = self.events.last().copied() {
            let (x, y) = last.action.pos();
            let mut still_held: Vec<_> = held.into_iter().collect();
            still_held.sort_by_key(|b| b.label());
            for button in still_held {
                self.events.push(Event {
                    t_ms: last.t_ms,
                    action: Action::Up { button, x, y },
                });
            }
        }

        if let Some(first) = self.events.first().map(|e| e.t_ms) {
            for e in &mut self.events {
                e.t_ms -= first;
            }
        }
        self.format = 1;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Repeat {
    Once,
    Times,
    Forever,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackConfig {
    pub speed: f32,
    pub repeat: Repeat,
    pub times: u32,
    pub loop_delay_ms: u64,
    pub stop_on_mouse_move: bool,
}

impl Default for PlaybackConfig {
    fn default() -> Self {
        Self {
            speed: 1.0,
            repeat: Repeat::Once,
            times: 3,
            loop_delay_ms: 500,
            stop_on_mouse_move: true,
        }
    }
}

/// If the user moves the mouse further than this from where playback put it,
/// playback stops.
const MOVE_TOLERANCE_PX: f64 = 12.0;

/// Runs on a worker thread until done or `progress.stop` is set.
pub fn play(rec: &Recording, cfg: &PlaybackConfig, progress: &Progress) {
    if rec.events.is_empty() {
        progress.finish("Nothing to play: the recording is empty.");
        return;
    }
    let speed = cfg.speed.clamp(0.1, 10.0) as f64;
    let loops = match cfg.repeat {
        Repeat::Once => Some(1),
        Repeat::Times => Some(cfg.times.max(1)),
        Repeat::Forever => None,
    };

    let mut held: HashSet<MouseButton> = HashSet::new();
    let mut expected: Option<(i32, i32)> = None;
    let mut loop_no: u32 = 0;
    let mut end_msg = String::from("Playback finished.");

    'outer: loop {
        if loops.is_some_and(|n| loop_no >= n) {
            break;
        }
        if loop_no > 0
            && !sleep_until(
                Instant::now() + Duration::from_millis(cfg.loop_delay_ms),
                &progress.stop,
            )
        {
            end_msg = "Playback stopped.".into();
            break;
        }

        let start = Instant::now();
        for ev in &rec.events {
            let at = start + Duration::from_secs_f64(ev.t_ms as f64 / 1000.0 / speed);
            if !sleep_until(at, &progress.stop) {
                end_msg = "Playback stopped.".into();
                break 'outer;
            }
            if cfg.stop_on_mouse_move
                && let Some(p) = expected
                && input::distance(input::cursor_pos(), p) > MOVE_TOLERANCE_PX
            {
                end_msg = "Playback stopped: you moved the mouse.".into();
                break 'outer;
            }

            let (x, y) = ev.action.pos();
            input::move_to(x, y);
            expected = Some((x, y));
            match ev.action {
                Action::Move { .. } => {}
                Action::Down { button, .. } => {
                    input::button(button, true);
                    held.insert(button);
                }
                Action::Up { button, .. } => {
                    input::button(button, false);
                    held.remove(&button);
                }
                Action::Wheel {
                    delta, horizontal, ..
                } => input::wheel(delta, horizontal),
            }
        }
        loop_no += 1;
        progress.count.store(loop_no as u64, Ordering::Relaxed);
        progress.repaint();
    }

    // Never leave a button stuck down (e.g. stopped in the middle of a drag).
    for b in held {
        input::button(b, false);
    }
    progress.finish(&end_msg);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(t_ms: u64, action: Action) -> Event {
        Event { t_ms, action }
    }

    #[test]
    fn finish_drops_stop_click_orphans_and_idle() {
        let mut r = Recording::default();
        // Release of the "Record" button click that started the recording.
        r.push(ev(
            100,
            Action::Up {
                button: MouseButton::Left,
                x: 0,
                y: 0,
            },
        ));
        r.push(ev(500, Action::Move { x: 10, y: 10 }));
        r.push(ev(
            600,
            Action::Down {
                button: MouseButton::Left,
                x: 10,
                y: 10,
            },
        ));
        r.push(ev(
            650,
            Action::Up {
                button: MouseButton::Left,
                x: 10,
                y: 10,
            },
        ));
        r.push(ev(900, Action::Move { x: 50, y: 50 }));
        // Click on the "Stop" button.
        r.push(ev(
            1000,
            Action::Down {
                button: MouseButton::Left,
                x: 50,
                y: 50,
            },
        ));

        let r = r.finish(true);
        assert_eq!(r.events.len(), 4);
        assert_eq!(r.events[0].t_ms, 0);
        assert_eq!(r.events[0].action, Action::Move { x: 10, y: 10 });
        assert_eq!(r.duration_ms(), 400);
        assert_eq!(r.clicks(), 1);
    }

    #[test]
    fn finish_releases_held_buttons() {
        let mut r = Recording::default();
        r.push(ev(
            0,
            Action::Down {
                button: MouseButton::Right,
                x: 1,
                y: 2,
            },
        ));
        r.push(ev(50, Action::Move { x: 5, y: 5 }));
        let r = r.finish(false);
        assert_eq!(
            r.events.last().unwrap().action,
            Action::Up {
                button: MouseButton::Right,
                x: 5,
                y: 5
            }
        );
    }

    #[test]
    fn rapid_moves_are_coalesced() {
        let mut r = Recording::default();
        r.push(ev(0, Action::Move { x: 0, y: 0 }));
        r.push(ev(10, Action::Move { x: 1, y: 1 }));
        r.push(ev(11, Action::Move { x: 2, y: 2 }));
        r.push(ev(12, Action::Move { x: 3, y: 3 }));
        assert_eq!(r.events.len(), 3);
        assert_eq!(r.events[2].action, Action::Move { x: 3, y: 3 });

        // A long continuous drag keeps its path (about one point per 4 ms).
        let mut r = Recording::default();
        for t in 0..100 {
            r.push(ev(t, Action::Move { x: t as i32, y: 0 }));
        }
        assert!(r.events.len() >= 25, "kept {}", r.events.len());
    }

    #[test]
    fn json_roundtrip() {
        let mut r = Recording::default();
        r.push(ev(
            5,
            Action::Wheel {
                x: 1,
                y: 2,
                delta: -120,
                horizontal: false,
            },
        ));
        let r = r.finish(false);
        let json = serde_json::to_string(&r).unwrap();
        assert!(json.contains("\"type\":\"Wheel\""));
        let back: Recording = serde_json::from_str(&json).unwrap();
        assert_eq!(back, r);
    }
}
