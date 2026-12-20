//! The pace of a controlled run: one tick of the wall per [`RATE_HZ`]th of a second, held against
//! an absolute deadline, so the work of a tick is part of its time and a late wake is not added
//! to the next. The one home of the pace: `atlas run --control` and a project's own binary call
//! the same [`tick_wait`]. Only the waiting changes, never a tick.

use atlas_platform::{Clock, FramePacer, SystemClock};

use crate::project::RATE_HZ;

/// The pacer of a controlled run over `clock`: each [`FramePacer::wait`] ends one tick of the
/// wall after the one before it. A run that stalls longer than a tick starts again from now (it
/// makes no burst of the ticks it lost). It sleeps and does not spin: a run at 60 Hz burns no
/// core, and a wake a fraction of a millisecond late does not move the next deadline.
#[must_use]
pub fn tick_pacer<C: Clock>(clock: C) -> FramePacer<C> {
    FramePacer::sleeping(clock, Some(f64::from(RATE_HZ)))
}

/// The `wait` of a controlled run on the real clock (the argument, paused or not, changes
/// nothing: a paused run reads its control lines at the same pace).
pub fn tick_wait() -> impl FnMut(bool) {
    let mut pacer = tick_pacer(SystemClock::new());
    move |_| {
        pacer.wait();
    }
}
