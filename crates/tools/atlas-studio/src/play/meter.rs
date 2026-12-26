//! The frames a second of a run's view, from the times its frames arrived: never from the
//! interface's clock, which a script moves in jumps, nor from the frames the panel took, which a
//! slow interface skips.

use std::time::{Duration, Instant};

/// The time a reading counts over.
const WINDOW: Duration = Duration::from_secs(1); // fixed: one reading a second
/// A run whose last frame is older than this draws none.
const STALLED: Duration = Duration::from_secs(2); // fixed: two readings without a frame

/// Counts arrivals.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameMeter {
    /// The arrival the count starts at (not counted) and the last one.
    span: Option<(Instant, Instant)>,
    /// The frames after the start.
    count: u32,
    /// The last reading.
    reading: Option<u32>,
}

impl FrameMeter {
    /// A frame arrived at `at`.
    pub fn arrived(&mut self, at: Instant) {
        let Some((start, last)) = self.span.as_mut() else {
            self.span = Some((at, at));
            return;
        };
        *last = at;
        self.count += 1;
        let took = at.saturating_duration_since(*start);
        if took >= WINDOW {
            let rate = (f64::from(self.count) / took.as_secs_f64()).round();
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a rounded rate, not negative; `as` saturates"
            )]
            let rate = rate as u32;
            self.reading = Some(rate);
            *start = at;
            self.count = 0;
        }
    }

    /// The frames a second at `now`: the last reading, 0 once the frames stopped, `None` before
    /// the first reading.
    #[must_use]
    pub fn fps(&self, now: Instant) -> Option<u32> {
        let reading = self.reading?;
        let (_, last) = self.span?;
        let stalled = now.saturating_duration_since(last) >= STALLED;
        Some(if stalled { 0 } else { reading })
    }
}
