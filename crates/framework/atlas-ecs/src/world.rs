// fixed-constants: storage layout; changes chunk order and snapshot layout
//! World: entities, archetypes and their chunks.

use std::any::TypeId;
use std::collections::HashMap; // api-style: allow(hash) key lookups only, never iterated
use std::num::NonZeroU32;
use std::sync::Arc;

use atlas_core::{err, AtlasError, Result};

use crate::archetype::{Archetype, Chunk};
use crate::bundle::Bundle;
use crate::component::{Column, Component};
use crate::enable::Disabled;
use crate::entity::{AllocatorState, Entity, EntityAllocator};
use crate::errors;
use crate::lod::{LevelWriter, SimLod, Steps};
use crate::observer::{Events, Observer};

/// Entities per chunk.
pub const CHUNK_CAPACITY: usize = 4096;

#[derive(Clone, Copy)]
pub(crate) struct Location {
    pub(crate) archetype: usize,
    pub(crate) chunk: usize,
    row: usize,
}

/// A [`Location`] as the index of identifiers keeps it: 12 bytes, and none more for "no location".
#[derive(Clone, Copy)]
pub(crate) struct PackedLocation {
    archetype: u32,
    chunk: u32,
    /// The row plus one.
    row: NonZeroU32,
}

impl PackedLocation {
    /// `None` if a part does not fit; `chunk_with_space` gives no such chunk.
    fn new(loc: Location) -> Option<Self> {
        Some(Self {
            archetype: u32::try_from(loc.archetype).ok()?,
            chunk: u32::try_from(loc.chunk).ok()?,
            row: NonZeroU32::new(u32::try_from(loc.row + 1).ok()?)?,
        })
    }

    fn unpack(self) -> Location {
        Location {
            archetype: self.archetype as usize,
            chunk: self.chunk as usize,
            row: self.row.get() as usize - 1,
        }
    }
}

/// The error of a world whose identifiers or chunks ran out.
fn full(what: impl std::fmt::Display) -> AtlasError {
    err!(errors::WORLD_FULL, what = what)
}

/// The run of ticks a world is in ([`World::timeline`]). Two are equal only when they come from
/// the same world with no step back of its tick in between: a holder of one that finds the world
/// with another knows that the change ticks it has read say nothing about this world.
#[derive(Clone, Debug, Default)]
pub struct Timeline(Arc<()>);

impl PartialEq for Timeline {
    /// Whether it is the same allocation; a kept copy holds it, so its address is not reused.
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Timeline {}

fn no_chunk() -> AtlasError {
    full("the chunks of an archetype are used up")
}

/// Container of entities and their components.
pub struct World {
    pub(crate) entities: EntityAllocator,
    pub(crate) locations: Vec<Option<PackedLocation>>,
    pub(crate) archetypes: Vec<Archetype>,
    pub(crate) index: HashMap<Vec<TypeId>, usize>,
    /// By archetype, where an entity goes when it gains a component, or loses it if it has it
    /// ([`World::turned`]): the moves made so far.
    turns: Vec<Vec<(TypeId, usize)>>,
    pub(crate) tick: u64,
    /// Bumped by every whole-world restore or swap; not part of the world's content or hash.
    pub(crate) generation: u64,
    /// Another one after every step back of `tick`; not part of the world's content or hash.
    timeline: Timeline,
    /// Bumped by every change of an entity's place; not part of the world's content or hash.
    structure: u64,
    /// The steps the world has run, when something counts them (see `lod`).
    pub(crate) steps: Option<Steps>,
    pub(crate) periods: [u32; SimLod::COUNT],
    /// Disabled components, by type and entity (see `enable`).
    pub(crate) disabled: Disabled,
    /// Registered observers, in run order (see `observer`).
    pub(crate) observers: Vec<Observer>,
    /// What happened to observed components since the last observer run.
    pub(crate) events: Events,
}

impl Default for World {
    fn default() -> Self {
        Self {
            entities: EntityAllocator::default(),
            locations: Vec::new(),
            archetypes: Vec::new(),
            index: HashMap::new(),
            turns: Vec::new(),
            tick: 0,
            generation: 0,
            timeline: Timeline::default(),
            structure: 0,
            steps: None,
            periods: SimLod::default_periods(),
            disabled: Disabled::new(),
            observers: Vec::new(),
            events: Events::default(),
        }
    }
}

impl World {
    /// Creates an empty world.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Current tick of the world.
    #[must_use]
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// Sets the current tick (when restoring a snapshot). A step back starts another
    /// [`timeline`](Self::timeline): the writes that follow carry ticks a reader may have seen.
    pub fn set_tick(&mut self, tick: u64) {
        if tick < self.tick {
            self.timeline = Timeline::default();
        }
        self.tick = tick;
    }

