//! The hang watchdog of a run: the main loop beats a [`Heartbeat`] (each frame or loop turn,
//! each tick, and after each system of a tick), and a [`Watchdog`] thread that sees no beat for
//! the project's `watchdog.seconds` writes a hang report naming where the main thread was: the
//! runner zone it entered (`runtime.step`, `runtime.frame`, `runtime.loop`), the tick, the last
//! system that finished and the next one in the order they ran. It writes once per stall and
//! again only after the loop beat in between.
//!
//! Work of the engine that is known to take long on a loaded or slow machine (the graphics of a
//! run or of a capture set up, a picture drawn and read back, a sound read at its first play, the
//! end of a headless run with the drop of its devices) says
//! so ([`Heartbeat::work`], [`Heartbeat::begin_work`]) and has the longer limit
//! [`Limits::work`]: past it, it is a hang as any other. The code of the project never does.
//!
//! Time that is not the run's is no hang (RR-8, [`Stillness`]): between two frames the main thread
//! is the window system's ([`Heartbeat::between_frames`]), which may keep it for minutes while the
//! window is minimised or dragged; and a look that comes much later than due means the whole
//! process was suspended (the machine slept), so the stillness counts from the wake.
//!
//! The heartbeat only observes: systems run through `Simulation::step_observed_named`, whose
//! observer sees the world read-only, so a watched run computes exactly what an unwatched one
//! does. The atlas-profile zones are not read: a zone that has not ended has not left its
//! thread's buffer, so the watchdog names the runner's own zones and the systems instead.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use atlas_core::{AtlasError, Result};

use crate::project::ProjectRun;
use crate::report::{Report, ReportKind, Reports};
use crate::sim::RESUME;
use crate::SimHost;

/// No system has finished in this tick yet.
const NONE: usize = usize::MAX; // fixed: a marker, not a setting
/// The longest the watchdog sleeps between two looks.
const LOOK_MAX: Duration = Duration::from_millis(250); // fixed: a quarter second of lateness at most
/// The limit of known work, unless the project waits longer for everything.
const WORK_LIMIT: Duration = Duration::from_mins(1); // fixed: twelve times the default limit; a set-up of the software adapter took more than 5 s on a machine at 99 % (2026-12-03)
/// The shortest the watchdog sleeps between two looks.
const LOOK_MIN: Duration = Duration::from_millis(1); // fixed: never a busy loop

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // The values are plain: a panic elsewhere cannot leave them half-written.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How long the main loop may stand still before it is a hang.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// The project's `watchdog.seconds`.
    pub(crate) still: Duration,
    /// In known long work of the engine.
    pub(crate) work: Duration,
}

impl Limits {
    /// The limits of a project whose `watchdog.seconds` is `still`.
    pub(crate) fn of(still: Duration) -> Self {
        let work = still.max(WORK_LIMIT);
        Self { still, work }
    }
}

impl From<Duration> for Limits {
    fn from(still: Duration) -> Self {
        Self::of(still)
    }
}

/// What the main thread does.
#[derive(Clone, Copy, Debug)]
struct Place {
    zone: &'static str,
    tick: u64,
    /// Known long work of the engine ([`Limits::work`]).
    work: bool,
    /// Between frames: the window system has the thread.
    outside: bool,
}

/// Where the main thread is, beaten by the main loop and read by the watchdog.
#[derive(Debug)]
pub(crate) struct Heartbeat {
    beats: AtomicU64,
    /// The zone entered; a beat that changes it counts while it is locked, so the watchdog never
    /// reads the end of a work without its beat.
    place: Mutex<Place>,
    /// The index in `order` of the last system that finished in this tick, or [`NONE`].
    last: AtomicUsize,
    /// The systems in the order they run.
    order: Vec<String>,
}

impl Heartbeat {
    /// A heartbeat of a run whose systems run in `order`.
    pub(crate) fn new(order: Vec<String>) -> Self {
        Self {
            beats: AtomicU64::new(0),
            place: Mutex::new(Place {
                zone: "runtime.start",
                tick: 0,
                work: false,
                outside: false,
            }),
            last: AtomicUsize::new(NONE),
            order,
        }
    }

    fn beat(&self) {
        self.beats.fetch_add(1, Ordering::Relaxed);
    }

    /// The main thread enters `zone` at `tick`.
    pub(crate) fn enter(&self, zone: &'static str, tick: u64) {
        self.set(
            Place {
                zone,
                tick,
                work: false,
                outside: false,
            },
            NONE,
        );
    }

