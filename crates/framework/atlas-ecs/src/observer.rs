//! Observers: functions that run when a component is added to, removed from or changed on an
//! entity.
//!
//! An observer is registered on the world with [`World::on_add`], [`World::on_remove`] or
//! [`World::on_change`], with a name and an [`Access`] (the components it reads and writes).
//! The world records what happens to the observed components; nothing runs until
//! [`World::run_observers`], the one point of the tick where observers run: after the systems
//! of the tick and their commands, before [`World::advance_tick`]. There:
//!
//! - observers run one after another, in registration order, on the whole world, so they never
//!   race with a system or with each other;
//! - each observer gets its triggers sorted by entity (several triggers of one entity keep the
//!   order they happened in), so the order depends only on the data, never on the thread count
//!   or the storage layout;
//! - an observer reads and writes through an [`ObserverContext`], which refuses a component its
//!   access does not declare (`ATL-ECS-0006`), the same rule as a [`WorldPart`](crate::WorldPart);
//! - structural changes go through [`ObserverContext::commands`]; the buffers are applied after
//!   the last observer, in registration order, and what they add or remove is seen by the next
//!   run.
//!
//! An add trigger is a component that is new on the entity (a spawn or an insert, not a
//! replacement). A remove trigger is a [`World::remove`] or a [`World::despawn`]; the observer
//! gets the removed value. A change trigger works at chunk granularity, like
//! [`World::for_each_chunk_changed`]: every entity of a chunk whose column was written (or
//! touched by a structural change) since the previous run. Writes made by the observers of a
//! run (directly or through their commands) are not change triggers for the next run.

use std::any::{Any, TypeId};
use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{AtlasError, Result};

use crate::commands::Commands;
use crate::component::{Column, Component};
use crate::entity::Entity;
use crate::part::Access;
use crate::query::Query;
use crate::world::World;

