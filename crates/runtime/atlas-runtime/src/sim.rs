//! Running a simulation: as a module of the application, or on a thread of its own.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use atlas_core::{AtlasError, Context, Module, Result};

use crate::pipe::View;
use crate::{Snapshot, SnapshotPipe};

/// The most ticks the simulation thread runs back to back to catch up after a stall: the cap of
/// `atlas_core::FixedTime`, so both modes drop the same backlog.
// fixed: equals the cap of FixedTime (a test checks it)
pub(crate) const MAX_CATCH_UP: u32 = 8;
/// A frame gap, or a delay of the simulation thread, longer than this is a **resume** (RR-8): the
/// machine slept or something held the process; one tick runs, never a burst to catch up.
pub(crate) const RESUME: Duration = Duration::from_secs(1); // fixed: runtime-robustness section 6; the longest stall still made up (at most MAX_CATCH_UP ticks)

/// The pace of the simulation thread: when the next tick is due. Behind by more than
/// [`MAX_CATCH_UP`] ticks, it drops the rest of the backlog and keeps the pace from there.
pub(crate) struct Pacer {
    next_due: Instant,
    pace: Duration,
}

impl Pacer {
    /// A pacer whose first tick is due at `start`.
    pub(crate) fn new(start: Instant, pace: Duration) -> Self {
        Self {
            next_due: start,
            pace,
        }
    }

    /// Records that a tick ran and returns how long to wait, from `now`, before the next one.
    /// Behind by more than a second it is a resume (the machine slept): the tick that ran is the
    /// only one, and the next is a pace after it.
    pub(crate) fn after_tick(&mut self, now: Instant) -> Duration {
        if now.saturating_duration_since(self.next_due) > RESUME {
            self.next_due = now + self.pace;
            return self.pace;
        }
        self.next_due += self.pace;
        let cap = self.pace.saturating_mul(MAX_CATCH_UP);
        if now.saturating_duration_since(self.next_due) >= cap {
            // At most MAX_CATCH_UP ticks are due from now: this one and the ones after it.
            let owed = self.pace.saturating_mul(MAX_CATCH_UP - 1);
            self.next_due = now.checked_sub(owed).unwrap_or(now);
        }
        self.next_due.saturating_duration_since(now)
    }
}

/// A world that advances in fixed steps and can be drawn.
pub trait Simulation {
    /// Advances the world by one fixed step of `dt` seconds.
    ///
    /// # Errors
    /// Any error; it stops the loop that called it.
    fn step(&mut self, dt: f64) -> Result<()>;

    /// Copies what rendering needs out of the world as it is now (the extract step). It must
    /// not change the world.
    fn extract(&self) -> Snapshot;
}

/// A [`Simulation`] as a module of an [`App`](atlas_core::App): it steps once per fixed tick and
/// publishes the snapshot of each tick into a pipe. It publishes the snapshot of tick 0 when the
/// application starts, so the first frame already has something to draw.
pub struct SimModule<S> {
    name: &'static str,
    sim: S,
    pipe: Arc<SnapshotPipe>,
}

impl<S: Simulation> SimModule<S> {
    /// A module named `name` that steps `sim` and publishes into `pipe`.
    #[must_use]
    pub fn new(name: &'static str, sim: S, pipe: Arc<SnapshotPipe>) -> Self {
        Self { name, sim, pipe }
    }
}

impl<S: Simulation> Module for SimModule<S> {
    fn name(&self) -> &'static str {
        self.name
    }

    fn init(&mut self, _ctx: &mut Context) -> Result<()> {
        self.pipe.publish(self.sim.extract());
        Ok(())
    }

    fn update(&mut self, ctx: &mut Context) -> Result<()> {
        self.sim.step(ctx.time.dt())?;
        self.pipe.publish(self.sim.extract());
        Ok(())
    }
}