    /// The main thread drew its frame and goes back to the window system until the next one.
    pub(crate) fn between_frames(&self) {
        let tick = lock(&self.place).tick;
        self.set(
            Place {
                zone: "runtime.between-frames",
                tick,
                work: false,
                outside: true,
            },
            NONE,
        );
    }

    fn set(&self, next: Place, last: usize) {
        let mut place = lock(&self.place);
        *place = next;
        self.last.store(last, Ordering::Relaxed);
        self.beat();
    }

    /// The main thread begins the known long work `zone`, which ends at the next beat of the loop.
    pub(crate) fn begin_work(&self, zone: &'static str) {
        let tick = lock(&self.place).tick;
        self.set(
            Place {
                zone,
                tick,
                work: true,
                outside: false,
            },
            NONE,
        );
    }

    /// Does the known long work `zone`, then is where it was before.
    #[cfg(any(test, feature = "audio", feature = "capture"))]
    pub(crate) fn work<T>(&self, zone: &'static str, work: impl FnOnce() -> T) -> T {
        let (before, last) = (*lock(&self.place), self.last.load(Ordering::Relaxed));
        self.begin_work(zone);
        let done = work();
        self.set(before, last);
        done
    }

    /// Whether the main thread is in known long work.
    #[cfg(test)]
    pub(crate) fn working(&self) -> bool {
        lock(&self.place).work
    }

    /// The system `name` finished.
    pub(crate) fn system_done(&self, name: &str) {
        let next = self.last.load(Ordering::Relaxed).wrapping_add(1);
        let index = if self.order.get(next).is_some_and(|n| n == name) {
            next
        } else {
            self.order
                .iter()
                .position(|n| n == name)
                .unwrap_or(self.order.len())
        };
        self.last.store(index, Ordering::Relaxed);
        self.beat();
    }

    /// Where the main thread is, as text.
    pub(crate) fn place(&self) -> String {
        let Place { zone, tick, .. } = *lock(&self.place);
        let mut text = format!("{zone} at tick {tick}");
        match self.last.load(Ordering::Relaxed) {
            NONE if zone == "runtime.step" => {
                if let Some(first) = self.order.first() {
                    let _ = write!(text, ", before the first system `{first}`");
                }
            }
            NONE => {}
            last => {
                match self.order.get(last) {
                    Some(name) => {
                        let _ = write!(text, ", after system `{name}`");
                    }
                    None => text.push_str(", after a system of no known name"),
                }
                match self.order.get(last + 1) {
                    Some(next) => {
                        let _ = write!(text, ", next system `{next}`");
                    }
                    None => text.push_str(", after the last system of the tick"),
                }
            }
        }
        text
    }

    /// The beats so far, and whether the main thread is in known long work.
    pub(crate) fn beats(&self) -> (u64, bool) {
        let (beats, work, _) = self.state();
        (beats, work)
    }

    /// The beats so far, whether the main thread is in known long work and whether it is between
    /// frames.
    fn state(&self) -> (u64, bool, bool) {
        let place = lock(&self.place);
        (
            self.beats.load(Ordering::Relaxed),
            place.work,
            place.outside,
        )
    }
}

/// How long the main loop has stood still, as the watchdog's looks see it.
#[derive(Debug)]
pub(crate) struct Stillness {
    seen: u64,
    since: Instant,
    looked: Instant,
    reported: bool,
}

impl Stillness {
    /// Still from `now`, at the beats `heart` has.
    pub(crate) fn new(now: Instant, heart: &Heartbeat) -> Self {
        Self {
            seen: heart.beats().0,
            since: now,
            looked: now,
            reported: false,
        }
    }

    /// A look at `heart` at `now`, the looks being `every` apart: the limit the main loop stood
    /// still past, once a stall. A beat, a main thread between frames, or a look later than
    /// [`RESUME`] past its time (the process was suspended) starts the stillness again.
    pub(crate) fn look(
        &mut self,
        now: Instant,
        heart: &Heartbeat,
        limits: Limits,
        every: Duration,
    ) -> Option<Duration> {
        let (beats, work, outside) = heart.state();
        let woke = now.saturating_duration_since(self.looked) > every + RESUME;
        self.looked = now;
        if beats != self.seen || outside || woke {
            (self.seen, self.since, self.reported) = (beats, now, false);
            return None;
        }
        let after = if work { limits.work } else { limits.still };
        if self.reported || now.saturating_duration_since(self.since) < after {
            return None;
        }
        self.reported = true;
        Some(after)
    }
}

