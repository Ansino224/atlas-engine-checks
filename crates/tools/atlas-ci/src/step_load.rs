//! The machine load of each step of `atlas-ci run` (L-ci-32), so the step time check
//! ([`crate::step_budget`]) judges only steps that had the machine to themselves.
//!
//! - **Other builds:** a watch thread looks at the permits of the build lock every
//!   [`LOOK_EVERY`] for the whole run, so a build that takes a permit and ends inside one step is
//!   seen, not only one that holds a permit at a step boundary.
//! - **Other processes:** the system-wide CPU times ([`crate::machine_load`]) are read at the start
//!   and the end of each step; the busy fraction between them includes this run's own build, which
//!   can use at most its share of the machine (`CARGO_BUILD_JOBS` of the logical threads). A step
//!   is loaded when the machine was busier than that share plus [`LOAD_MARGIN`], which also
//!   catches a plain `cargo test` in a terminal or the owner's own programs that never take the
//!   lock. What is weaker: the share is the most the build may use, so other processes below the
//!   margin, or while the build itself idles, go unseen; on Windows the CPU reader is a PowerShell
//!   helper that starts beside the run (about a second), so the first quick steps may have no
//!   reading (`None`, never loaded by CPU).

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::lock::State;
use crate::machine_load::{busy_between, Sampler, Ticks};

/// How often the watch looks at the permits of the lock.
pub const LOOK_EVERY: Duration = Duration::from_secs(2); // fixed: four small file reads, far shorter than a slow step
/// How much busier than the run's own share the machine may be before a step counts as loaded.
pub const LOAD_MARGIN: f64 = 0.25; // fixed: a quarter of the machine is more than background noise

/// The load of one step.
#[derive(Debug, Clone, PartialEq)]
pub struct StepLoad {
    /// The busy fraction of the whole machine while the step worked, `None` when unknown.
    pub busy: Option<f64>,
    /// The most permits someone else held at one look during the step.
    pub others: usize,
    /// True when the step shared the machine ([`judge`]).
    pub loaded: bool,
}

/// One look at the permits: seconds since the watch started and the token of every held permit
/// (`None` for an unreadable permit file).
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    /// Seconds since the watch started.
    pub at: f64,
    /// The tokens of the held permits.
    pub tokens: Vec<Option<u128>>,
}

/// The most permits held by someone other than `mine` at one look between `start` and `end`
/// (both included).
pub fn others_between(looks: &[Held], start: f64, end: f64, mine: Option<u128>) -> usize {
    looks
        .iter()
        .filter(|look| look.at >= start && look.at <= end)
        .map(|look| {
            look.tokens
                .iter()
                .filter(|token| token.is_none() || **token != mine)
                .count()
        })
        .max()
        .unwrap_or(0)
}

/// The share of the machine a build of `jobs` jobs may use on `threads` logical threads.
pub fn own_share(jobs: usize, threads: usize) -> f64 {
    if threads == 0 {
        return 1.0;
    }
    jobs.clamp(1, threads) as f64 / threads as f64
}

/// True when a step shared the machine: another holder was seen, or the machine was busier than
/// `share` plus [`LOAD_MARGIN`].
pub fn judge(busy: Option<f64>, others: usize, share: f64) -> bool {
    others > 0 || busy.is_some_and(|b| b > share + LOAD_MARGIN)
}

/// The start and end of a step on the watch's clock, with the CPU times read at the start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    /// Seconds since the watch started, at the step's start.
    pub start: f64,
    /// Seconds since the watch started, at the step's end (equal to `start` until it ended).
    pub end: f64,
    /// The busy fraction between start and end, `None` when unknown.
    pub busy: Option<f64>,
    first: Option<Ticks>,
}

/// Watches the lock and the CPU for the length of a run; dropping it stops the thread.
pub struct StepWatch {
    began: Instant,
    looks: Arc<Mutex<Vec<Held>>>,
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
    sampler: Option<Sampler>,
    sampler_ready: Option<Receiver<Sampler>>,
}

fn held_tokens(base: &std::path::Path) -> Vec<Option<u128>> {
    crate::lock_permits::permits(base)
        .into_iter()
        .filter_map(|(_, seen)| match seen {
            State::Free => None,
            State::Held(owner) => Some(Some(owner.token)),
            State::Unreadable(_) => Some(None),
        })
        .collect()
}

impl StepWatch {
    /// Starts looking at the permits of the lock `base` every `every`; with `cpu` it also starts
    /// the CPU reader in the background.
    pub fn start(base: PathBuf, every: Duration, cpu: bool) -> Self {
        let began = Instant::now();
        let looks = Arc::new(Mutex::new(Vec::new()));
        let (stop, stopped) = mpsc::channel::<()>();
        let shared = Arc::clone(&looks);
        let thread = std::thread::spawn(move || loop {
            let look = Held {
                at: began.elapsed().as_secs_f64(),
                tokens: held_tokens(&base),
            };
            shared
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(look);
            match stopped.recv_timeout(every) {
                Err(RecvTimeoutError::Timeout) => {}
                Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
            }
        });
        let sampler_ready = cpu.then(|| {
            let (ready, receive) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = ready.send(Sampler::start());
            });
            receive
        });
        Self {
            began,
            looks,
            stop: Some(stop),
            thread: Some(thread),
            sampler: None,
            sampler_ready,
        }
    }

    /// Seconds since the watch started.
    pub fn now(&self) -> f64 {
        self.began.elapsed().as_secs_f64()
    }

    /// Every look so far.
    pub fn looks(&self) -> Vec<Held> {
        self.looks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn ticks(&mut self) -> Option<Ticks> {
        if self.sampler.is_none() {
            self.sampler = self.sampler_ready.as_ref()?.try_recv().ok();
        }
        self.sampler.as_mut()?.reading()
    }

    /// Marks the start of a step.
    pub fn begin(&mut self) -> Span {
        let first = self.ticks();
        let start = self.now();
        Span {
            start,
            end: start,
            busy: None,
            first,
        }
    }

    /// Marks the end of the step `span` began.
    pub fn end(&mut self, span: Span) -> Span {
        let last = self.ticks();
        Span {
            end: self.now(),
            busy: busy_between(span.first, last),
            ..span
        }
    }
}

impl Drop for StepWatch {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
