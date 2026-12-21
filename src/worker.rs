//! Background jobs (clicker, playback) shared with the UI thread.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub struct Progress {
    pub stop: AtomicBool,
    pub running: AtomicBool,
    pub count: AtomicU64,
    message: Mutex<Option<String>>,
    /// When the current break ends, while the job is on a break.
    break_until: Mutex<Option<Instant>>,
    ctx: egui::Context,
}

impl Progress {
    pub fn repaint(&self) {
        self.ctx.request_repaint();
    }

    pub fn finish(&self, msg: &str) {
        *self.message.lock().unwrap() = Some(msg.to_owned());
        self.running.store(false, Ordering::SeqCst);
        self.repaint();
    }

    pub fn take_message(&self) -> Option<String> {
        self.message.lock().unwrap().take()
    }

    pub fn set_break(&self, until: Option<Instant>) {
        *self.break_until.lock().unwrap() = until;
        self.repaint();
    }

    /// Time left on the current break, if the job is on one.
    pub fn break_left(&self) -> Option<Duration> {
        let until = (*self.break_until.lock().unwrap())?;
        Some(until.saturating_duration_since(Instant::now()))
    }
}

pub struct Job {
    pub progress: Arc<Progress>,
    handle: Option<JoinHandle<()>>,
}

impl Job {
    pub fn spawn(ctx: &egui::Context, f: impl FnOnce(&Progress) + Send + 'static) -> Self {
        let progress = Arc::new(Progress {
            stop: AtomicBool::new(false),
            running: AtomicBool::new(true),
            count: AtomicU64::new(0),
            message: Mutex::new(None),
            break_until: Mutex::new(None),
            ctx: ctx.clone(),
        });
        let p = progress.clone();
        let handle = std::thread::spawn(move || {
            f(&p);
            // In case `f` returned without calling `finish`.
            if p.running.load(Ordering::SeqCst) {
                p.running.store(false, Ordering::SeqCst);
                p.repaint();
            }
        });
        Self {
            progress,
            handle: Some(handle),
        }
    }

    pub fn is_running(&self) -> bool {
        self.progress.running.load(Ordering::SeqCst)
    }

    pub fn break_left(&self) -> Option<Duration> {
        self.progress.break_left()
    }

    pub fn count(&self) -> u64 {
        self.progress.count.load(Ordering::Relaxed)
    }

    pub fn request_stop(&self) {
        self.progress.stop.store(true, Ordering::SeqCst);
    }

    /// Stop and wait for the thread to exit.
    pub fn stop(mut self) -> Option<String> {
        self.request_stop();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        self.progress.take_message()
    }
}

/// Sleep until `deadline`, waking regularly to check `stop`.
/// Returns `false` if stopped early.
pub fn sleep_until(deadline: Instant, stop: &AtomicBool) -> bool {
    loop {
        if stop.load(Ordering::SeqCst) {
            return false;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        std::thread::sleep((deadline - now).min(Duration::from_millis(10)));
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Wait {
    Go,
    Stopped,
    TimeUp,
}

/// Sleep until next, but wake at end (the time limit) if that comes first.
pub fn wait(next: Instant, end: Option<Instant>, stop: &AtomicBool) -> Wait {
    let target = end.map_or(next, |e| next.min(e));
    if !sleep_until(target, stop) {
        return Wait::Stopped;
    }
    if end.is_some_and(|e| Instant::now() >= e) {
        return Wait::TimeUp;
    }
    Wait::Go
}
