//! The section `clock` of a save (SV-3, save-games design 19.6): the tick of the simulation, the
//! events waiting for theirs and where each system stands ([`atlas_sim::Clock`]). The
//! generators of the systems and `SimContext::tick` come from the tick, so a load sets it to the
//! saved one and every random number after it is that of the run that saved. The agenda keeps
//! absolute ticks, so it goes in the same section. What counts the ticks of a process (a
//! recording, `--frames`, the report) is [`ProjectRun::ticks`](crate::project::ProjectRun::ticks),
//! which never goes back.
//!
//! ```text
//! //! atlas clock_state 1
//! { tick: 300,
//!   events: [ { tick: 340, kind: 1, data: 7, entity: { index: 3, generation: 0 } } ],
//!   systems: [ { name: "anim.play", runs: 300, last_run: 299 }, { name: "menu", runs: 0 } ] }
//! ```
//!
//! A save without the section (an older build) starts the clock at zero with no event waiting,
//! as a new run does, and the load says so (`ATL-SAVE-0012`).

use std::collections::BTreeMap;

use atlas_core::{err, AtlasError, Result};
use atlas_ecs::{AllocatorState, Entity, EntityAllocator};
use atlas_format::{Document, Header};
use atlas_reflect::Value;
use atlas_replay::{own_text, read_own_text};
use atlas_save::errors::BAD_WORLD;
use atlas_sim::{Clock, Event, SystemClock};

use crate::run_state::{Read, StateSection};

/// The document type in the header.
const CLOCK_STATE_TYPE: &str = "clock_state"; // fixed: the format name of formats.toml
/// The version this build writes and reads.
pub(crate) const CLOCK_STATE_VERSION: u32 = 1; // fixed: the schema version of the section
/// The most entity slots an identifier of the section may name (a save holds no more entities).
const MAX_INDEX: u32 = 1 << 22; // fixed: 4 194 304 slots, far above any world a save holds

/// The clock of the run.
#[rustfmt::skip]
pub(crate) const CLOCK: StateSection = StateSection { // fixed: the section of the clock
    name: "clock",
    capture: |sim| clock_state_text(&sim.clock()).map(|text| Some(text.into_bytes())),
    read: |saved, _| {
        let clock = match saved.bytes {
            Some(bytes) => clock_state_of(saved.file, bytes)?,
            None => Clock::default(),
        };
        Ok(Read {
            apply: Box::new(move |sim| sim.restore_clock(&clock)),
            // Every run has a clock.
            afresh: saved.bytes.is_none(),
            warnings: Vec::new(),
        })
    },
};

fn uint(value: u64) -> Value {
    Value::UInt(value)
}

/// The text of `clock`.
///
/// # Errors
/// The errors of writing a document (none for these names).
pub(crate) fn clock_state_text(clock: &Clock) -> Result<String> {
    let events = clock
        .events
        .iter()
        .map(|(tick, event)| {
            let mut fields = vec![
                ("tick".to_owned(), uint(*tick)),
                ("kind".to_owned(), uint(u64::from(event.kind))),
                ("data".to_owned(), uint(event.data)),
            ];
            if let Some(entity) = event.entity {
                let key = vec![
                    ("index".to_owned(), uint(u64::from(entity.index()))),
                    (
                        "generation".to_owned(),
                        uint(u64::from(entity.generation())),
                    ),
                ];
                fields.push(("entity".to_owned(), Value::Struct(key)));
            }
            Value::Struct(fields)
        })
        .collect();
    let systems = clock
        .systems
        .iter()
        .map(|system| {
            let mut fields = vec![
                ("name".to_owned(), Value::Str(system.name.clone())),
                ("runs".to_owned(), uint(system.runs)),
            ];
            if let Some(tick) = system.last_run {
                fields.push(("last_run".to_owned(), uint(tick)));
            }
            if let Some(tick) = system.deferred_since {
                fields.push(("deferred_since".to_owned(), uint(tick)));
            }
            Value::Struct(fields)
        })
        .collect();
    own_text(&Document {
        header: Header {
            doc_type: CLOCK_STATE_TYPE.to_owned(),
            version: CLOCK_STATE_VERSION,
            schema: None,
        },
        value: Value::Struct(vec![
            ("tick".to_owned(), uint(clock.tick)),
            ("events".to_owned(), Value::List(events)),
            ("systems".to_owned(), Value::List(systems)),
        ]),
    })
}

fn whole(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::UInt(u) => Some(*u),
        _ => None,
    }
}

/// An optional whole number: absent is `None`, anything but a whole number is refused.
fn maybe(value: Option<&Value>) -> Result<Option<u64>, ()> {
    match value {
        None => Ok(None),
        Some(Value::UInt(u)) => Ok(Some(*u)),
        Some(_) => Err(()),
    }
}