    /// The run of ticks this world is in. It moves with the world (a swap, an assignment over
    /// another one) and is another one for every new world and after [`set_tick`](Self::set_tick)
    /// went back, so while it is the same, a chunk whose change ticks are the same and older than
    /// the last read was not written ([`ChunkView::change_ticks`](crate::ChunkView::change_ticks)).
    /// It is not part of the content or of a hash.
    #[must_use]
    pub fn timeline(&self) -> Timeline {
        self.timeline.clone()
    }

    /// The version of what this world stores where: another one after an entity appears, leaves,
    /// gains or loses a component or changes its level of detail; a write to a component keeps
    /// it. While it and the [`timeline`](Self::timeline) are the same, so are the entities that
    /// have a set of components. It is not part of the content or of a hash.
    #[must_use]
    pub fn structure(&self) -> u64 {
        self.structure
    }

    /// Generation of the world: 0 for a new world, bumped by every whole-world restore
    /// ([`restore_allocator`](Self::restore_allocator)) or swap ([`replace`](Self::replace)).
    /// A system that keeps state about the world (change ticks it has read) compares it to
    /// know the world under it was swapped. It is not part of the content or of a hash.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Puts `new` in place of this world and returns the old one. The incoming world gets a
    /// generation above both, so a holder of this world sees the swap even when `new` is fresh. If
    /// the steps of this one are counted, those of `new` are too: it runs from the next count on.
    #[must_use = "the old world is returned; drop it with `let _ =`"]
    pub fn replace(&mut self, mut new: World) -> World {
        new.generation = self.generation.max(new.generation).saturating_add(1);
        new.steps = new.steps.or(self.steps.map(|_| Steps::UNKNOWN));
        std::mem::replace(self, new)
    }

    /// State of the identifier allocator, to store it in a snapshot.
    #[must_use]
    pub fn allocator_state(&self) -> AllocatorState {
        self.entities.state()
    }

    /// Restores the identifier allocator in an **empty** world: creates, without components, the
    /// same live entities (returned in index order) and leaves slot reuse exactly as it was, so
    /// that subsequent entities get the same identifiers as in the original world.
    ///
    /// # Errors
    /// `ATL-ECS-0003` if the world already has entities or slots and `ATL-ECS-0004` if the state is
    /// not consistent (nothing is changed).
    pub fn restore_allocator(&mut self, state: AllocatorState) -> Result<Vec<Entity>> {
        if !self.locations.is_empty() || self.entities.alive_count() != 0 {
            return Err(err!(errors::NOT_EMPTY));
        }
        let allocator = EntityAllocator::from_state(state)?;
        let alive = allocator.alive_entities();
        self.entities = allocator;
        self.generation = self.generation.saturating_add(1);
        let arch_id = self.find_or_create(Vec::new());
        for &entity in &alive {
            let arch = &mut self.archetypes[arch_id];
            let chunk_id = arch
                .chunk_with_space(SimLod::Active, 0)
                .ok_or_else(no_chunk)?;
            let chunk = &mut arch.chunks[chunk_id];
            chunk.entities.push(entity);
            chunk.touch_all(self.tick);
            let row = chunk.entities.len() - 1;
            self.set_location(
                entity,
                Some(Location {
                    archetype: arch_id,
                    chunk: chunk_id,
                    row,
                }),
            );
        }
        Ok(alive)
    }

