// fixed-constants: bits of a word
//! Entities at rest: the [`Asleep`] component and the index of the entities that are awake.

use std::any::TypeId;

use atlas_ecs::{ChunkKey, ChunkView, Component, Entity, Timeline, World};
use atlas_reflect::reflect;

/// The entity does nothing until it is woken. Being a component, sleep is in the world hash, in a
/// snapshot and in a save when the type is registered ([`crate::register_components`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Asleep {
    /// The step of the world ([`World::step`]) at which [`ActiveSet::advance`] wakes the entity;
    /// `None` until something does.
    pub until: Option<u64>,
}

reflect!(Asleep: Persisted { until: Option<u64> });

impl Asleep {
    /// Asleep from the step `now` ([`World::step`]) for `ticks` steps of the world.
    #[must_use]
    pub fn for_ticks(now: u64, ticks: u64) -> Self {
        Self {
            until: Some(now.saturating_add(ticks)),
        }
    }
}

/// What the set keeps of a chunk whose entities are asleep.
#[derive(Clone, Copy, Debug)]
struct SleepingChunk {
    key: ChunkKey,
    /// The tick of the world when the chunk was read: a write since then has it or a later one.
    read: u64,
    /// The first step at which one of its entities wakes by itself, if one does.
    first: Option<u64>,
}

/// The entities with a component `T` that are not [`Asleep`], in entity order, for a system that
/// works on those alone.
///
/// The components are the state and this is an index of them: it is the same set for the same
/// world, whatever made it so (a restore, a swap of the world, a command, another set), once
/// [`advance`](Self::advance) or [`refresh`](Self::refresh) has seen it. A sleep or a wake through
/// the set costs the index nothing more; after another change of what the world holds, the next
/// of those two reads the awake entities again.
///
/// Having the component counts, turned off or not (`World::set_enabled`).
#[derive(Debug)]
pub struct ActiveSet {
    /// The component `T`.
    member: TypeId,
    /// A bit for each slot of the world.
    active: Vec<u64>,
    /// The entity of each slot whose bit is set.
    slots: Vec<Entity>,
    len: usize,
    /// The chunks of members asleep, by key.
    asleep: Vec<SleepingChunk>,
    /// The world the index is of: its timeline and structure.
    seen: Option<(Timeline, u64)>,
}

impl ActiveSet {
    /// The set of the entities with a component `T`, empty until it has seen a world.
    #[must_use]
    pub fn of<T: Component>() -> Self {
        Self {
            member: TypeId::of::<T>(),
            active: Vec::new(),
            slots: Vec::new(),
            len: 0,
            asleep: Vec::new(),
            seen: None,
        }
    }

    /// Whether the entity is active.
    #[must_use]
    pub fn contains(&self, entity: Entity) -> bool {
        let slot = entity.index() as usize;
        self.is_set(slot) && self.slots[slot] == entity
    }

