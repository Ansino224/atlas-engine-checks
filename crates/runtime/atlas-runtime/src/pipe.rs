//! The pipe between the simulation and the renderer: the two latest snapshots.
//!
//! The simulation **publishes** a snapshot after each tick; the renderer takes a **view** of the
//! two latest whenever it wants a frame. Nothing is queued: a renderer that is slower than the
//! simulation skips snapshots, and one that is faster draws the same pair again with a larger
//! blend. Both sides only hold a short lock to swap or clone a reference.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::Snapshot;

/// What the renderer draws: the interpolated picture and how it was made.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// How many simulation ticks ran for this frame (0 when the view came from the pipe alone).
    pub ticks: u32,
    /// How far between the two latest snapshots the picture is, `0..=1`.
    pub alpha: f64,
    /// The picture.
    pub snapshot: Snapshot,
}

struct State {
    earlier: Arc<Snapshot>,
    later: Arc<Snapshot>,
    published: u64,
    at: Instant,
}

/// The two latest snapshots, shared between the simulation and the renderer.
#[derive(Default)]
pub struct SnapshotPipe {
    state: Mutex<Option<State>>,
}

impl SnapshotPipe {
    /// An empty pipe.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Option<State>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes `snapshot` the newest one; the one that was newest becomes the earlier one. The
    /// first snapshot is both.
    pub fn publish(&self, snapshot: Snapshot) {
        let later = Arc::new(snapshot);
        let mut state = self.lock();
        let (earlier, published) = match state.take() {
            Some(old) => (old.later, old.published + 1),
            None => (Arc::clone(&later), 1),
        };
        *state = Some(State {
            earlier,
            later,
            published,
            at: Instant::now(),
        });
    }

    /// The earlier and the later snapshot, or `None` before the first one.
    #[must_use]
    pub fn latest(&self) -> Option<(Arc<Snapshot>, Arc<Snapshot>)> {
        self.lock()
            .as_ref()
            .map(|s| (Arc::clone(&s.earlier), Arc::clone(&s.later)))
    }

    /// How many snapshots have been published.
    #[must_use]
    pub fn published(&self) -> u64 {
        self.lock().as_ref().map_or(0, |s| s.published)
    }

    /// When the newest snapshot was published.
    #[must_use]
    pub fn published_at(&self) -> Option<Instant> {
        self.lock().as_ref().map(|s| s.at)
    }

    /// The picture for a frame drawn at `now`, when the simulation runs on its own thread at one
    /// tick per `step`: the two latest snapshots blended by the time since the newest was
    /// published (it is never extrapolated past the newest tick).
    #[must_use]
    pub fn view(&self, now: Instant, step: Duration) -> Option<View> {
        let (earlier, later, at) = {
            let state = self.lock();
            let s = state.as_ref()?;
            (Arc::clone(&s.earlier), Arc::clone(&s.later), s.at)
        };
        let alpha = if step.is_zero() {
            1.0
        } else {
            (now.saturating_duration_since(at).as_secs_f64() / step.as_secs_f64()).min(1.0)
        };
        Some(View {
            ticks: 0,
            alpha,
            snapshot: Snapshot::interpolate(&earlier, &later, alpha),
        })
    }
}
