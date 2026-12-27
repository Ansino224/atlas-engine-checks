//! When a window's loop runs its next frame: at once (a game, an animation), or after a rest that
//! an event or a wake ends early (an editor where nothing changes).

use std::time::{Duration, Instant};

/// What an app asks of the loop after a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NextFrame {
    /// Run the next frame at once (its present waits for the display).
    Now,
    /// Rest this long; an event of the window or a wake ends the rest.
    After(Duration),
}

/// What the loop knows about its next frame.
#[derive(Clone, Copy, Debug)]
pub struct Demand {
    /// When the rest ends by itself; `None`: at once.
    until: Option<Instant>,
    woken: bool,
}

impl Default for Demand {
    /// The first frame runs at once.
    fn default() -> Self {
        Self {
            until: None,
            woken: false,
        }
    }
}

impl Demand {
    /// A frame ran at `now` and its app asked for `next`; what woke it is spent. A rest too long
    /// for the clock is taken as none.
    pub fn ran(&mut self, now: Instant, next: NextFrame) {
        self.woken = false;
        self.until = match next {
            NextFrame::Now => None,
            NextFrame::After(rest) => now.checked_add(rest),
        };
    }

    /// Ends the rest.
    pub fn wake(&mut self) {
        self.woken = true;
    }

    /// Whether a frame runs at `now`, with events waiting for it or not.
    #[must_use]
    pub fn due(&self, now: Instant, events: bool) -> bool {
        self.woken || events || self.until.is_none_or(|until| now >= until)
    }

    /// When the rest ends by itself; `None` when the next frame runs at once.
    #[must_use]
    pub fn until(&self) -> Option<Instant> {
        self.until
    }
}

#[cfg(test)]
mod tests {
    use super::{Demand, NextFrame};
    use std::time::{Duration, Instant};

    #[test]
    fn a_rest_ends_by_itself_by_an_event_or_by_a_wake() {
        let (start, rest) = (Instant::now(), Duration::from_millis(100));
        let mut d = Demand::default();
        assert!(d.due(start, false), "the first frame runs at once");
        assert_eq!(d.until(), None);
        d.ran(start, NextFrame::After(rest));
        assert_eq!(d.until(), Some(start + rest));
        let before = start + Duration::from_millis(99);
        assert!(!d.due(before, false), "it rests");
        assert!(d.due(before, true), "an event ends the rest");
        assert!(d.due(start + rest, false), "the rest is over");
        d.wake();
        assert!(d.due(before, false), "a wake ends the rest");
        d.ran(start, NextFrame::After(rest));
        assert!(!d.due(before, false), "and is spent by the frame it made");
        d.ran(start, NextFrame::Now);
        assert!(d.due(start, false));
    }
}
