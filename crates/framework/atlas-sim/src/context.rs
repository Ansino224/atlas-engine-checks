//! Context received by each system.

use atlas_core::{Diagnostics, Resources};
use atlas_ecs::{Commands, World, WorldPart};
use atlas_jobs::JobSystem;
use std::ops::Range;

use atlas_math::Pcg32;

/// Everything a system can touch while it runs.
pub struct SimContext<'a> {
    /// Entities and components.
    pub world: &'a mut World,
    /// Global simulation resources.
    pub resources: &'a mut Resources,
    /// Deferred structural changes: applied when this system finishes.
    pub commands: &'a mut Commands,
    /// Thread pool for parallelizing inside the system.
    pub jobs: &'a JobSystem,
    /// Diagnostics hub.
    pub diagnostics: &'a Diagnostics,
    /// Current simulation tick.
    pub tick: u64,
    /// Simulated seconds since the last run of this system: its period when it runs on time,
    /// more after a deferral.
    pub dt: f64,
    /// This system's own generator for this tick: depends only on the seed, the system name
    /// and the tick, never on the thread count or on other systems.
    pub rng: Pcg32,
    /// Slice of the work assigned to this run (see [`System::sliced`](crate::System::sliced)).
    pub slice_index: u32,
    /// Number of slices the work is split into.
    pub slice_count: u32,
}

/// What a parallel system receives: its part of the world (only the components it declared),
/// and what every system gets except the global resources.
pub struct ParContext<'a> {
    /// The columns of the components this system declared.
    pub world: WorldPart<'a>,
    /// Deferred structural changes, applied after the whole stage has run.
    pub commands: &'a mut Commands,
    /// Thread pool for parallelizing inside the system.
    pub jobs: &'a JobSystem,
    /// Diagnostics hub.
    pub diagnostics: &'a Diagnostics,
    /// Current simulation tick.
    pub tick: u64,
    /// Simulated seconds since the last run of this system (see [`SimContext::dt`]).
    pub dt: f64,
    /// This system's own generator for this tick (see [`SimContext::rng`]).
    pub rng: Pcg32,
    /// Slice of the work assigned to this run.
    pub slice_index: u32,
    /// Number of slices the work is split into.
    pub slice_count: u32,
}

impl ParContext<'_> {
    /// The range of elements in `0..len` that this run must process (see
    /// [`SimContext::slice`]).
    #[must_use]
    pub fn slice(&self, len: usize) -> Range<usize> {
        slice_of(len, self.slice_index, self.slice_count)
    }
}

fn slice_of(len: usize, index: u32, count: u32) -> Range<usize> {
    let bound = |i: u32| {
        let scaled = (len as u128 * u128::from(i)) / u128::from(count.max(1));
        usize::try_from(scaled).unwrap_or(len)
    };
    bound(index)..bound(index + 1)
}

impl SimContext<'_> {
    /// Returns the range of elements in `0..len` that this run must process. The `slice_count`
    /// runs of a cycle cover every element exactly once.
    #[must_use]
    pub fn slice(&self, len: usize) -> Range<usize> {
        slice_of(len, self.slice_index, self.slice_count)
    }
}
