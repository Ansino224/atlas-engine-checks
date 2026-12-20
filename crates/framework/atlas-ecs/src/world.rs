// fixed-constants: storage layout; changes chunk order and snapshot layout
//! World: entities, archetypes and their chunks.

use std::any::TypeId;
use std::collections::HashMap; // api-style: allow(hash) key lookups only, never iterated

use atlas_core::{err, AtlasError, Result};

use crate::archetype::Archetype;
use crate::bundle::Bundle;
use crate::component::{Column, Component};
use crate::enable::Disabled;
use crate::entity::{AllocatorState, Entity, EntityAllocator};
use crate::errors;
use crate::lod::SimLod;
use crate::observer::{Events, Observer};

/// Entities per chunk.
pub const CHUNK_CAPACITY: usize = 4096;

#[derive(Clone, Copy)]
pub(crate) struct Location {
    archetype: usize,
    chunk: usize,
    row: usize,
}

/// Container of entities and their components.
pub struct World {
    pub(crate) entities: EntityAllocator,
    pub(crate) locations: Vec<Option<Location>>,
    pub(crate) archetypes: Vec<Archetype>,
    pub(crate) index: HashMap<Vec<TypeId>, usize>,
    pub(crate) tick: u64,
    /// Bumped by every whole-world restore or swap; not part of the world's content or hash.
    pub(crate) generation: u64,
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
            tick: 0,
            generation: 0,
            periods: SimLod::ALL.map(SimLod::default_period),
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

