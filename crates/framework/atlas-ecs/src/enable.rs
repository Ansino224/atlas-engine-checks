//! Enableable components: a component can be switched off on one entity without removing it.
//!
//! A disabled component keeps its value and its column; [`World::get`] still returns it. Queries
//! that name the component skip the entity by default ([`World::for_each`],
//! [`World::for_each_chunk`], the parallel queries and [`WorldPart`](crate::WorldPart)); the
//! `_with_disabled` queries see it. A chunk query is called once per run of rows whose queried
//! components are all enabled, so it still gets contiguous slices.
//!
//! The marks live in one ordered set per component type, keyed by entity, so they follow the
//! entity through archetype and chunk moves without any bookkeeping in the storage. A query
//! only looks at them for the queried types that have a disabled entity; when none has, the
//! query is unchanged. Turning a component on or off marks its column in the chunk as modified,
//! like a write, so what follows the change marks sees it.

use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet};

use crate::component::Component;
use crate::entity::Entity;
use crate::items::Items;
use crate::query::Query;
use crate::world::World;

/// The entities on which each component type is disabled (no empty sets are kept).
pub(crate) type Disabled = BTreeMap<TypeId, BTreeSet<Entity>>;

/// For each type of a query, the entities on which it is disabled; `None` when no type has any.
pub(crate) type Masks<'d> = Option<Items<Option<&'d BTreeSet<Entity>>>>;

pub(crate) fn masks<'d>(disabled: &'d Disabled, wanted: &Items<TypeId>) -> Masks<'d> {
    let masks = wanted.map(|id| disabled.get(&id));
    masks.iter().any(Option::is_some).then_some(masks)
}

/// Calls `f` once per maximal run of rows whose entities have none of the queried components
/// disabled, with the slices cut to that run. With no masks it is one call for the whole chunk.
pub(crate) fn for_each_run<'w, Q: Query>(
    entities: &'w [Entity],
    slices: Q::Slices<'w>,
    masks: &Masks<'_>,
    f: &mut impl FnMut(&'w [Entity], Q::Slices<'w>),
) {
    let Some(masks) = masks else {
        f(entities, slices);
        return;
    };
    let off = |entity: &Entity| masks.iter().flatten().any(|mask| mask.contains(entity));
    let mut rest_entities = entities;
    let mut rest = slices;
    loop {
        let skip = rest_entities.iter().take_while(|e| off(e)).count();
        if skip == rest_entities.len() {
            return;
        }
        let (_, tail) = Q::split_at(rest, skip);
        rest_entities = &rest_entities[skip..];
        let run = rest_entities.iter().take_while(|e| !off(e)).count();
        let (head, tail) = Q::split_at(tail, run);
        f(&rest_entities[..run], head);
        rest = tail;
        rest_entities = &rest_entities[run..];
    }
}

impl World {
    /// Enables or disables component `T` on the entity, keeping its value. Returns `false` if
    /// the entity does not exist or has no `T`. The column is marked as modified, unless the
    /// component already was so.
    pub fn set_enabled<T: Component>(&mut self, entity: Entity, enabled: bool) -> bool {
        self.set_enabled_id(entity, TypeId::of::<T>(), enabled)
    }

    /// Whether component `T` is enabled on the entity, or `None` if the entity has no `T`.
    #[must_use]
    pub fn is_enabled<T: Component>(&self, entity: Entity) -> Option<bool> {
        self.is_enabled_id(entity, TypeId::of::<T>())
    }

    /// [`set_enabled`](Self::set_enabled) for a component known by its type identifier (tools
    /// that restore a snapshot or a save).
    pub fn set_enabled_id(&mut self, entity: Entity, id: TypeId, enabled: bool) -> bool {
        let flipped = match self.is_enabled_id(entity, id) {
            None => return false,
            Some(now) => now != enabled,
        };
        if flipped {
            if enabled {
                self.clear_disabled(id, entity);
            } else {
                self.disabled.entry(id).or_default().insert(entity);
            }
            self.mark_changed(entity, id);
        }
        true
    }

    /// [`is_enabled`](Self::is_enabled) for a component known by its type identifier.
    #[must_use]
    pub fn is_enabled_id(&self, entity: Entity, id: TypeId) -> Option<bool> {
        self.contains_id(entity, id).then(|| {
            !self
                .disabled
                .get(&id)
                .is_some_and(|set| set.contains(&entity))
        })
    }

    /// Whether component `T` is disabled on any entity of the world.
    #[must_use]
    pub fn has_disabled<T: Component>(&self) -> bool {
        self.disabled.contains_key(&TypeId::of::<T>())
    }

    /// Number of disabled components across all entities.
    #[must_use]
    pub fn disabled_count(&self) -> usize {
        self.disabled.values().map(BTreeSet::len).sum()
    }

    /// Forgets that `id` is disabled on the entity (it was enabled, removed or despawned).
    pub(crate) fn clear_disabled(&mut self, id: TypeId, entity: Entity) {
        if let Some(set) = self.disabled.get_mut(&id) {
            set.remove(&entity);
            if set.is_empty() {
                self.disabled.remove(&id);
            }
        }
    }

    /// Forgets every disabled mark of a despawned entity.
    pub(crate) fn clear_disabled_entity(&mut self, entity: Entity) {
        if !self.disabled.is_empty() {
            self.disabled.retain(|_, set| {
                set.remove(&entity);
                !set.is_empty()
            });
        }
    }
}

#[cfg(test)]
#[path = "enable_tests.rs"]
mod tests;