/// The entities of saved identifiers, by identifier. An event may name an entity that is gone,
/// whose identifier is still the one it had, so each is made from its parts, not looked up: one
/// allocator holds every slot up to the highest index once (a second pass for an index that two
/// generations share).
fn entities_at(keys: &[(u32, u32)]) -> Option<BTreeMap<(u32, u32), Entity>> {
    let mut left: Vec<(u32, u32)> = keys.to_vec();
    left.sort_unstable();
    left.dedup();
    let mut out = BTreeMap::new();
    while !left.is_empty() {
        let mut pass: BTreeMap<u32, u32> = BTreeMap::new();
        let mut later = Vec::new();
        for (index, generation) in left.drain(..) {
            if let std::collections::btree_map::Entry::Vacant(slot) = pass.entry(index) {
                slot.insert(generation);
            } else {
                later.push((index, generation));
            }
        }
        left = later;
        let top = *pass.keys().next_back()?;
        if top >= MAX_INDEX {
            return None;
        }
        let slots = usize::try_from(top).ok()? + 1;
        let mut state = AllocatorState {
            generations: vec![0; slots],
            alive: vec![false; slots],
            free: Vec::new(),
        };
        for (&index, &generation) in &pass {
            let slot = usize::try_from(index).ok()?;
            state.generations[slot] = generation;
            state.alive[slot] = true;
        }
        state.free = (0..top).filter(|i| !pass.contains_key(i)).collect();
        for entity in EntityAllocator::from_state(state).ok()?.alive_entities() {
            out.insert((entity.index(), entity.generation()), entity);
        }
    }
    Some(out)
}

/// A saved identifier.
fn key_of(value: &Value) -> Option<(u32, u32)> {
    let index = u32::try_from(whole(value.field("index"))?).ok()?;
    let generation = u32::try_from(whole(value.field("generation"))?).ok()?;
    Some((index, generation))
}

/// A waiting event read from a save: its tick, the event, and the identifier of its entity.
type ReadEvent = (u64, Event, Option<(u32, u32)>);

/// An event, with the identifier of its entity.
fn event_of(value: &Value) -> Option<ReadEvent> {
    let key = match value.field("entity") {
        None => None,
        Some(key) => Some(key_of(key)?),
    };
    let event = Event {
        kind: u32::try_from(whole(value.field("kind"))?).ok()?,
        entity: None,
        data: whole(value.field("data"))?,
    };
    Some((whole(value.field("tick"))?, event, key))
}

fn system_of(value: &Value) -> Option<SystemClock> {
    let Some(Value::Str(name)) = value.field("name") else {
        return None;
    };
    Some(SystemClock {
        name: name.clone(),
        runs: whole(value.field("runs"))?,
        last_run: maybe(value.field("last_run")).ok()?,
        deferred_since: maybe(value.field("deferred_since")).ok()?,
    })
}

/// Reads the section of the save `file`, and checks that the clock could be: no event before
/// its tick, no system that ran or waits at or after it.
///
/// # Errors
/// `ATL-SAVE-0010` for a section that is not this document or a clock that never was; the
/// errors of the format.
pub(crate) fn clock_state_of(file: &str, bytes: &[u8]) -> Result<Clock> {
    let bad = |reason: &str| -> AtlasError { err!(BAD_WORLD, file = file, reason = reason) };
    let not_this = || bad("its clock section is not a clock state");
    let text = std::str::from_utf8(bytes).map_err(|_| not_this())?;
    let document = read_own_text(file, text)?;
    if document.header.doc_type != CLOCK_STATE_TYPE {
        return Err(not_this());
    }
    document.expect_version(file, CLOCK_STATE_VERSION)?;
    let value = &document.value;
    let (Some(tick), Some(Value::List(events)), Some(Value::List(systems))) = (
        whole(value.field("tick")),
        value.field("events"),
        value.field("systems"),
    ) else {
        return Err(not_this());
    };
    let mut clock = Clock {
        tick,
        events: Vec::with_capacity(events.len()),
        systems: systems
            .iter()
            .map(|system| system_of(system).ok_or_else(not_this))
            .collect::<Result<_>>()?,
    };
    let read: Vec<_> = events
        .iter()
        .map(|event| event_of(event).ok_or_else(not_this))
        .collect::<Result<_>>()?;
    let keys: Vec<(u32, u32)> = read.iter().filter_map(|(_, _, key)| *key).collect();
    let entities = entities_at(&keys).ok_or_else(not_this)?;
    for (at, mut event, key) in read {
        event.entity = key.and_then(|key| entities.get(&key).copied());
        clock.events.push((at, event));
    }
    if clock.events.iter().any(|(at, _)| *at < tick) {
        return Err(bad("its clock has an event before its tick"));
    }
    let late = |at: Option<u64>| at.is_some_and(|at| at >= tick);
    if clock
        .systems
        .iter()
        .any(|s| late(s.last_run) || late(s.deferred_since))
    {
        return Err(bad("its clock has a system that ran after its tick"));
    }
    Ok(clock)
}

#[cfg(test)]
#[path = "clock_state_tests.rs"]
mod tests;
