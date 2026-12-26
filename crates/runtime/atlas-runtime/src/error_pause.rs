//! Pause on error (studio-ux-v2 PT-7; the engine breakpoint "when an error with a code occurs" of
//! studio-run-and-debug 2.2): with the `pause-on-error on` control line a controlled run pauses
//! at the end of the tick that logged a coded error (severity error or fatal, never a warning)
//! and prints [`ErrorHit::line`]; `resume` runs until the next error.
//!
//! [`ErrorPause`] is shared by the run that ticks (it notes the error) and the loop that reads
//! the control lines (it pauses): a headless run is both, a window or view run is a
//! [`ProjectSource`](crate::ProjectSource) inside a [`WindowLoop`](crate::WindowLoop), so the
//! source ends its frame at the error's tick and the loop pauses after it. A controlled window
//! loop also takes the run's diagnostic lines through it and prints them, so the Studio's
//! console has the line the pause names.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use atlas_core::{Diagnostic, Severity};

/// The start of the line a run prints when it pauses on an error:
/// `atlas run: paused on error <code> after tick <tick>`.
pub const PAUSED_ON_ERROR: &str = "atlas run: paused on error "; // fixed: the run protocol's line

/// The error a run paused on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErrorHit {
    /// The tick that logged it (the tick its diagnostic line names).
    pub tick: u64,
    /// Its code (`ATL-SIM-0002`).
    pub code: String,
}

impl ErrorHit {
    /// `atlas run: paused on error <code> after tick <tick>`.
    #[must_use]
    pub fn line(&self) -> String {
        format!("{PAUSED_ON_ERROR}{} after tick {}", self.code, self.tick)
    }
}

/// What the loop has not taken yet.
#[derive(Debug, Default)]
struct Waiting {
    hit: Option<ErrorHit>,
    /// The diagnostic lines for the loop to print; `None` while no loop takes them.
    lines: Option<Vec<String>>,
}

/// Pause on error of one run, shared between the run and the loop that drives it.
#[derive(Debug, Default)]
pub struct ErrorPause {
    on: AtomicBool,
    waiting: Mutex<Waiting>,
}

impl ErrorPause {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        // Plain values: a panic elsewhere cannot leave them half-written.
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Switches pause on error (`pause-on-error on|off`); off forgets an error not taken yet.
    pub fn set(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
        if !on {
            self.lock().hit = None;
        }
    }

    /// Whether the run pauses on errors.
    #[must_use]
    pub fn is_on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    /// After tick `tick`, given the run's diagnostics `before` and `after` it: notes the first
    /// error (or worse) the tick logged, when pause on error is on and no error waits already. A
    /// diagnostic the tick logged is one `after` holds more times than `before` (the hub merges
    /// repeats into a count, and a source may read its lines once per frame, not per tick).
    pub fn note(&self, tick: u64, before: &[Diagnostic], after: &[Diagnostic]) {
        if !self.is_on() {
            return;
        }
        let mut waiting = self.lock();
        if waiting.hit.is_some() {
            return;
        }
        let new = |d: &Diagnostic| {
            before
                .iter()
                .find(|b| b.code == d.code && b.subject == d.subject && b.location == d.location)
                .is_none_or(|b| d.count > b.count)
        };
        waiting.hit = after
            .iter()
            .find(|d| d.severity >= Severity::Error && new(d))
            .map(|d| ErrorHit {
                tick,
                code: d.code.to_string(),
            });
    }

    /// Whether an error waits for the loop: the source ends its frame.
    #[must_use]
    pub fn waiting(&self) -> bool {
        self.lock().hit.is_some()
    }

    /// The error that waits, once.
    #[must_use]
    pub fn take(&self) -> Option<ErrorHit> {
        self.lock().hit.take()
    }

    /// From now on the run's diagnostic lines go to the loop ([`ErrorPause::take_lines`]).
    pub fn forward(&self) {
        let mut waiting = self.lock();
        if waiting.lines.is_none() {
            waiting.lines = Some(Vec::new());
        }
    }

    /// Gives the loop `lines` when it takes them, and returns the ones it does not.
    pub fn offer(&self, lines: Vec<String>) -> Vec<String> {
        match self.lock().lines.as_mut() {
            Some(kept) => {
                kept.extend(lines);
                Vec::new()
            }
            None => lines,
        }
    }

    /// The diagnostic lines offered since the last call.
    #[must_use]
    pub fn take_lines(&self) -> Vec<String> {
        self.lock()
            .lines
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }
}