    /// The number of active entities.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether there are no active entities.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The active entities in entity order.
    pub fn iter(&self) -> impl Iterator<Item = Entity> + '_ {
        self.active.iter().enumerate().flat_map(move |(at, &word)| {
            let rest = |word: u64| (word != 0).then_some(word);
            std::iter::successors(rest(word), move |word| rest(word & (word - 1)))
                .map(move |word| self.slots[at * 64 + word.trailing_zeros() as usize])
        })
    }

    /// Puts the entity to sleep, or changes until when it does; `false` if it does not exist.
    pub fn sleep(&mut self, world: &mut World, entity: Entity, asleep: Asleep) -> bool {
        self.turn(world, entity, false, |world| world.insert(entity, asleep))
    }

    /// Wakes the entity now; `false` if it was not asleep.
    pub fn wake(&mut self, world: &mut World, entity: Entity) -> bool {
        self.turn(world, entity, true, |world| world.remove::<Asleep>(entity))
    }

    /// Changes the component and the index together, so that the index stays that of the world.
    fn turn(
        &mut self,
        world: &mut World,
        entity: Entity,
        active: bool,
        change: impl FnOnce(&mut World) -> bool,
    ) -> bool {
        let fresh = self.is_of(world);
        if !change(world) {
            return false;
        }
        if world.contains_id(entity, self.member) {
            self.mark(entity, active);
        }
        if let Some(seen) = self.seen.as_mut().filter(|_| fresh) {
            seen.1 = world.structure();
        }
        true
    }

    /// Wakes the entities of the set that sleep until `step` or before and brings the index up to
    /// date; returns how many it woke. A system calls it first, with [`World::step`]: that stands
    /// still while the game is paused, and the ticks do not.
    pub fn advance(&mut self, world: &mut World, step: u64) -> usize {
        let mut due = self.read(world, Some(step));
        // In entity order: the rows of the world do not depend on how it was stored.
        due.sort_unstable();
        due.retain(|&entity| self.wake(world, entity));
        due.len()
    }

    /// The first step at which an entity of the set wakes by itself.
    pub fn next_wake(&mut self, world: &World) -> Option<u64> {
        self.refresh(world);
        self.asleep.iter().filter_map(|chunk| chunk.first).min()
    }

    /// Makes the index that of `world`, without waking anybody.
    pub fn refresh(&mut self, world: &World) {
        self.read(world, None);
    }

    /// Makes the index that of `world`; gives the members that sleep until `step` or before.
    fn read(&mut self, world: &World, step: Option<u64>) -> Vec<Entity> {
        if !self.is_of(world) {
            self.active.fill(0);
            self.len = 0;
            for chunk in world.chunk_views() {
                if has(&chunk, self.member) && !has(&chunk, TypeId::of::<Asleep>()) {
                    for &entity in chunk.entities() {
                        self.mark(entity, true);
                    }
                }
            }
            let timeline = world.timeline();
            if self.seen.as_ref().is_none_or(|seen| seen.0 != timeline) {
                // The ticks of another run say nothing of what was read.
                self.asleep.clear();
            }
            self.seen = Some((timeline, world.structure()));
        }
        let is_due =
            |until: Option<u64>| until.zip(step).is_some_and(|(until, step)| until <= step);
        let mut due = Vec::new();
        let mut asleep = Vec::with_capacity(self.asleep.len());
        for chunk in world.chunk_views().filter(|c| has(c, self.member)) {
            let Ok(column) = chunk.type_ids().binary_search(&TypeId::of::<Asleep>()) else {
                continue;
            };
            let known = self.known(chunk.key()).copied();
            let known = known.filter(|known| chunk.change_ticks()[column] < known.read);
            if let Some(known) = known.filter(|known| !is_due(known.first)) {
                asleep.push(known);
                continue;
            }
            let rows = sleepers(&chunk);
            let to_wake = rows.iter().zip(chunk.entities());
            due.extend(
                to_wake
                    .filter(|(a, _)| is_due(a.until))
                    .map(|(_, entity)| *entity),
            );
            asleep.push(SleepingChunk {
                key: chunk.key(),
                read: world.tick(),
                // Those to wake count: waking them writes the chunk, and if one stays it is due.
                first: rows.iter().filter_map(|a| a.until).min(),
            });
        }
        self.asleep = asleep;
        due
    }

    /// Whether the index is of the world as it is now.
    fn is_of(&self, world: &World) -> bool {
        let same =
            |seen: &(Timeline, u64)| seen.1 == world.structure() && seen.0 == world.timeline();
        self.seen.as_ref().is_some_and(same)
    }

    fn known(&self, key: ChunkKey) -> Option<&SleepingChunk> {
        let at = self.asleep.binary_search_by_key(&key, |chunk| chunk.key);
        at.ok().map(|at| &self.asleep[at])
    }

    fn is_set(&self, slot: usize) -> bool {
        self.active
            .get(slot / 64)
            .is_some_and(|word| word & (1 << (slot % 64)) != 0)
    }

    fn mark(&mut self, entity: Entity, active: bool) {
        let slot = entity.index() as usize;
        let bit = 1 << (slot % 64);
        if active {
            if self.slots.len() <= slot {
                self.slots.resize(slot + 1, entity);
                self.active.resize(slot / 64 + 1, 0);
            }
            self.len += usize::from(!self.is_set(slot));
            self.active[slot / 64] |= bit;
            self.slots[slot] = entity;
        } else if self.contains(entity) {
            self.len -= 1;
            self.active[slot / 64] &= !bit;
        }
    }
}

fn has(chunk: &ChunkView<'_>, id: TypeId) -> bool {
    chunk.type_ids().binary_search(&id).is_ok()
}

/// The sleep of each entity of the chunk, none if they are awake.
fn sleepers<'w>(chunk: &ChunkView<'w>) -> &'w [Asleep] {
    let column = chunk.column(TypeId::of::<Asleep>());
    let rows = column.and_then(|column| column.downcast_ref::<Vec<Asleep>>());
    rows.map_or(&[], Vec::as_slice)
}

#[cfg(test)]
#[path = "active_tests.rs"]
mod tests;