    /// Advances to the next tick: change marks and per-level scheduling are measured in ticks.
    pub fn advance_tick(&mut self) {
        self.tick += 1;
    }

    /// Level of detail of the entity.
    #[must_use]
    pub fn lod_of(&self, entity: Entity) -> Option<SimLod> {
        let loc = self.locate(entity)?;
        Some(self.archetypes[loc.archetype].chunks[loc.chunk].lod)
    }

    /// Changes the entity's level of detail by moving it to a chunk of that level and of its turn in it.
    /// Returns `false` if the entity does not exist or the world has no room for another chunk.
    /// Only the level arbiter and a restore have the [`LevelWriter`].
    pub fn set_lod(&mut self, _writer: &LevelWriter, entity: Entity, lod: SimLod) -> bool {
        let Some(loc) = self.locate(entity) else {
            return false;
        };
        let (tick, phase) = (self.tick, self.phase_of(entity, lod));
        let arch = &mut self.archetypes[loc.archetype];
        if arch.chunks[loc.chunk].lod == lod {
            return true;
        }
        let Some(dst_chunk) = arch.chunk_with_space(lod, phase) else {
            return false;
        };
        let Ok([src, dst]) = arch.chunks.get_disjoint_mut([loc.chunk, dst_chunk]) else {
            return false;
        };
        for (from, to) in src.columns.iter_mut().zip(dst.columns.iter_mut()) {
            from.move_row_to(loc.row, to.as_mut());
        }
        src.entities.swap_remove(loc.row);
        let moved = src.entities.get(loc.row).copied();
        dst.entities.push(entity);
        let row = dst.entities.len() - 1;
        src.touch_all(tick);
        dst.touch_all(tick);
        if let Some(moved) = moved {
            self.set_location(moved, Some(loc));
        }
        self.set_location(
            entity,
            Some(Location {
                archetype: loc.archetype,
                chunk: dst_chunk,
                row,
            }),
        );
        self.archetypes[loc.archetype].release_if_empty(loc.chunk);
        true
    }

    /// Number of live entities.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entities.alive_count()
    }

    /// Returns whether there are no live entities.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Number of distinct archetypes created so far.
    #[must_use]
    pub fn archetype_count(&self) -> usize {
        self.archetypes.len()
    }