    /// Sets the current tick (when restoring a snapshot).
    pub fn set_tick(&mut self, tick: u64) {
        self.tick = tick;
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
    /// generation above both, so a holder of this world sees the swap even when `new` is fresh.
    #[must_use = "the old world is returned; drop it with `let _ =`"]
    pub fn replace(&mut self, mut new: World) -> World {
        new.generation = self.generation.max(new.generation).saturating_add(1);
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
            let chunk_id = arch.chunk_with_space(SimLod::Active);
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

    /// Sets the period (in ticks) of a level; 0 means it is never updated.
    pub fn set_lod_period(&mut self, lod: SimLod, period: u32) {
        self.periods[lod.index()] = period;
    }

    /// Level of detail of the entity.
    #[must_use]
    pub fn lod_of(&self, entity: Entity) -> Option<SimLod> {
        let loc = self.locate(entity)?;
        Some(self.archetypes[loc.archetype].chunks[loc.chunk].lod)
    }

    /// Changes the entity's level of detail by moving it to a chunk of that level.
    /// Returns `false` if the entity does not exist.
    pub fn set_lod(&mut self, entity: Entity, lod: SimLod) -> bool {
        let Some(loc) = self.locate(entity) else {
            return false;
        };
        let tick = self.tick;
        let arch = &mut self.archetypes[loc.archetype];
        if arch.chunks[loc.chunk].lod == lod {
            return true;
        }
        let dst_chunk = arch.chunk_with_space(lod);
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

    /// Returns whether the entity is still alive.
    #[must_use]
    pub fn is_alive(&self, entity: Entity) -> bool {
        self.entities.is_alive(entity)
    }

    /// Creates an entity with the components of the bundle.
    ///
    /// # Errors
    /// If the bundle repeats a component type.
    pub fn spawn<B: Bundle>(&mut self, bundle: B) -> Result<Entity> {
        let ids = self.spawn_batch(std::iter::once(bundle))?;
        ids.first()
            .copied()
            .ok_or_else(|| AtlasError::Internal("spawn produced no entity".into()))
    }

    /// Creates many entities of the same bundle type.
    ///
    /// # Errors
    /// If the bundle repeats a component type.
    pub fn spawn_batch<B: Bundle>(
        &mut self,
        bundles: impl IntoIterator<Item = B>,
    ) -> Result<Vec<Entity>> {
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
        let bundles = bundles.into_iter();
        let mut spawned = Vec::with_capacity(bundles.size_hint().0);
        for bundle in bundles {
            let entity = self.entities.allocate();
            let arch = &mut self.archetypes[arch_id];
            let chunk_id = arch.chunk_with_space(SimLod::Active);
            let chunk = &mut arch.chunks[chunk_id];
            bundle.write(&mut chunk.columns, &map);
            chunk.entities.push(entity);
            chunk.touch_all(self.tick);
            self.events.added_all(&ids, entity);
            let row = chunk.entities.len() - 1;
            self.set_location(
                entity,
                Some(Location {
                    archetype: arch_id,
                    chunk: chunk_id,
                    row,
                }),
            );
            spawned.push(entity);
        }
        Ok(spawned)
    }

    /// Creates many entities of the same bundle type with one reservation: the archetype is
    /// looked up once, the identifier, location and chunk arrays are sized once, and each chunk
    /// is filled in a run. The result (identifiers, rows, chunks) is exactly that of
    /// [`World::spawn_batch`] with the same bundles.
    ///
    /// # Errors
    /// If the bundle repeats a component type (nothing is spawned).
    pub fn spawn_bulk<B: Bundle>(&mut self, bundles: Vec<B>) -> Result<Vec<Entity>> {
        let ids = B::type_ids();
        if let Some(repeated) = (1..ids.len()).find(|&i| ids[..i].contains(&ids[i])) {
            return Err(err!(
                errors::DUPLICATE_COMPONENT,
                component = B::type_names()[repeated]
            ));
        }
        if bundles.is_empty() {
            return Ok(Vec::new());
        }
        let arch_id = self.find_or_create(B::empty_columns());
        let map: Vec<usize> = ids
            .iter()
            .filter_map(|id| self.archetypes[arch_id].column_index(*id))
            .collect();
        let total = bundles.len();
        self.entities.reserve(total);
        let mut spawned: Vec<Entity> = Vec::with_capacity(total);
        let mut rest = bundles.into_iter();
        while rest.len() > 0 {
            let arch = &mut self.archetypes[arch_id];
            let chunk_id = arch.chunk_with_space(SimLod::Active);
            let chunk = &mut arch.chunks[chunk_id];
            let first_row = chunk.entities.len();
            let take = (CHUNK_CAPACITY - first_row).min(rest.len());
            let run_start = spawned.len();
            chunk.entities.reserve(take);
            for bundle in rest.by_ref().take(take) {
                let entity = self.entities.allocate();
                bundle.write(&mut chunk.columns, &map);
                chunk.entities.push(entity);
                self.events.added_all(&ids, entity);
                spawned.push(entity);
            }
            chunk.touch_all(self.tick);
            self.place_run(&spawned[run_start..], arch_id, chunk_id, first_row);
        }
        Ok(spawned)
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
        for (offset, entity) in run.iter().enumerate() {
            self.locations[entity.index() as usize] = Some(Location {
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

    /// Adds (or replaces) a component; returns `false` if the entity does not exist.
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
        let src = &self.archetypes[loc.archetype];
        let mut parts: Vec<(TypeId, Box<dyn Column>)> = src
            .types
            .iter()
            .enumerate()
            .map(|(i, t)| (*t, src.template(i)))
            .collect();
        parts.push((tid, Box::new(Vec::<T>::new())));
        let dst = self.find_or_create(parts);
        let new_loc = self.transfer(loc, dst);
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

    /// Removes a component; returns `false` if the entity does not exist or did not have it.
    pub fn remove<T: Component>(&mut self, entity: Entity) -> bool {
        let Some(loc) = self.locate(entity) else {
            return false;
        };
        let tid = TypeId::of::<T>();
        let src = &self.archetypes[loc.archetype];
        if src.column_index(tid).is_none() {
            return false;
        }
        let parts: Vec<(TypeId, Box<dyn Column>)> = src
            .types
            .iter()
            .enumerate()
            .filter(|(_, t)| **t != tid)
            .map(|(i, t)| (*t, src.template(i)))
            .collect();
        let dst = self.find_or_create(parts);
        self.transfer(loc, dst);
        self.clear_disabled(tid, entity);
        true
    }

    fn locate(&self, entity: Entity) -> Option<Location> {
        if !self.entities.is_alive(entity) {
            return None;
        }
        self.locations
            .get(entity.index() as usize)
            .copied()
            .flatten()
    }

    fn set_location(&mut self, entity: Entity, loc: Option<Location>) {
        let i = entity.index() as usize;
        if self.locations.len() <= i {
            self.locations.resize(i + 1, None);
        }
        self.locations[i] = loc;
    }

    fn find_or_create(&mut self, parts: Vec<(TypeId, Box<dyn Column>)>) -> usize {
        let mut key: Vec<TypeId> = parts.iter().map(|(id, _)| *id).collect();
        key.sort_unstable();
        if let Some(&found) = self.index.get(&key) {
            return found;
        }
        let id = self.archetypes.len();
        self.archetypes.push(Archetype::new(id, parts));
        self.index.insert(key, id);
        id
    }

    /// Moves an entity to another archetype: keeps the shared columns and drops the extra ones.
    fn transfer(&mut self, loc: Location, dst_id: usize) -> Location {
        let Ok([src, dst]) = self.archetypes.get_disjoint_mut([loc.archetype, dst_id]) else {
            return loc;
        };
        let dst_chunk = dst.chunk_with_space(src.chunks[loc.chunk].lod);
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
        new_loc
    }
}

#[cfg(test)]
#[path = "world_tests.rs"]
mod tests;
