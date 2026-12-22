//! The agenda of the discrete-event mode: events waiting for their tick.

use std::collections::BTreeMap;

use atlas_ecs::Entity;
use atlas_math::Fnv1a64;

/// A plain-data event: what a kind means is the project's. Events due on the same tick are
/// dispatched sorted by `(kind, entity, data)` (the field order), so the order in which they
/// were scheduled does not change the result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Event {
    /// The kind of event, chosen by the project.
    pub kind: u32,
    /// The entity the event concerns, if any.
    pub entity: Option<Entity>,
    /// A value carried by the event.
    pub data: u64,
}

/// The clock of a simulation as a save keeps it (save-games design 19.6): the tick, the events
/// waiting for theirs and where each system stands, so a load goes on as the run that saved
/// (`Simulation::clock`, `Simulation::restore_clock`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    /// The next tick to run (the ticks already simulated).
    pub tick: u64,
    /// The waiting events with their ticks, in dispatch order.
    pub events: Vec<(u64, Event)>,
    /// Where each system stands, in registration order.
    pub systems: Vec<SystemClock>,
}

/// Where one system stands on the clock: what its `dt`, its slice and a deferral come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemClock {
    /// The system's name.
    pub name: String,
    /// How many times it ran.
    pub runs: u64,
    /// The tick of its last run.
    pub last_run: Option<u64>,
    /// The tick since which it waits for room in the budget.
    pub deferred_since: Option<u64>,
}

/// Events keyed by the tick they are due on, each tick's list in scheduling order.
#[derive(Debug, Default)]
pub(crate) struct Agenda {
    events: BTreeMap<u64, Vec<Event>>,
}

impl Agenda {
    /// Adds `event` for tick `at`, after the events already scheduled for that tick.
    pub(crate) fn schedule(&mut self, at: u64, event: Event) {
        self.events.entry(at).or_default().push(event);
    }

    /// Adds the events a run scheduled, in the order it scheduled them.
    pub(crate) fn extend(&mut self, events: Vec<(u64, Event)>) {
        for (at, event) in events {
            self.schedule(at, event);
        }
    }

    /// The waiting events with their ticks, in dispatch order.
    pub(crate) fn waiting(&self) -> Vec<(u64, Event)> {
        let mut out = Vec::new();
        for (tick, events) in &self.events {
            let mut sorted = events.clone();
            sorted.sort();
            out.extend(sorted.into_iter().map(|event| (*tick, event)));
        }
        out
    }

    /// The first tick with an event.
    pub(crate) fn next(&self) -> Option<u64> {
        self.events.keys().next().copied()
    }

    /// Removes the events due up to and including `tick`, in dispatch order: by tick, then by
    /// `(kind, entity, data)`; identical events keep their scheduling order (a stable sort).
    pub(crate) fn take_due(&mut self, tick: u64) -> Vec<Event> {
        let later = self.events.split_off(&tick.saturating_add(1));
        let due = std::mem::replace(&mut self.events, later);
        let mut out = Vec::new();
        for (_, mut events) in due {
            events.sort();
            out.extend(events);
        }
        out
    }

    /// The hash of the waiting events in dispatch order, each with its tick.
    pub(crate) fn hash(&self) -> u64 {
        let mut hasher = Fnv1a64::new();
        for (tick, event) in self.waiting() {
            hasher.write(&tick.to_le_bytes());
            hasher.write(&event.kind.to_le_bytes());
            match event.entity {
                None => hasher.write(&[0]),
                Some(entity) => {
                    hasher.write(&[1]);
                    hasher.write(&entity.index().to_le_bytes());
                    hasher.write(&entity.generation().to_le_bytes());
                }
            }
            hasher.write(&event.data.to_le_bytes());
        }
        hasher.finish()
    }
}
