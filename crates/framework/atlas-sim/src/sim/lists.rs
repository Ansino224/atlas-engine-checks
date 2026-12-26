//! The lists a step fills and empties again, kept from tick to tick so that a warm one asks for no
//! memory. A child of the `sim` module.

use atlas_ecs::WorldPart;

use super::run::{Outcome, Task};
use super::Simulation;
use crate::System;

/// The room of the lists of a step. A step takes it out and puts it back at its end, also when it
/// failed; what is in it means nothing between steps.
#[derive(Default)]
pub(super) struct Lists {
    /// The systems the tick runs, by their index, in the order they go.
    pub(super) due: Vec<usize>,
    pub(super) batch: BatchLists,
}

/// The lists of a batch of parallel systems. Those that hold borrows are empty between two batches
/// and go through [`atlas_ecs::recycle`], which keeps their room.
#[derive(Default)]
pub(super) struct BatchLists {
    /// The systems the budget lets run, by their index.
    pub(super) admitted: Vec<usize>,
    /// Every system of the simulation; those that run are taken out.
    pub(super) systems: Vec<Option<&'static mut System>>,
    pub(super) tasks: Vec<Task<'static>>,
    pub(super) parts: Vec<WorldPart<'static>>,
    /// The first attempt of each admitted system.
    pub(super) outcomes: Vec<Outcome>,
}

impl Simulation {
    /// Takes the events of `tick` out of the agenda and puts the systems that are due in `due`: the
    /// ones deferred first, longest wait first, then in the order of the schedule.
    pub(super) fn fill_due(&mut self, due: &mut Vec<usize>, tick: u64) {
        // Events left by a step that failed at this tick are still due; the clock did not move.
        let left = !self.due_events.is_empty();
        self.agenda.take_due(tick, &mut self.due_events);
        if left {
            self.due_events.sort_unstable();
        }
        let has_events = !self.due_events.is_empty();
        let groups = &self.groups;
        // A disabled group's systems forget any deferral, so they do not keep a place in the queue,
        // and their last run, so the time they were off is not owed to them.
        for system in &mut self.systems {
            if system.group.is_some_and(|g| !groups[g].enabled) {
                system.deferred_since = None;
                system.last_run = None;
            }
        }
        let systems = &self.systems;
        due.clear();
        due.extend((0..systems.len()).filter(|&i| {
            let s = &systems[i];
            !s.quarantined
                && s.group.is_none_or(|g| groups[g].enabled)
                && if s.on_events {
                    has_events
                } else {
                    s.deferred_since.is_some()
                        || (tick + u64::from(s.phase)).is_multiple_of(u64::from(s.period))
                }
        }));
        // No two keys are equal: every system has a rank of its own.
        due.sort_unstable_by_key(|&i| {
            let since = systems[i].deferred_since;
            let rank = self.schedule.as_ref().map_or(i, |s| s.rank(i));
            (since.is_none(), since.unwrap_or(0), rank)
        });
    }

    /// The stage of the system registered at `index`.
    pub(super) fn stage_of(&self, index: usize) -> usize {
        self.schedule
            .as_ref()
            .map_or(usize::MAX, |s| s.stage_of(index))
    }
}
