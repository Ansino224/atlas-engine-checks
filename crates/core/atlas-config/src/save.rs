//! Saving support: when to write a user file after its settings changed.

use std::time::Duration;

/// Decides when a changed settings file should be written: after a quiet time without further
/// changes, but never later than a longest wait after the first change, so a slider dragged for
/// a minute does not write the file on every step and a crash still loses little.
///
/// Time is passed in (any monotonic clock as a `Duration`), so the rule is testable and
/// deterministic.
#[derive(Clone, Copy, Debug)]
pub struct SaveDebounce {
    quiet: Duration,
    longest: Duration,
    first: Option<Duration>,
    last: Option<Duration>,
}

impl SaveDebounce {
    /// A debounce that waits `quiet` after the last change and at most `longest` after the
    /// first.
    #[must_use]
    pub fn new(quiet: Duration, longest: Duration) -> Self {
        Self {
            quiet,
            longest,
            first: None,
            last: None,
        }
    }

    /// Notes a change at `now`.
    pub fn mark(&mut self, now: Duration) {
        self.first.get_or_insert(now);
        self.last = Some(now);
    }

    /// Whether the file should be written at `now`.
    #[must_use]
    pub fn due(&self, now: Duration) -> bool {
        let (Some(first), Some(last)) = (self.first, self.last) else {
            return false;
        };
        now.saturating_sub(last) >= self.quiet || now.saturating_sub(first) >= self.longest
    }

    /// Notes that the file was written.
    pub fn saved(&mut self) {
        self.first = None;
        self.last = None;
    }
}