type EntityFn = Box<dyn FnMut(&mut ObserverContext<'_>, Entity) -> Result<()> + Send + Sync>;
type RemovedFn =
    Box<dyn FnMut(&mut ObserverContext<'_>, Entity, &dyn Any, usize) -> Result<()> + Send + Sync>;

/// What an observer runs on.
enum Run {
    Add(EntityFn),
    Change(EntityFn),
    /// Receives the column of removed values (`Vec<T>` behind `&dyn Any`) and the row.
    Remove(RemovedFn),
}

/// A registered observer.
pub(crate) struct Observer {
    name: &'static str,
    component: TypeId,
    access: Access,
    run: Run,
}

/// Values of one component type removed since the last run, with their entities.
struct Removed {
    entities: Vec<Entity>,
    values: Box<dyn Column>,
}

/// What the world records for its observers between two runs.
#[derive(Default)]
pub(crate) struct Events {
    /// Component types with an add observer.
    watch_add: BTreeSet<TypeId>,
    /// Component types with a remove observer, with an empty column of that type.
    watch_remove: BTreeMap<TypeId, Box<dyn Column>>,
    added: Vec<(TypeId, Entity)>,
    removed: BTreeMap<TypeId, Removed>,
    /// Writes at this tick or later are new for the change observers.
    since: u64,
}

impl Events {
    /// Records that the entity got component `id`, if an observer watches it.
    pub(crate) fn added(&mut self, id: TypeId, entity: Entity) {
        if self.watch_add.contains(&id) {
            self.added.push((id, entity));
        }
    }

    /// Records that the entity got every component of `ids`.
    pub(crate) fn added_all(&mut self, ids: &[TypeId], entity: Entity) {
        if !self.watch_add.is_empty() {
            for id in ids {
                self.added(*id, entity);
            }
        }
    }

    /// Takes row `row` out of `column` (component `id` of `entity`): it is kept for the remove
    /// observers of `id`, or dropped if there are none. The column loses the row either way,
    /// as with `swap_remove`.
    pub(crate) fn take_removed(
        &mut self,
        id: TypeId,
        entity: Entity,
        column: &mut dyn Column,
        row: usize,
    ) {
        if let Some(template) = self.watch_remove.get(&id) {
            let kept = self.removed.entry(id).or_insert_with(|| Removed {
                entities: Vec::new(),
                values: template.new_empty(),
            });
            if column.move_row_to(row, kept.values.as_mut()) {
                kept.entities.push(entity);
                return;
            }
        }
        column.swap_remove(row);
    }
}

/// What an observer may use while it runs: the components of its access, the world's tick and
/// a command buffer.
pub struct ObserverContext<'a> {
    world: &'a mut World,
    access: &'a Access,
    commands: &'a mut Commands,
}

impl ObserverContext<'_> {
    /// The current tick of the world.
    #[must_use]
    pub fn tick(&self) -> u64 {
        self.world.tick()
    }

    /// Returns whether the entity is alive (a despawned entity is a remove trigger).
    #[must_use]
    pub fn is_alive(&self, entity: Entity) -> bool {
        self.world.is_alive(entity)
    }

    /// Component `T` of the entity.
    ///
    /// # Errors
    /// `ATL-ECS-0006` if the access declares neither a read nor a write of `T`.
    pub fn get<T: Component>(&self, entity: Entity) -> Result<Option<&T>> {
        self.access
            .check_id(TypeId::of::<T>(), std::any::type_name::<T>(), false)?;
        Ok(self.world.get::<T>(entity))
    }

    /// Component `T` of the entity, mutable (the write is not a change trigger for the next
    /// run).
    ///
    /// # Errors
    /// `ATL-ECS-0006` if the access does not declare a write of `T`.
    pub fn get_mut<T: Component>(&mut self, entity: Entity) -> Result<Option<&mut T>> {
        self.access
            .check_id(TypeId::of::<T>(), std::any::type_name::<T>(), true)?;
        Ok(self.world.get_mut::<T>(entity))
    }

    /// Iterates the world like [`World::for_each`].
    ///
    /// # Errors
    /// `ATL-ECS-0006` for an undeclared component, `ATL-ECS-0002` for a repeated one.
    pub fn for_each<Q: Query>(&mut self, f: impl FnMut(Entity, Q::Item<'_>)) -> Result<()> {
        self.access.check_query::<Q>()?;
        self.world.for_each::<Q>(f)
    }

    /// The observer's command buffer, applied after the last observer of this run.
    pub fn commands(&mut self) -> &mut Commands {
        self.commands
    }
}

impl World {
    /// Registers an observer that runs for every entity that gets component `T` (spawned with
    /// it or inserted; replacing a value is not an add).
    pub fn on_add<T: Component>(
        &mut self,
        name: &'static str,
        access: Access,
        f: impl FnMut(&mut ObserverContext<'_>, Entity) -> Result<()> + Send + Sync + 'static,
    ) {
        self.events.watch_add.insert(TypeId::of::<T>());
        self.push_observer::<T>(name, access, Run::Add(Box::new(f)));
    }

    /// Registers an observer that runs for every entity whose component `T` was written since
    /// the previous run (chunk granularity, see the module documentation).
    pub fn on_change<T: Component>(
        &mut self,
        name: &'static str,
        access: Access,
        f: impl FnMut(&mut ObserverContext<'_>, Entity) -> Result<()> + Send + Sync + 'static,
    ) {
        self.push_observer::<T>(name, access, Run::Change(Box::new(f)));
    }

    /// Registers an observer that runs for every component `T` removed from an entity
    /// (`remove` or `despawn`), with the removed value.
    pub fn on_remove<T: Component>(
        &mut self,
        name: &'static str,
        access: Access,
        mut f: impl FnMut(&mut ObserverContext<'_>, Entity, &T) -> Result<()> + Send + Sync + 'static,
    ) {
        self.events
            .watch_remove
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::new(Vec::<T>::new()));
        let run = move |ctx: &mut ObserverContext<'_>, entity, values: &dyn Any, row: usize| {
            let value = values
                .downcast_ref::<Vec<T>>()
                .and_then(|values| values.get(row))
                .ok_or_else(|| AtlasError::Internal("a removed value was not kept".into()))?;
            f(ctx, entity, value)
        };
        self.push_observer::<T>(name, access, Run::Remove(Box::new(run)));
    }

    fn push_observer<T: Component>(&mut self, name: &'static str, access: Access, run: Run) {
        self.observers.push(Observer {
            name,
            component: TypeId::of::<T>(),
            access,
            run,
        });
    }

    /// The name and access of every observer, in registration (and run) order, for a
    /// scheduler that places the observer run.
    #[must_use]
    pub fn observer_accesses(&self) -> Vec<(&'static str, &Access)> {
        self.observers.iter().map(|o| (o.name, &o.access)).collect()
    }

    /// Add and remove triggers recorded and not yet run.
    #[must_use]
    pub fn pending_observer_events(&self) -> usize {
        self.events.added.len()
            + self
                .events
                .removed
                .values()
                .map(|r| r.entities.len())
                .sum::<usize>()
    }

    /// Runs the observers on what happened since the previous run (see the module
    /// documentation), then applies their commands. Call it once per tick, after the systems
    /// and before [`World::advance_tick`].
    ///
    /// # Errors
    /// The first error an observer returned. That observer stops and its commands are dropped;
    /// the other observers still run.
    pub fn run_observers(&mut self) -> Result<()> {
        let mut observers = std::mem::take(&mut self.observers);
        let added = std::mem::take(&mut self.events.added);
        let removed = std::mem::take(&mut self.events.removed);
        let since = self.events.since;
        let mut buffers = Vec::with_capacity(observers.len());
        let mut first_error = None;
        for observer in &mut observers {
            let mut commands = Commands::new();
            match self.run_observer(observer, &added, &removed, since, &mut commands) {
                Ok(()) => buffers.push(commands),
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        self.observers = observers;
        self.events.since = self.tick + 1;
        for commands in buffers {
            commands.apply(self);
        }
        first_error.map_or(Ok(()), Err)
    }

    fn run_observer(
        &mut self,
        observer: &mut Observer,
        added: &[(TypeId, Entity)],
        removed: &BTreeMap<TypeId, Removed>,
        since: u64,
        commands: &mut Commands,
    ) -> Result<()> {
        let id = observer.component;
        let access = &observer.access;
        match &mut observer.run {
            Run::Add(f) => {
                let mut entities: Vec<Entity> = added
                    .iter()
                    .filter(|(added_id, _)| *added_id == id)
                    .map(|(_, entity)| *entity)
                    .collect();
                entities.sort();
                self.call_each(&entities, access, commands, f)
            }
            Run::Change(f) => {
                let entities = self.changed_since(id, since);
                self.call_each(&entities, access, commands, f)
            }
            Run::Remove(f) => {
                let Some(kept) = removed.get(&id) else {
                    return Ok(());
                };
                let mut order: Vec<(Entity, usize)> = kept
                    .entities
                    .iter()
                    .enumerate()
                    .map(|(row, entity)| (*entity, row))
                    .collect();
                order.sort_by_key(|(entity, _)| *entity);
                let mut ctx = ObserverContext {
                    world: self,
                    access,
                    commands,
                };
                for (entity, row) in order {
                    f(&mut ctx, entity, kept.values.as_any(), row)?;
                }
                Ok(())
            }
        }
    }

    fn call_each(
        &mut self,
        entities: &[Entity],
        access: &Access,
        commands: &mut Commands,
        f: &mut EntityFn,
    ) -> Result<()> {
        let mut ctx = ObserverContext {
            world: self,
            access,
            commands,
        };
        for entity in entities {
            f(&mut ctx, *entity)?;
        }
        Ok(())
    }

    /// The entities of the chunks whose column `id` was written at `since` or later, sorted.
    fn changed_since(&self, id: TypeId, since: u64) -> Vec<Entity> {
        let mut entities = Vec::new();
        for archetype in &self.archetypes {
            let Some(column) = archetype.column_index(id) else {
                continue;
            };
            for chunk in &archetype.chunks {
                if chunk.changed[column] >= since {
                    entities.extend_from_slice(&chunk.entities);
                }
            }
        }
        entities.sort();
        entities
    }
}

#[cfg(test)]
#[path = "observer_tests.rs"]
mod tests;