/// What the watchdog calls with each report folder it writes (from its own thread).
pub(crate) type Notice = Box<dyn Fn(&Path) + Send>;

type Stop = Arc<(Mutex<bool>, Condvar)>;

/// The watchdog thread of a run.
#[derive(Debug)]
pub(crate) struct Watchdog {
    stop: Stop,
    thread: Option<JoinHandle<Vec<PathBuf>>>,
}

/// The loop of the watchdog thread: looks at the heartbeat until stopped.
fn watch(
    heart: &Heartbeat,
    limits: Limits,
    reports: &Reports,
    notice: &Notice,
    stop: &Stop,
) -> Vec<PathBuf> {
    let look = (limits.still / 4).clamp(LOOK_MIN, LOOK_MAX);
    let mut written = Vec::new();
    let mut still = Stillness::new(Instant::now(), heart);
    let (flag, wake) = &**stop;
    let mut stopped = lock(flag);
    while !*stopped {
        stopped = wake
            .wait_timeout(stopped, look)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
        if *stopped {
            break;
        }
        if let Some(after) = still.look(Instant::now(), heart, limits, look) {
            let place = heart.place();
            let reason = format!(
                "the main loop did not beat for {:.1} s",
                after.as_secs_f64()
            );
            let report = Report {
                kind: ReportKind::Hang,
                reason: &reason,
                place: Some(&place),
            };
            if let Ok(folder) = reports.write(&report) {
                notice(&folder);
                written.push(folder);
            }
        }
    }
    written
}

impl Watchdog {
    /// Starts watching `heart`: a stall longer than its limit writes a report through `reports` and calls
    /// `notice` with its folder.
    ///
    /// # Errors
    /// `Internal` when the thread cannot be started.
    pub(crate) fn start(
        heart: Arc<Heartbeat>,
        limits: impl Into<Limits>,
        reports: Arc<Reports>,
        notice: Notice,
    ) -> Result<Self> {
        let stop: Stop = Arc::default();
        let limits = limits.into();
        let theirs = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("atlas-watchdog".to_owned())
            .spawn(move || watch(&heart, limits, &reports, &notice, &theirs))
            .map_err(|e| AtlasError::Internal(format!("the watchdog did not start: {e}")))?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }

    fn halt(&mut self) -> Vec<PathBuf> {
        let (flag, wake) = &*self.stop;
        *lock(flag) = true;
        wake.notify_all();
        self.thread
            .take()
            .and_then(|t| t.join().ok())
            .unwrap_or_default()
    }

    /// Stops the thread and returns the folders it wrote.
    pub(crate) fn stop(mut self) -> Vec<PathBuf> {
        self.halt()
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        let _ = self.halt();
    }
}

/// One tick of `host` with the systems beating `heart`.
///
/// # Errors
/// The error of a system, as `atlas_sim::Simulation::step`.
pub(crate) fn step_watched(host: &mut SimHost, heart: &Heartbeat, tick: u64) -> Result<()> {
    heart.enter("runtime.step", tick);
    let sim = host.sim_mut();
    atlas_profile::zone!(
        "runtime.step",
        sim.step_observed_named(&mut |name, _| heart.system_done(name))
    )
}

impl ProjectRun {
    /// Beats the watchdog's heartbeat, when the run is watched, entering `zone`.
    pub(crate) fn beat(&self, zone: &'static str) {
        if let Some(heart) = &self.heart {
            heart.enter(zone, self.ticks());
        }
    }

    /// Tells the watchdog, when the run is watched, that the main thread drew its frame and goes
    /// back to the window system ([`Heartbeat::between_frames`]).
    pub(crate) fn between_frames(&self) {
        if let Some(heart) = &self.heart {
            heart.between_frames();
        }
    }

    /// Tells the watchdog, when the run is watched, that the main thread begins the known long
    /// work `zone` of the engine; the next beat ends it.
    pub(crate) fn begin_work(&self, zone: &'static str) {
        if let Some(heart) = &self.heart {
            heart.begin_work(zone);
        }
    }

    /// Does the known long work `zone` of the engine ([`Heartbeat::work`]).
    #[cfg(feature = "capture")]
    pub(crate) fn work<T>(&self, zone: &'static str, work: impl FnOnce() -> T) -> T {
        match &self.heart {
            Some(heart) => heart.work(zone, work),
            None => work(),
        }
    }
}
