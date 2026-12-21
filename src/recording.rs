//! Recorded mouse macros: data format, clean-up and playback.

use crate::input::{self, MouseButton};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::breaks::{self, BreakClock, Breaks};
use crate::worker::{Progress, Wait, sleep_until};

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
    /// Play each repeat a little quicker or slower, and vary each pause.
    pub vary_timing: bool,
    /// Up to this many percent quicker or slower.
    pub timing_pct: u32,
    /// Shift where each click lands by a few px (the path follows smoothly).
    pub vary_position: bool,
    pub position_px: u32,
    /// Every so often, stop for a while (only between clicks and drags).
    pub breaks: Breaks,
}

impl Default for PlaybackConfig {
    fn default() -> Self {
        Self {
            speed: 1.0,
            repeat: Repeat::Once,
            times: 3,
            loop_delay_ms: 500,
            stop_on_mouse_move: true,
            vary_timing: false,
            timing_pct: 15,
            vary_position: false,
            position_px: 3,
            breaks: Breaks::default(),
        }
    }
}

impl PlaybackConfig {
    pub fn humanizes(&self) -> bool {
        self.vary_timing || self.vary_position
    }
}

/// Gaps at least this long count as pauses and get their own random length;
/// shorter gaps (the steady stream of mouse moves) follow the repeat's tempo.
const PAUSE_MS: u64 = 40;

/// A random value in -x..=x.
fn spread(x: f64) -> f64 {
    if x <= 0.0 {
        0.0
    } else {
        rand::random_range(-x..=x)
    }
}

