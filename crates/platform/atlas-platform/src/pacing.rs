//! Frame pacing: sleep for most of the wait, spin for the tail, never catch up in a burst.

use std::time::{Duration, Instant};

/// How early the pacer stops sleeping and starts spinning. Operating-system sleeps overshoot by
/// up to the timer resolution (about 1 ms to 2 ms on common systems), so the last stretch is
/// spent spinning to land on the deadline.
const SLEEP_MARGIN: Duration = Duration::from_millis(2);

/// A source of time that can be replaced by a fake in tests.
pub trait Clock {
    /// Returns the time elapsed since an arbitrary fixed origin.
    fn now(&self) -> Duration;
    /// Sleeps for about `duration` (may overshoot).
    fn sleep(&mut self, duration: Duration);
    /// Burns a very short amount of time while waiting for a deadline.
    fn spin(&mut self);
}

/// The real clock.
#[derive(Debug)]
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    /// Creates a clock whose origin is now.
    #[must_use]
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.origin.elapsed()
    }

    fn sleep(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }

    fn spin(&mut self) {
        std::hint::spin_loop();
    }
}

/// The time of a frame at `target_fps`; `None` for no cap (or a rate no loop can hold).
fn interval(target_fps: Option<f64>) -> Option<Duration> {
    target_fps
        .filter(|fps| fps.is_finite() && *fps > 0.0)
        .map(|fps| Duration::from_secs_f64(1.0 / fps))
}

/// Holds a loop at a target frame rate, or only measures it when uncapped.
#[derive(Debug)]
pub struct FramePacer<C: Clock> {
    clock: C,
    /// How early the sleep ends and the spin starts.
    margin: Duration,
    target: Option<Duration>,
    next_deadline: Duration,
    last: Duration,
}

impl<C: Clock> FramePacer<C> {
    /// Creates a pacer. `target_fps` of `None` (or a non-positive value) means uncapped.
    pub fn new(clock: C, target_fps: Option<f64>) -> Self {
        let target = interval(target_fps);
        let now = clock.now();
        Self {
            clock,
            margin: SLEEP_MARGIN,
            target,
            next_deadline: now + target.unwrap_or_default(),
            last: now,
        }
    }

    /// A pacer that sleeps up to its deadline and does not spin: it burns no core, and the
    /// deadlines stay absolute, so a wake that is late by the timer's resolution moves nothing
    /// after it. For a loop whose steps are not shown (a simulation tick, not a frame).
    pub fn sleeping(clock: C, target_fps: Option<f64>) -> Self {
        Self {
            margin: Duration::ZERO,
            ..Self::new(clock, target_fps)
        }
    }

    /// Changes the target, as [`FramePacer::new`] takes it. A new one counts from now; the same
    /// one changes nothing.
    pub fn set_target(&mut self, target_fps: Option<f64>) {
        let target = interval(target_fps);
        if target != self.target {
            self.target = target;
            self.next_deadline = self.clock.now() + target.unwrap_or_default();
        }
    }

    /// Returns the clock.
    pub fn clock(&self) -> &C {
        &self.clock
    }

    /// Returns the clock mutably.
    pub fn clock_mut(&mut self) -> &mut C {
        &mut self.clock
    }

    /// Waits until the current frame's deadline and returns the real time since the previous
    /// call (the frame delta).
    ///
    /// If a frame ran long by more than one frame time, the schedule restarts from now instead of
    /// running several frames back to back to catch up.
    pub fn wait(&mut self) -> Duration {
        if let Some(target) = self.target {
            let deadline = self.next_deadline;
            let remaining = deadline.saturating_sub(self.clock.now());
            if remaining > self.margin {
                self.clock.sleep(remaining.saturating_sub(self.margin));
            }
            while self.clock.now() < deadline {
                self.clock.spin();
            }
            let after = self.clock.now();
            self.next_deadline = if after > deadline + target {
                after + target
            } else {
                deadline + target
            };
        }
        self.measure()
    }

    /// As [`FramePacer::wait`] for a frame that cannot wait (a window drawn while its size
    /// changes): it starts now, and the next deadline counts from it.
    pub fn skip(&mut self) -> Duration {
        self.next_deadline = self.clock.now() + self.target.unwrap_or_default();
        self.measure()
    }

    /// The real time since the previous frame.
    fn measure(&mut self) -> Duration {
        let now = self.clock.now();
        let delta = now.saturating_sub(self.last);
        self.last = now;
        delta
    }
}