    /// All live entities, in storage order (not a stable order across worlds).
    pub fn iter_entities(&self) -> impl Iterator<Item = Entity> + '_ {
        self.archetypes
            .iter()
            .flat_map(|arch| arch.chunks.iter())
            .flat_map(|chunk| chunk.entities.iter().copied())
    }

    /// The `nth` entity of [`World::iter_entities`] (0 is the first), in a step per chunk: with
    /// [`World::len`] it picks entities without listing them all.
    #[must_use]
    pub fn nth_entity(&self, mut nth: usize) -> Option<Entity> {
        for chunk in self.archetypes.iter().flat_map(|arch| &arch.chunks) {
            match nth.checked_sub(chunk.entities.len()) {
                Some(left) => nth = left,
                None => return chunk.entities.get(nth).copied(),
            }
        }
        None
    }

    /// Returns whether the entity is still alive.
    #[must_use]
    pub fn is_alive(&self, entity: Entity) -> bool {
        self.entities.is_alive(entity)
    }

    /// The identifiers the next `count` entities made in this world will have, in order, without
    /// making them: the freed slots last freed first, then new slots. A spawn of `count` entities
    /// one after another, with nothing removed in between, makes exactly these.
    #[must_use]
    pub fn next_entities(&self, count: usize) -> Vec<Entity> {
        (0..count).map(|nth| self.entities.upcoming(nth)).collect()
    }

    /// The `nth` of [`World::next_entities`] (0 is the next one), in constant time.
    #[must_use]
    pub fn next_entity(&self, nth: usize) -> Entity {
        self.entities.upcoming(nth)
    }

    /// How many of the next entities reuse a freed slot: the first `reusable()` of
    /// [`World::next_entities`]; those after it take new slots, generation 0.
    #[must_use]
    pub fn reusable(&self) -> usize {
        self.entities.reusable()
    }

    /// The live entity whose slot is `index` and generation `generation` (the two numbers of
    /// [`Entity::index`] and [`Entity::generation`]), if there is one.
    #[must_use]
    pub fn live_entity(&self, index: u32, generation: u32) -> Option<Entity> {
        self.entities.live(index, generation)
    }

    /// Creates an entity with the components of the bundle.
    ///
    /// # Errors
    /// If the bundle repeats a component type.
    pub fn spawn<B: Bundle>(&mut self, bundle: B) -> Result<Entity> {
        let (arch_id, map) = self.home_of::<B>()?;
        let chunk_id = self.archetypes[arch_id]
            .chunk_with_space(SimLod::Active, 0)
            .ok_or_else(no_chunk)?;
        let mut spawned = Vec::with_capacity(1);
        let run = std::iter::once(bundle);
        self.fill_chunk(arch_id, chunk_id, &map, run, &mut spawned)?;
        Ok(spawned[0])
    }

    /// The archetype of the bundle and the column of each of its components.
    fn home_of<B: Bundle>(&mut self) -> Result<(usize, Vec<usize>)> {
        let ids = B::type_ids();
        if let Some(repeated) = (1..ids.len()).find(|&i| ids[..i].contains(&ids[i])) {
            return Err(err!(
                errors::DUPLICATE_COMPONENT,
                component = B::type_names()[repeated]
            ));
        }
        let arch_id = self.find_or_create(B::empty_columns());
        let map: Vec<usize> = ids
            .iter()
            .filter_map(|id| self.archetypes[arch_id].column_index(*id))
            .collect();
        Ok((arch_id, map))
    }

    /// Creates many entities of the same bundle type.
    ///
    /// # Errors
    /// If the bundle repeats a component type, or the identifiers run out (`ATL-ECS-0007`; the
    /// entities of the full chunks before that stay).
    pub fn spawn_batch<B: Bundle>(
        &mut self,
        bundles: impl IntoIterator<Item = B>,
    ) -> Result<Vec<Entity>> {
        let (arch_id, map) = self.home_of::<B>()?;
        let mut bundles = bundles.into_iter().fuse();
        let mut spawned = Vec::with_capacity(bundles.size_hint().0);
        // One chunk at a time goes through a buffer: the code of the iterator has ended before the
        // world changes, so it cannot leave a row half written.
        let mut run = Vec::new();
        while let Some(first) = bundles.next() {
            let chunk_id = self.archetypes[arch_id]
                .chunk_with_space(SimLod::Active, 0)
                .ok_or_else(no_chunk)?;
            let space = CHUNK_CAPACITY - self.archetypes[arch_id].chunks[chunk_id].entities.len();
            run.push(first);
            run.extend(bundles.by_ref().take(space - 1));
            self.fill_chunk(arch_id, chunk_id, &map, run.drain(..), &mut spawned)?;
        }
        Ok(spawned)
    }

    /// Creates many entities of the same bundle type with one reservation: the archetype is
    /// looked up once, the identifier, location and chunk arrays are sized once, and each chunk
    /// is filled in a run. The result (identifiers, rows, chunks) is exactly that of
    /// [`World::spawn_batch`] with the same bundles.
    ///
    /// # Errors
    /// If the bundle repeats a component type or the identifiers do not suffice (`ATL-ECS-0007`);
    /// nothing is spawned.
    pub fn spawn_bulk<B: Bundle>(&mut self, bundles: Vec<B>) -> Result<Vec<Entity>> {
        let total = bundles.len();
        self.check_room(total)?;
        let (arch_id, map) = self.home_of::<B>()?;
        self.locations
            .reserve(total.saturating_sub(self.entities.reusable()));
        self.entities.reserve(total);
        let mut spawned: Vec<Entity> = Vec::with_capacity(total);
        let mut rest = bundles.into_iter();
        while rest.len() > 0 {
            let arch = &mut self.archetypes[arch_id];
            let chunk_id = arch
                .chunk_with_space(SimLod::Active, 0)
                .ok_or_else(no_chunk)?;
            let take = (CHUNK_CAPACITY - arch.chunks[chunk_id].entities.len()).min(rest.len());
            let run = rest.by_ref().take(take);
            self.fill_chunk(arch_id, chunk_id, &map, run, &mut spawned)?;
        }
        Ok(spawned)
    }

    /// Fails if `count` more entities would run out of identifiers.
    fn check_room(&self, count: usize) -> Result<()> {
        let room = self.entities.room();
        if count > room {
            return Err(full(format_args!(
                "{count} more entities asked for, {room} identifiers left"
            )));
        }
        Ok(())
    }

    /// Spawns a run of bundles that fits in the chunk, as its next rows.
    fn fill_chunk<B: Bundle>(
        &mut self,
        arch_id: usize,
        chunk_id: usize,
        map: &[usize],
        run: impl ExactSizeIterator<Item = B>,
        spawned: &mut Vec<Entity>,
    ) -> Result<()> {
        self.check_room(run.len())?;
        let arch = &mut self.archetypes[arch_id];
        let chunk = &mut arch.chunks[chunk_id];
        let (rows, first_row, first) = (run.len(), chunk.entities.len(), spawned.len());
        B::write_run(run, &mut chunk.columns, map).ok_or_else(|| {
            AtlasError::Internal("an archetype lacks a column of its own bundle".into())
        })?;
        spawned.extend((0..rows).map(|_| self.entities.allocate()));
        chunk.entities.extend_from_slice(&spawned[first..]);
        chunk.touch_all(self.tick);
        for &entity in &spawned[first..] {
            self.events.added_all(&arch.types, entity);
        }
        self.place_run(&spawned[first..], arch_id, chunk_id, first_row);
        Ok(())
    }

    /// Records the location of consecutive rows of one chunk, growing the table once.
    fn place_run(&mut self, run: &[Entity], archetype: usize, chunk: usize, first_row: usize) {
        let top = run
            .iter()
            .map(|e| e.index() as usize)
            .max()
            .map_or(0, |i| i + 1);
        if self.locations.len() < top {
            self.locations.resize(top, None);
        }
        self.structure = self.structure.wrapping_add(1);
        for (offset, entity) in run.iter().enumerate() {
            self.locations[entity.index() as usize] = PackedLocation::new(Location {
                archetype,
                chunk,
                row: first_row + offset,
            });
        }
    }

    /// Despawns an entity; returns `false` if it no longer existed.
    pub fn despawn(&mut self, entity: Entity) -> bool {
        let Some(loc) = self.locate(entity) else {
            return false;
        };
        let Archetype { types, chunks, .. } = &mut self.archetypes[loc.archetype];
        let chunk = &mut chunks[loc.chunk];
        for (id, column) in types.iter().zip(&mut chunk.columns) {
            self.events
                .take_removed(*id, entity, column.as_mut(), loc.row);
        }
        chunk.entities.swap_remove(loc.row);
        chunk.touch_all(self.tick);
        let moved = chunk.entities.get(loc.row).copied();
        if let Some(moved) = moved {
            self.set_location(moved, Some(loc));
        }
        self.set_location(entity, None);
        self.entities.free(entity);
        self.clear_disabled_entity(entity);
        self.archetypes[loc.archetype].release_if_empty(loc.chunk);
        true
    }

    /// Component `T` of the entity, if it has one.
    #[must_use]
    pub fn get<T: Component>(&self, entity: Entity) -> Option<&T> {
        let loc = self.locate(entity)?;
        let arch = &self.archetypes[loc.archetype];
        let column = arch.column_index(TypeId::of::<T>())?;
        arch.chunks[loc.chunk].columns[column]
            .as_any()
            .downcast_ref::<Vec<T>>()?
            .get(loc.row)
    }

    /// Component `T` of the entity, mutable.
    pub fn get_mut<T: Component>(&mut self, entity: Entity) -> Option<&mut T> {
        let loc = self.locate(entity)?;
        let tick = self.tick;
        let arch = &mut self.archetypes[loc.archetype];
        let column = arch.column_index(TypeId::of::<T>())?;
        let chunk = &mut arch.chunks[loc.chunk];
        chunk.changed[column] = tick;
        chunk.columns[column]
            .as_any_mut()
            .downcast_mut::<Vec<T>>()?
            .get_mut(loc.row)
    }

    /// Lets `edit` change component `T` of the entity; the component is marked as modified only
    /// when `edit` says it changed it, where [`get_mut`](Self::get_mut) always marks. `None` if
    /// the entity has no `T`, else what `edit` said.
    pub fn modify<T: Component>(
        &mut self,
        entity: Entity,
        edit: impl FnOnce(&mut T) -> bool,
    ) -> Option<bool> {
        let loc = self.locate(entity)?;
        let arch = &mut self.archetypes[loc.archetype];
        let column = arch.column_index(TypeId::of::<T>())?;
        let chunk = &mut arch.chunks[loc.chunk];
        let rows = chunk.columns[column].as_any_mut();
        let changed = edit(rows.downcast_mut::<Vec<T>>()?.get_mut(loc.row)?);
        if changed {
            chunk.changed[column] = self.tick;
        }
        Some(changed)
    }

    /// Marks the column of the component `id` in the entity's chunk as modified now.
    pub(crate) fn mark_changed(&mut self, entity: Entity, id: TypeId) {
        let Some(loc) = self.locate(entity) else {
            return;
        };
        let arch = &mut self.archetypes[loc.archetype];
        if let Some(column) = arch.column_index(id) {
            arch.chunks[loc.chunk].changed[column] = self.tick;
        }
    }

    /// Change tick of the column that holds the component `id` in the entity's chunk: the tick
    /// of the last write through [`get_mut`](Self::get_mut), a mutable query, a move or a
    /// component turned on or off.
    /// `None` if the entity is dead or has no such component. Chunk granularity: a write to
    /// another row of the same chunk also moves it.
    #[must_use]
    pub fn changed_tick_id(&self, entity: Entity, id: TypeId) -> Option<u64> {
        let loc = self.locate(entity)?;
        let arch = &self.archetypes[loc.archetype];
        let column = arch.column_index(id)?;
        arch.chunks[loc.chunk].changed.get(column).copied()
    }

    /// Returns whether the entity has component `T`.
    #[must_use]
    pub fn contains<T: Component>(&self, entity: Entity) -> bool {
        self.get::<T>(entity).is_some()
    }

    /// Returns whether the entity has the component with this type identifier.
    #[must_use]
    pub fn contains_id(&self, entity: Entity, id: TypeId) -> bool {
        self.locate(entity)
            .is_some_and(|loc| self.archetypes[loc.archetype].column_index(id).is_some())
    }

    /// Adds (or replaces) a component; returns `false` if the entity does not exist or the world
    /// has no room for another chunk (nothing is changed).
    pub fn insert<T: Component>(&mut self, entity: Entity, value: T) -> bool {
        let Some(loc) = self.locate(entity) else {
            return false;
        };
        let tid = TypeId::of::<T>();
        if self.archetypes[loc.archetype].column_index(tid).is_some() {
            return match self.get_mut::<T>(entity) {
                Some(slot) => {
                    *slot = value;
                    true
                }
                None => false,
            };
        }
        let dst = self.turned::<T>(loc.archetype);
        let Some(new_loc) = self.transfer(loc, dst) else {
            return false;
        };
        let arch = &mut self.archetypes[new_loc.archetype];
        if let Some(column) = arch.column_index(tid) {
            if let Some(vec) = arch.chunks[new_loc.chunk].columns[column]
                .as_any_mut()
                .downcast_mut::<Vec<T>>()
            {
                vec.push(value);
            }
        }
        self.events.added(tid, entity);
        true
    }

    /// Removes a component; returns `false` if the entity does not exist or did not have it, or the
    /// world has no room for another chunk (nothing is changed).
    pub fn remove<T: Component>(&mut self, entity: Entity) -> bool {
        let Some(loc) = self.locate(entity) else {
            return false;
        };
        let tid = TypeId::of::<T>();
        if self.archetypes[loc.archetype].column_index(tid).is_none() {
            return false;
        }
        let dst = self.turned::<T>(loc.archetype);
        if self.transfer(loc, dst).is_none() {
            return false;
        }
        self.clear_disabled(tid, entity);
        true
    }

    pub(crate) fn locate(&self, entity: Entity) -> Option<Location> {
        if !self.entities.is_alive(entity) {
            return None;
        }
        self.locations
            .get(entity.index() as usize)
            .copied()
            .flatten()
            .map(PackedLocation::unpack)
    }

    fn set_location(&mut self, entity: Entity, loc: Option<Location>) {
        let i = entity.index() as usize;
        if self.locations.len() <= i {
            self.locations.resize(i + 1, None);
        }
        self.locations[i] = loc.and_then(PackedLocation::new);
        self.structure = self.structure.wrapping_add(1);
    }

    fn find_or_create(&mut self, parts: Vec<(TypeId, Box<dyn Column>)>) -> usize {
        let mut key: Vec<TypeId> = parts.iter().map(|(id, _)| *id).collect();
        key.sort_unstable();
        if let Some(&found) = self.index.get(&key) {
            return found;
        }
        let id = self.archetypes.len();
        self.archetypes.push(Archetype::new(parts));
        self.index.insert(key, id);
        id
    }

    /// The archetype `from` with component `T`, or without it if it has it. The first move looks
    /// it up by its set of types (a list and a column for each); the ones after it are read back.
    fn turned<T: Component>(&mut self, from: usize) -> usize {
        let tid = TypeId::of::<T>();
        if self.turns.len() <= from {
            self.turns.resize_with(from + 1, Vec::new);
        }
        if let Some((_, to)) = self.turns[from].iter().find(|(id, _)| *id == tid) {
            return *to;
        }
        let src = &self.archetypes[from];
        let types = src.types.iter().enumerate();
        let mut parts: Vec<(TypeId, Box<dyn Column>)> = types
            .filter(|(_, t)| **t != tid)
            .map(|(i, t)| (*t, src.template(i)))
            .collect();
        if src.column_index(tid).is_none() {
            parts.push((tid, Box::new(Vec::<T>::new())));
        }
        let to = self.find_or_create(parts);
        self.turns[from].push((tid, to));
        to
    }

    /// Moves an entity to another archetype: keeps the shared columns and drops the extra ones.
    /// `None`, with nothing moved, when there is no chunk for it.
    fn transfer(&mut self, loc: Location, dst_id: usize) -> Option<Location> {
        let Ok([src, dst]) = self.archetypes.get_disjoint_mut([loc.archetype, dst_id]) else {
            return Some(loc);
        };
        let Chunk { lod, phase, .. } = src.chunks[loc.chunk];
        let dst_chunk = dst.chunk_with_space(lod, phase)?;
        let entity = src.chunks[loc.chunk].entities[loc.row];
        for (i, tid) in src.types.iter().enumerate() {
            let column = &mut src.chunks[loc.chunk].columns[i];
            match dst.column_index(*tid) {
                Some(j) => {
                    column.move_row_to(loc.row, dst.chunks[dst_chunk].columns[j].as_mut());
                }
                None => self
                    .events
                    .take_removed(*tid, entity, column.as_mut(), loc.row),
            }
        }
        src.chunks[loc.chunk].entities.swap_remove(loc.row);
        let moved = src.chunks[loc.chunk].entities.get(loc.row).copied();
        src.chunks[loc.chunk].touch_all(self.tick);
        let target = &mut dst.chunks[dst_chunk];
        target.entities.push(entity);
        target.touch_all(self.tick);
        let new_loc = Location {
            archetype: dst_id,
            chunk: dst_chunk,
            row: target.entities.len() - 1,
        };
        if let Some(moved) = moved {
            self.set_location(moved, Some(loc));
        }
        self.set_location(entity, Some(new_loc));
        self.archetypes[loc.archetype].release_if_empty(loc.chunk);
        Some(new_loc)
    }
}

#[cfg(test)]
#[path = "world_tests.rs"]
mod tests;