/// One varied run-through of a recording, for less robotic playback.
///
/// * Timing: the whole repeat plays up to ±pct/2 quicker or slower, and each
///   pause of PAUSE_MS or more is stretched or shortened by up to ±pct on
///   its own. The order of events never changes.
/// * Position: each click or drag gets its own random offset within the
///   radius and keeps it while a button is held, so drags keep their shape.
///   Moves in between glide from one offset to the next.
pub fn humanize(events: &[Event], cfg: &PlaybackConfig) -> Vec<Event> {
    let pct = if cfg.vary_timing {
        f64::from(cfg.timing_pct.min(50)) / 100.0
    } else {
        0.0
    };
    let radius = if cfg.vary_position {
        cfg.position_px.min(50)
    } else {
        0
    };

    // Offsets: fixed for every event from a press until all buttons are up.
    let mut fixed: Vec<Option<(f64, f64)>> = vec![None; events.len()];
    let mut held: HashSet<MouseButton> = HashSet::new();
    let mut current = (0.0, 0.0);
    for (i, ev) in events.iter().enumerate() {
        match ev.action {
            Action::Down { button, .. } => {
                if held.is_empty() {
                    let (dx, dy) = crate::clicker::jitter((0, 0), radius);
                    current = (f64::from(dx), f64::from(dy));
                }
                held.insert(button);
                fixed[i] = Some(current);
            }
            Action::Up { button, .. } => {
                if held.remove(&button) || !held.is_empty() {
                    fixed[i] = Some(current);
                }
            }
            _ if !held.is_empty() => fixed[i] = Some(current),
            _ => {}
        }
    }
    // Everything else glides between the nearest fixed events around it.
    let keys: Vec<usize> = (0..events.len()).filter(|&i| fixed[i].is_some()).collect();
    let lone = {
        let (dx, dy) = crate::clicker::jitter((0, 0), radius);
        (f64::from(dx), f64::from(dy))
    };
    let mut k = 0;
    let mut offsets = Vec::with_capacity(events.len());
    for (i, ev) in events.iter().enumerate() {
        if let Some(o) = fixed[i] {
            offsets.push(o);
            continue;
        }
        while k < keys.len() && keys[k] < i {
            k += 1;
        }
        let before = k.checked_sub(1).map(|j| keys[j]);
        let after = keys.get(k).copied();
        offsets.push(match (before, after) {
            (None, None) => lone,
            (Some(b), None) => fixed[b].unwrap(),
            (None, Some(a)) => fixed[a].unwrap(),
            (Some(b), Some(a)) => {
                let (tb, ta) = (events[b].t_ms as f64, events[a].t_ms as f64);
                let f = if ta > tb {
                    (ev.t_ms as f64 - tb) / (ta - tb)
                } else {
                    0.0
                };
                let (ob, oa) = (fixed[b].unwrap(), fixed[a].unwrap());
                (ob.0 + (oa.0 - ob.0) * f, ob.1 + (oa.1 - ob.1) * f)
            }
        });
    }

    let tempo = 1.0 + spread(pct / 2.0);
    let mut prev = 0;
    let mut t = 0.0;
    events
        .iter()
        .zip(offsets)
        .map(|(ev, (dx, dy))| {
            let gap = ev.t_ms.saturating_sub(prev);
            prev = ev.t_ms;
            let factor = if gap >= PAUSE_MS {
                1.0 + spread(pct)
            } else {
                tempo
            };
            t += gap as f64 * factor;
            let (dx, dy) = (dx.round() as i32, dy.round() as i32);
            let action = match ev.action {
                Action::Move { x, y } => Action::Move {
                    x: x + dx,
                    y: y + dy,
                },
                Action::Down { button, x, y } => Action::Down {
                    button,
                    x: x + dx,
                    y: y + dy,
                },
                Action::Up { button, x, y } => Action::Up {
                    button,
                    x: x + dx,
                    y: y + dy,
                },
                Action::Wheel {
                    x,
                    y,
                    delta,
                    horizontal,
                } => Action::Wheel {
                    x: x + dx,
                    y: y + dy,
                    delta,
                    horizontal,
                },
            };
            Event {
                t_ms: t.round() as u64,
                action,
            }
        })
        .collect()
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
    let mut clock = BreakClock::new(&cfg.breaks, Instant::now());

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

        let varied;
        let events = if cfg.humanizes() {
            varied = humanize(&rec.events, cfg);
            &varied
        } else {
            &rec.events
        };
        let mut start = Instant::now();
        for ev in events {
            // Breaks only fall between clicks and drags, never in the middle.
            if held.is_empty() && clock.due_now() {
                let rest_from = Instant::now();
                if clock.take_if_due(progress, None) == Some(Wait::Stopped) {
                    end_msg = "Playback stopped.".into();
                    break 'outer;
                }
                start += rest_from.elapsed();
            }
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
    progress.finish(&format!(
        "{}{}.",
        end_msg.trim_end_matches('.'),
        breaks::summary(clock.taken)
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Moves, a click, a pause, a drag, then more moves.
    fn sample() -> Vec<Event> {
        let l = MouseButton::Left;
        vec![
            ev(0, Action::Move { x: 0, y: 0 }),
            ev(8, Action::Move { x: 10, y: 0 }),
            ev(
                16,
                Action::Down {
                    button: l,
                    x: 20,
                    y: 0,
                },
            ),
            ev(
                90,
                Action::Up {
                    button: l,
                    x: 20,
                    y: 0,
                },
            ),
            ev(600, Action::Move { x: 30, y: 10 }),
            ev(
                610,
                Action::Down {
                    button: l,
                    x: 40,
                    y: 10,
                },
            ),
            ev(620, Action::Move { x: 60, y: 30 }),
            ev(630, Action::Move { x: 80, y: 50 }),
            ev(
                700,
                Action::Up {
                    button: l,
                    x: 80,
                    y: 50,
                },
            ),
            ev(1500, Action::Move { x: 100, y: 100 }),
        ]
    }

    #[test]
    fn humanize_off_changes_nothing() {
        let cfg = PlaybackConfig::default();
        assert!(!cfg.humanizes());
        assert_eq!(humanize(&sample(), &cfg), sample());
    }

    #[test]
    fn humanized_timing_keeps_order_and_bounds() {
        let cfg = PlaybackConfig {
            vary_timing: true,
            timing_pct: 20,
            ..Default::default()
        };
        let orig = sample();
        for _ in 0..200 {
            let h = humanize(&orig, &cfg);
            assert_eq!(h.len(), orig.len());
            for (a, b) in h.iter().zip(&orig) {
                assert_eq!(a.action, b.action, "timing only must not move anything");
            }
            for w in h.windows(2) {
                assert!(w[0].t_ms <= w[1].t_ms, "events must stay in order");
            }
            // Never more than 20% off overall (plus rounding).
            let (d, o) = (h.last().unwrap().t_ms as f64, 1500.0);
            assert!(d >= o * 0.8 - 2.0 && d <= o * 1.2 + 2.0, "{d}");
        }
    }

    #[test]
    fn humanized_position_stays_close_and_keeps_drags() {
        let cfg = PlaybackConfig {
            vary_position: true,
            position_px: 5,
            ..Default::default()
        };
        let orig = sample();
        let mut moved = false;
        for _ in 0..200 {
            let h = humanize(&orig, &cfg);
            let off: Vec<(i32, i32)> = h
                .iter()
                .zip(&orig)
                .map(|(a, b)| {
                    assert_eq!(a.t_ms, b.t_ms, "position only must not change timing");
                    let (p, q) = (a.action.pos(), b.action.pos());
                    (p.0 - q.0, p.1 - q.1)
                })
                .collect();
            for &(dx, dy) in &off {
                assert!(dx * dx + dy * dy <= 36, "({dx},{dy}) too far");
                moved |= (dx, dy) != (0, 0);
            }
            // A click lands and releases at the same offset...
            assert_eq!(off[2], off[3]);
            // ...and a whole drag keeps one offset, so its shape is unchanged.
            assert!(off[5..=8].iter().all(|&o| o == off[5]));
        }
        assert!(moved);
    }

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
