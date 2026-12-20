//! Context received by each system.

use atlas_core::{Diagnostics, Resources};
use atlas_ecs::{Commands, World, WorldPart};
use atlas_jobs::JobSystem;
use std::ops::Range;

use atlas_math::Pcg32;

use crate::Event;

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
    /// The events due this tick, in dispatch order (see [`SimContext::events`]).
    pub(crate) events: &'a [Event],
    /// The events this run scheduled, with their tick: kept only if the run succeeds.
    pub(crate) scheduled: &'a mut Vec<(u64, Event)>,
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
    /// The events due this tick, in dispatch order (see [`SimContext::events`]).
    pub(crate) events: &'a [Event],
    /// The events this run scheduled, with their tick: kept only if the run succeeds.
    pub(crate) scheduled: &'a mut Vec<(u64, Event)>,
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

/// Schedules `event` `ticks` ticks after `tick`, 0 treated as 1 (the tick being run has
/// already been dispatched).
fn schedule_after(scheduled: &mut Vec<(u64, Event)>, tick: u64, ticks: u64, event: Event) {
    scheduled.push((tick.saturating_add(ticks.max(1)), event));
}

impl SimContext<'_> {
    /// The events due this tick, sorted by `(kind, entity, data)`: the same slice for every
    /// system of the tick, empty on a tick without events.
    #[must_use]
    pub fn events(&self) -> &[Event] {
        self.events
    }

    /// Schedules `event` for `ticks` ticks from now (0 is treated as 1). It joins the agenda
    /// when this run succeeds; a failed run's events are dropped with its commands.
    pub fn schedule_in(&mut self, ticks: u64, event: Event) {
        schedule_after(self.scheduled, self.tick, ticks, event);
    }
}

impl ParContext<'_> {
    /// The events due this tick (see [`SimContext::events`]).
    #[must_use]
    pub fn events(&self) -> &[Event] {
        self.events
    }

    /// Schedules `event` for `ticks` ticks from now (see [`SimContext::schedule_in`]). The
    /// events of a stage join the agenda in system order, so the thread count does not matter.
    pub fn schedule_in(&mut self, ticks: u64, event: Event) {
        schedule_after(self.scheduled, self.tick, ticks, event);
    }
}
