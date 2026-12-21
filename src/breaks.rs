//! Random breaks: every so often, stop for a while, then carry on.
//! Used by the clicker (every mode) and by recording playback.

use crate::worker::{Progress, Wait, wait};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Breaks {
    pub enabled: bool,
    /// Run this many minutes (random in the range) between breaks.
    pub every_min: u32,
    pub every_max: u32,
    /// Each break lasts this many seconds (random in the range).
    pub length_min: u32,
    pub length_max: u32,
}

impl Default for Breaks {
    fn default() -> Self {
        Self {
            enabled: false,
            every_min: 10,
            every_max: 20,
            length_min: 30,
            length_max: 120,
        }
    }
}

/// A random value in the range, whichever way round the ends are, at least 1.
fn between(a: u32, b: u32) -> u64 {
    let (lo, hi) = (a.min(b).max(1), a.max(b).max(1));
    u64::from(rand::random_range(lo..=hi))
}

impl Breaks {
    /// How long to run before the next break.
    pub fn next_gap(&self) -> Duration {
        // Pick to the second, so breaks don't fall on whole minutes.
        let lo = self.every_min.min(self.every_max).max(1) * 60;
        let hi = self.every_min.max(self.every_max).max(1) * 60;
        Duration::from_secs(between(lo, hi))
    }

    /// How long the next break lasts.
    pub fn next_length(&self) -> Duration {
        Duration::from_secs(between(self.length_min, self.length_max))
    }
}

/// Keeps track of when the next break is due.
pub struct BreakClock {
    breaks: Breaks,
    next: Option<Instant>,
    pub taken: u32,
}

impl BreakClock {
    pub fn new(breaks: &Breaks, start: Instant) -> Self {
        Self {
            breaks: *breaks,
            next: breaks.enabled.then(|| start + breaks.next_gap()),
            taken: 0,
        }
    }

    pub fn due_now(&self) -> bool {
        self.next.is_some_and(|n| Instant::now() >= n)
    }

    /// If a break is due at `now`, how long it should last. The next break is
    /// then scheduled from the end of this one.
    pub fn due(&mut self, now: Instant) -> Option<Duration> {
        let next = self.next?;
        if now < next {
            return None;
        }
        let len = self.breaks.next_length();
        self.next = Some(now + len + self.breaks.next_gap());
        self.taken += 1;
        Some(len)
    }

    /// Take a break now if one is due: shows it in the status and sleeps,
    /// waking for a stop request or the time limit (`end`).
    /// Returns `None` if no break was due.
    pub fn take_if_due(&mut self, progress: &Progress, end: Option<Instant>) -> Option<Wait> {
        let now = Instant::now();
        let len = self.due(now)?;
        progress.set_break(Some(now + len));
        let result = wait(now + len, end, &progress.stop);
        progress.set_break(None);
        Some(result)
    }
}

/// "3 breaks" style suffix for the finish message, empty with none.
pub fn summary(taken: u32) -> String {
    match taken {
        0 => String::new(),
        1 => ", 1 break".into(),
        n => format!(", {n} breaks"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn due_now_clock(length_s: u32) -> BreakClock {
        let b = Breaks {
            enabled: true,
            length_min: length_s,
            length_max: length_s,
            ..Default::default()
        };
        let mut clock = BreakClock::new(&b, Instant::now());
        clock.next = Some(Instant::now());
        clock
    }

    #[test]
    fn break_shows_in_status_and_ends_at_time_limit_or_stop() {
        let job = crate::worker::Job::spawn(&egui::Context::default(), |_| {});
        let p = &job.progress;

        // Ends early at the time limit, and the status is cleared after.
        let mut clock = due_now_clock(60);
        let t = Instant::now();
        let end = Some(t + Duration::from_millis(80));
        assert_eq!(clock.take_if_due(p, end), Some(Wait::TimeUp));
        assert!(t.elapsed() < Duration::from_secs(2));
        assert_eq!(p.break_left(), None);
        assert_eq!(clock.take_if_due(p, end), None, "next break is far off");

        // A stop request ends the break; meanwhile the status shows it.
        let mut clock = due_now_clock(60);
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(80));
                let left = p.break_left().expect("on a break");
                assert!(left > Duration::from_secs(55) && left <= Duration::from_secs(60));
                p.stop.store(true, std::sync::atomic::Ordering::SeqCst);
            });
            assert_eq!(clock.take_if_due(p, None), Some(Wait::Stopped));
        });
        assert_eq!(p.break_left(), None);
        assert_eq!(clock.taken, 1);
    }

    #[test]
    fn off_means_never_due() {
        let t = Instant::now();
        let mut clock = BreakClock::new(&Breaks::default(), t);
        assert_eq!(clock.due(t + Duration::from_secs(100_000)), None);
    }

    #[test]
    fn gaps_and_lengths_stay_in_range() {
        let b = Breaks {
            enabled: true,
            every_min: 5, // deliberately swapped
            every_max: 2,
            length_min: 10,
            length_max: 40,
        };
        for _ in 0..1000 {
            let g = b.next_gap().as_secs();
            assert!((120..=300).contains(&g), "{g}");
            let l = b.next_length().as_secs();
            assert!((10..=40).contains(&l), "{l}");
        }
        // Zeros don't make a break-every-instant loop.
        let z = Breaks {
            enabled: true,
            every_min: 0,
            every_max: 0,
            length_min: 0,
            length_max: 0,
        };
        assert_eq!(z.next_gap(), Duration::from_secs(60));
        assert_eq!(z.next_length(), Duration::from_secs(1));
    }

    #[test]
    fn breaks_come_due_and_reschedule_after_the_break() {
        let b = Breaks {
            enabled: true,
            every_min: 1,
            every_max: 1,
            length_min: 30,
            length_max: 30,
        };
        let t = Instant::now();
        let mut clock = BreakClock::new(&b, t);
        assert_eq!(clock.due(t + Duration::from_secs(59)), None);
        let at = t + Duration::from_secs(60);
        assert_eq!(clock.due(at), Some(Duration::from_secs(30)));
        // Next one: 30 s break + 60 s of running later.
        assert_eq!(clock.due(at + Duration::from_secs(89)), None);
        assert_eq!(
            clock.due(at + Duration::from_secs(90)),
            Some(Duration::from_secs(30))
        );
        assert_eq!(clock.taken, 2);
        assert_eq!(summary(clock.taken), ", 2 breaks");
    }
}
