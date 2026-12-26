//! The pace of a controlled run: [`WAITS_HZ`] waits a second of the wall, held against an absolute
//! deadline, so the work between two waits is part of their time and a late wake is not added to
//! the next. The one home of the pace: `atlas run --control` and a project's own binary call the
//! same [`tick_wait`]. Only the waiting changes, never a tick: a run at another rate than 60 ticks a
//! second runs more or fewer ticks a wait (`run_controlled`).
//!
//! A frame of a window run that took longer than a second ([`RESUME`]) is a **resume** (RR-8): the
//! machine slept, a debugger held the process or the system held the window. It runs one tick from
//! where the run was, never a burst to catch up ([`frame_time`]).

use std::time::Duration;

use atlas_platform::{Clock, FramePacer, SystemClock};

use crate::sim::RESUME;

/// The seconds a frame of `dt` gives the fixed clock whose tick is `tick` seconds: `dt` itself, or
/// one tick for a resume.
pub(crate) fn frame_time(dt: Duration, tick: f64) -> f64 {
    if dt > RESUME {
        tick
    } else {
        dt.as_secs_f64()
    }
}

/// The waits a second of a controlled run: how often it reads its control lines.
pub const WAITS_HZ: u32 = 60; // fixed: a tick each at the default rate; the ticks due at each wait follow the run's own

/// The pacer of a controlled run over `clock`: each [`FramePacer::wait`] ends a [`WAITS_HZ`]th of a
/// second after the one before it. A run that stalls longer than that starts again from now (it
/// makes no burst of the ticks it lost). It sleeps and does not spin: a run burns no core, and a
/// wake a fraction of a millisecond late does not move the next deadline.
#[must_use]
pub fn tick_pacer<C: Clock>(clock: C) -> FramePacer<C> {
    FramePacer::sleeping(clock, Some(f64::from(WAITS_HZ)))
}

/// The `wait` of a controlled run on the real clock (the argument, paused or not, changes
/// nothing: a paused run reads its control lines at the same pace).
pub fn tick_wait() -> impl FnMut(bool) {
    let mut pacer = tick_pacer(SystemClock::new());
    move |_| {
        pacer.wait();
    }
}