/// A simulation running on its own thread at a fixed rate, publishing a snapshot after each
/// tick: the pipelined mode, in which the renderer never waits for the simulation and the
/// simulation never waits for the renderer. What the simulation computes does not depend on
/// this: it does the same steps in the same order as when it is stepped directly.
pub struct SimThread {
    pipe: Arc<SnapshotPipe>,
    stop: Arc<AtomicBool>,
    step: Duration,
    handle: JoinHandle<Result<u64>>,
}

impl SimThread {
    /// Starts the thread: it publishes the snapshot of tick 0, then steps at `rate_hz` ticks per
    /// second (sleeping to keep the pace) until it has done `max_ticks` (if given) or is stopped.
    /// After a stall it runs at most 8 ticks back to back and drops the rest of the backlog, as
    /// `AppLoop` does.
    ///
    /// # Errors
    /// `InvalidArgument` if `rate_hz` is 0 or the thread cannot be created.
    pub fn spawn<S>(mut sim: S, rate_hz: u32, max_ticks: Option<u64>) -> Result<Self>
    where
        S: Simulation + Send + 'static,
    {
        if rate_hz == 0 {
            return Err(AtlasError::InvalidArgument(
                "the rate must be above 0".into(),
            ));
        }
        let step = Duration::from_secs_f64(1.0 / f64::from(rate_hz));
        let pipe = Arc::new(SnapshotPipe::new());
        let stop_flag = Arc::new(AtomicBool::new(false));
        let (thread_pipe, thread_flag) = (Arc::clone(&pipe), Arc::clone(&stop_flag));
        let handle = std::thread::Builder::new()
            .name("atlas-simulation".into())
            .spawn(move || {
                catch_unwind(AssertUnwindSafe(|| {
                    run(&mut sim, &thread_pipe, &thread_flag, step, max_ticks)
                }))
                .unwrap_or_else(|_| {
                    Err(AtlasError::Internal(
                        "the simulation thread panicked".into(),
                    ))
                })
            })
            .map_err(|e| AtlasError::InvalidArgument(format!("the thread cannot start: {e}")))?;
        Ok(Self {
            pipe,
            stop: stop_flag,
            step,
            handle,
        })
    }

    /// The pipe the thread publishes into.
    #[must_use]
    pub fn pipe(&self) -> &Arc<SnapshotPipe> {
        &self.pipe
    }

    /// The picture for a frame drawn at `now` (`None` until the thread has published).
    #[must_use]
    pub fn view(&self, now: Instant) -> Option<View> {
        self.pipe.view(now, self.step)
    }

    /// Waits for the thread to finish by itself (it was given `max_ticks`) and returns how many
    /// ticks it ran.
    ///
    /// # Errors
    /// The error of a tick that failed, or `Internal` if the simulation panicked.
    pub fn join(self) -> Result<u64> {
        self.handle.join().unwrap_or_else(|_| {
            Err(AtlasError::Internal(
                "the simulation thread panicked".into(),
            ))
        })
    }

    /// Asks the thread to stop after the tick it is in, waits for it and returns how many ticks
    /// it ran.
    ///
    /// # Errors
    /// As [`SimThread::join`].
    pub fn stop(self) -> Result<u64> {
        self.stop.store(true, Ordering::Release);
        self.join()
    }
}

fn run<S: Simulation>(
    sim: &mut S,
    pipe: &SnapshotPipe,
    stop: &AtomicBool,
    pace: Duration,
    max_ticks: Option<u64>,
) -> Result<u64> {
    let dt = pace.as_secs_f64();
    pipe.publish(sim.extract());
    // Keep the pace of the whole run, not of each tick, so oversleeping once is made up.
    let mut pacer = Pacer::new(Instant::now(), pace);
    let mut ticks = 0_u64;
    while !stop.load(Ordering::Acquire) && max_ticks.is_none_or(|max| ticks < max) {
        sim.step(dt)?;
        ticks += 1;
        pipe.publish(sim.extract());
        let wait = pacer.after_tick(Instant::now());
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
    }
    Ok(ticks)
}
