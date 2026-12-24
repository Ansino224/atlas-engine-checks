//! The spread of a window run's times for `--stats` (studio-responsiveness section 2): the work
//! of each frame, the interval between frames and the latency from a scripted input to the end
//! of the frame that shows it, as percentiles, and the frames that came late; with the averages
//! of the passes ([`Stats`]).

use std::fmt::Write as _;
use std::time::Duration;

/// A frame is late when its interval passes the display period by this factor.
const LATE: f64 = 1.5; // fixed: one missed refresh, not the jitter of a timer

/// The work of a frame holds the interface above this (studio-responsiveness section 2, T-167).
const HELD: Duration = Duration::from_millis(50); // fixed: the budget of a task on the interface thread

/// Durations of one kind, kept whole (a run has thousands of frames, not millions).
#[derive(Clone, Debug, Default)]
pub struct Series(Vec<Duration>);

impl Series {
    /// Adds one sample.
    pub fn push(&mut self, d: Duration) {
        self.0.push(d);
    }

    /// The number of samples.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The nearest-rank quantile `q` in `[0, 1]` (`0` the fastest, `1` the slowest); zero with
    /// no samples.
    #[must_use]
    pub fn quantile(&self, q: f64) -> Duration {
        let mut sorted = self.0.clone();
        sorted.sort_unstable();
        let n = sorted.len();
        if n == 0 {
            return Duration::ZERO;
        }
        let rank = (q.clamp(0.0, 1.0) * n as f64).ceil() as usize;
        sorted[rank.clamp(1, n) - 1]
    }

    /// Samples above `limit`.
    #[must_use]
    pub fn over(&self, limit: Duration) -> usize {
        self.0.iter().filter(|d| **d > limit).count()
    }

    /// `name p50 A p95 B p99 C max D ms (N)`; `name none` with no samples.
    #[must_use]
    pub fn line(&self, name: &str) -> String {
        if self.is_empty() {
            return format!("{name} none");
        }
        let ms = |q| self.quantile(q).as_secs_f64() * 1000.0;
        let mut out = String::new();
        let _ = write!(
            out,
            "{name} p50 {:.3} p95 {:.3} p99 {:.3} max {:.3} ms ({})",
            ms(0.5),
            ms(0.95),
            ms(0.99),
            ms(1.0),
            self.len()
        );
        out
    }
}

/// The intervals that missed a refresh of a display of `period`.
#[must_use]
pub fn late(intervals: &Series, period: Duration) -> usize {
    intervals.over(period.mul_f64(LATE))
}

/// Where a run is between the input that asked for it and its first picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlayWatch {
    /// No run asked for.
    #[default]
    Idle,
    /// Asked for at this time, when the Game view's frame generation was this.
    Asked(std::time::Instant, u64),
    /// Its first picture was shown (or it ended before one): nothing more to time.
    Done,
}

impl PlayWatch {
    /// One frame: `asked` whether a run is asked for or live, `generation` the Game view's
    /// frame generation, `due` when this frame's input came, `now` the end of the frame. The
    /// time from the ask to `now` when this frame shows the run's first picture.
    pub fn step(
        &mut self,
        asked: bool,
        generation: u64,
        due: std::time::Instant,
        now: std::time::Instant,
    ) -> Option<Duration> {
        match *self {
            Self::Idle if asked => *self = Self::Asked(due, generation),
            Self::Asked(at, g) if generation != g => {
                *self = Self::Done;
                return Some(now.saturating_duration_since(at));
            }
            Self::Asked(..) | Self::Done if !asked => *self = Self::Idle,
            _ => {}
        }
        None
    }
}

/// The counts and sums of a window run, printed by `--stats` on exit.
#[derive(Default)]
pub(crate) struct Stats {
    pub(crate) frames: u64,
    pub(crate) ui: Duration,
    pub(crate) paint: Duration,
    pub(crate) upload: Duration,
    pub(crate) present: Duration,
    pub(crate) view_cpu: Duration,
    pub(crate) view_gpu_ms: f64,
    pub(crate) view_passes: u64,
    /// The frames that declared the interface.
    pub(crate) declares: u64,
    pub(crate) total: Duration,
    pub(crate) worst: Duration,
    pub(crate) pixels: u64,
    pub(crate) uploaded: u64,
    pub(crate) first: Duration,
    /// Each counted frame's work, the interval since the frame before, and the latency from a
    /// scripted input's due time to the end of the frame that showed it.
    pub(crate) work: Series,
    pub(crate) interval: Series,
    pub(crate) latency: Series,
    /// From the input that asked for a run to the end of the frame that showed its first picture.
    pub(crate) play: Series,
    /// Frames of a new window size that were not shown.
    pub(crate) unshown: u64,
}

impl Stats {
    /// The first frame and the spread kept, the averages started again.
    pub(crate) fn keep_spread(self) -> Self {
        Self {
            first: self.first,
            work: self.work,
            interval: self.interval,
            latency: self.latency,
            play: self.play,
            unshown: self.unshown,
            ..Self::default()
        }
    }

    /// The spread line of `--stats`: percentiles, the frames whose work passed [`HELD`] and those
    /// that missed a 60 Hz refresh.
    pub(crate) fn spread(&self, period: Duration) -> String {
        format!(
            "{}, over {} ms {}; {}, late {}; {}; {}",
            self.work.line("work"),
            HELD.as_millis(),
            self.work.over(HELD),
            self.interval.line("interval"),
            late(&self.interval, period),
            self.latency.line("input latency"),
            self.play.line("play to first game frame"),
        )
    }

    /// The resize line of `--stats` for a window given `sizes` new sizes, `late` of them with no
    /// frame in time; `None` for a window that kept its size.
    pub(crate) fn resizes(&self, (sizes, late): (u64, u64)) -> Option<String> {
        let unshown = self.unshown;
        (sizes > 0).then(|| format!("resize: {sizes} sizes, {late} late, {unshown} not shown"))
    }

    /// The averages line of `--stats`.
    pub(crate) fn line(&self) -> String {
        let n = u32::try_from(self.frames.max(1)).unwrap_or(u32::MAX);
        let ms = |d: Duration| (d / n).as_secs_f64() * 1000.0;
        format!(
            "frames {} (first {:.2} ms, {} declared): ui {:.3} ms, paint {:.3} ms, upload {:.3} ms, present {:.3} ms, 3d passes {} (cpu {:.3} ms, gpu {:.3} ms per pass), total {:.3} ms (worst {:.3} ms), painted {} px and uploaded {} px per frame",
            self.frames,
            self.first.as_secs_f64() * 1000.0,
            self.declares,
            ms(self.ui),
            ms(self.paint),
            ms(self.upload),
            ms(self.present),
            self.view_passes,
            per_pass(self.view_cpu.as_secs_f64() * 1000.0, self.view_passes),
            per_pass(self.view_gpu_ms, self.view_passes),
            ms(self.total),
            self.worst.as_secs_f64() * 1000.0,
            self.pixels / self.frames.max(1),
            self.uploaded / self.frames.max(1),
        )
    }
}

#[expect(clippy::cast_precision_loss, reason = "a frame count")]
fn per_pass(total: f64, passes: u64) -> f64 {
    total / passes.max(1) as f64
}

#[cfg(test)]
#[path = "frame_stats_tests.rs"]
mod tests;
