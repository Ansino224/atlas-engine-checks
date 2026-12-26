//! Reflected access to the components of a `World`.

use std::any::TypeId;

use atlas_core::{AtlasError, Result};
use atlas_ecs::{ChunkView, Entity, World};

use crate::registry::{ComponentAccess, ComponentRows, Edit};
use crate::{set_path, Reflect, TypeRegistration, TypeRegistry, Value};

fn not_found(what: &str) -> AtlasError {
    AtlasError::NotFound(what.to_owned())
}

/// The column of one registered component in one chunk, with the component's name.
#[derive(Clone, Copy)]
pub struct ChunkColumn<'w> {
    /// Registered name of the component type.
    pub name: &'static str,
    column: &'w dyn std::any::Any,
    row: for<'a> fn(&'a dyn std::any::Any, usize) -> Option<&'a dyn Reflect>,
    digests: fn(&dyn std::any::Any, u64, &mut Vec<u64>),
    view: ChunkView<'w>,
    type_id: std::any::TypeId,
}

impl<'w> ChunkColumn<'w> {
    /// The component of the entity in row `row` of the chunk.
    #[must_use]
    pub fn get(&self, row: usize) -> Option<&'w dyn Reflect> {
        (self.row)(self.column, row)
    }

    /// Fills `out` with the [`WordDigest`](crate::WordDigest) of every row, each started from
    /// `seed`: the digest that visiting [`get`](Self::get) of the row gives, but the whole column
    /// is one loop that knows the component type.
    pub fn digests(&self, seed: u64, out: &mut Vec<u64>) {
        out.clear();
        (self.digests)(self.column, seed, out);
    }

    /// Whether any component of this chunk is disabled on any of its entities. While it is
    /// `false`, [`is_enabled`](Self::is_enabled) need not be asked per row.
    #[must_use]
    pub fn chunk_has_disabled(&self) -> bool {
        !self.view.disabled_rows().is_empty()
    }

    /// Whether the component of the entity in row `row` is enabled (`World::set_enabled`).
    #[must_use]
    pub fn is_enabled(&self, row: usize) -> bool {
        !self.view.is_disabled(self.type_id, row)
    }
}

/// A registration is the handle of its component: who reads the same component of many entities
/// looks the name up once ([`TypeRegistry::get`]) and asks the registration from then on.
impl TypeRegistration {
    /// The component of the entity; `None` if the type is not a component or the entity does not
    /// have it.
    #[must_use]
    pub fn component<'w>(&self, world: &'w World, entity: Entity) -> Option<&'w dyn Reflect> {
        (self.component.as_ref()?.get)(world, entity)
    }

    /// [`component`](Self::component) to write to: it marks the component changed, as
    /// `World::get_mut` does.
    pub fn component_mut<'w>(
        &self,
        world: &'w mut World,
        entity: Entity,
    ) -> Option<&'w mut dyn Reflect> {
        (self.component.as_ref()?.get_mut)(world, entity)
    }

    /// The path of the number or `bool` the field names `steps` lead to, for
    /// [`component_bits`](Self::component_bits), and the type of that value. `None` when there is
    /// none there or a type on the way is only read by name ([`Reflect::place`]).
    #[must_use]
    pub fn bits_path(&self, steps: &[impl AsRef<str>]) -> Option<(Vec<usize>, TypeId)> {
        let value = (self.default)();
        let mut at: &dyn Reflect = &*value;
        let mut path = Vec::with_capacity(steps.len());
        for step in steps {
            path.push(at.place(step.as_ref())?);
            at = at.field(step.as_ref())?;
        }
        value.bits(&path)?;
        Some((path, at.as_any().type_id()))
    }

    /// The value at `path` ([`bits_path`](Self::bits_path)) of the entity's component, as
    /// [`Reflect::bits`] gives it: the fastest way to a field whose type is not known.
    #[must_use]
    #[inline]
    pub fn component_bits(&self, world: &World, entity: Entity, path: &[usize]) -> Option<u64> {
        (self.component.as_ref()?.bits)(world, entity, path)
    }

    /// Writes the value at `path` of the entity's component and marks the component changed;
    /// `false` when the entity does not have it or the path leads to no such value.
    #[inline]
    pub fn set_component_bits(
        &self,
        world: &mut World,
        entity: Entity,
        path: &[usize],
        bits: u64,
    ) -> bool {
        let access = self.component.as_ref();
        access.is_some_and(|a| (a.set_bits)(world, entity, path, bits))
    }

    /// [`set_component_bits`](Self::set_component_bits) that marks the component changed only
    /// when it stores other bits, and says so ([`ComponentRows::write_bits`] of the entity);
    /// `None` where there is nothing to write.
    #[inline]
    pub fn write_component_bits(
        &self,
        world: &mut World,
        entity: Entity,
        path: &[usize],
        bits: u64,
    ) -> Option<bool> {
        (self.component.as_ref()?.write_bits)(world, entity, path, bits)
    }

    /// Lets `edit` change the entity's component, marked changed only when `edit` says so;
    /// `None` when there is no such component, else what `edit` said (`World::modify`).
    pub fn modify_component(
        &self,
        world: &mut World,
        entity: Entity,
        edit: &mut Edit<'_>,
    ) -> Option<bool> {
        (self.component.as_ref()?.modify)(world, entity, edit)
    }

    /// The rows of `column`, a column of this component as a chunk hands it out
    /// (`atlas_ecs::PartColumn`): the type is checked here, once for all its rows.
    ///
    /// # Errors
    /// `InvalidArgument` when `column` is not a column of this component.
    pub fn rows<'c>(&self, column: &'c dyn std::any::Any) -> Result<&'c dyn ComponentRows> {
        let access = self.component.as_ref();
        access
            .and_then(|a| (a.rows)(column))
            .ok_or_else(|| self.not_a_column())
    }

    /// [`rows`](Self::rows), to write to.
    ///
    /// # Errors
    /// As [`rows`](Self::rows).
    pub fn rows_mut<'c>(
        &self,
        column: &'c mut dyn std::any::Any,
    ) -> Result<&'c mut dyn ComponentRows> {
        let access = self.component.as_ref();
        access
            .and_then(|a| (a.rows_mut)(column))
            .ok_or_else(|| self.not_a_column())
    }

    fn not_a_column(&self) -> AtlasError {
        AtlasError::InvalidArgument(format!(
            "the column does not hold components `{}`",
            self.info.name
        ))
    }
}

impl TypeRegistry {
    fn access(&self, name: &str) -> Result<&ComponentAccess> {
        self.get(name)
            .and_then(|r| r.component.as_ref())
            .ok_or_else(|| not_found(&format!("`{name}` is not a registered component")))
    }

    /// Component of the entity by type name.
    ///
    /// # Errors
    /// `NotFound` if the name is not a registered component or the entity does not have it.
    pub fn component<'w>(
        &self,
        world: &'w World,
        entity: Entity,
        name: &str,
    ) -> Result<&'w dyn Reflect> {
        (self.access(name)?.get)(world, entity)
            .ok_or_else(|| not_found(&format!("entity has no `{name}` component")))
    }

    /// Dynamic value of the entity's component.
    ///
    /// # Errors
    /// Same as [`TypeRegistry::component`].
    pub fn component_value(&self, world: &World, entity: Entity, name: &str) -> Result<Value> {
        Ok(self.component(world, entity, name)?.to_value())
    }

    /// Applies a value (named fields) to the component.
    ///
    /// # Errors
    /// `NotFound` if the component does not exist; the errors of [`Reflect::apply`] if the value
    /// does not fit.
    pub fn apply_component(
        &self,
        world: &mut World,
        entity: Entity,
        name: &str,
        value: &Value,
    ) -> Result<()> {
        let component = (self.access(name)?.get_mut)(world, entity)
            .ok_or_else(|| not_found(&format!("entity has no `{name}` component")))?;
        component.apply(value)
    }

    /// Writes a property of the component by path (`field.sub[2]`).
    ///
    /// # Errors
    /// `NotFound` if the component or the path does not exist; `InvalidArgument` if the value does
    /// not fit.
    pub fn set_component_path(
        &self,
        world: &mut World,
        entity: Entity,
        name: &str,
        path: &str,
        value: &Value,
    ) -> Result<()> {
        let component = (self.access(name)?.get_mut)(world, entity)
            .ok_or_else(|| not_found(&format!("entity has no `{name}` component")))?;
        set_path(component, path, value)
    }

    /// Whether the entity's component is enabled (`World::set_enabled`).
    ///
    /// # Errors
    /// `NotFound` if the name is not a registered component or the entity does not have it.
    pub fn is_component_enabled(&self, world: &World, entity: Entity, name: &str) -> Result<bool> {
        let id = self.component_type_id(name)?;
        world
            .is_enabled_id(entity, id)
            .ok_or_else(|| not_found(&format!("entity has no `{name}` component")))
    }

    /// Enables or disables the entity's component, keeping its value.
    ///
    /// # Errors
    /// `NotFound` if the name is not a registered component or the entity does not have it.
    pub fn set_component_enabled(
        &self,
        world: &mut World,
        entity: Entity,
        name: &str,
        enabled: bool,
    ) -> Result<()> {
        let id = self.component_type_id(name)?;
        if world.set_enabled_id(entity, id, enabled) {
            Ok(())
        } else {
            Err(not_found(&format!("entity has no `{name}` component")))
        }
    }

    fn component_type_id(&self, name: &str) -> Result<std::any::TypeId> {
        self.get(name)
            .filter(|r| r.is_component())
            .map(|r| r.type_id)
            .ok_or_else(|| not_found(&format!("`{name}` is not a registered component")))
    }

    /// Adds the component with its default value (resets it if it already had one).
    ///
    /// # Errors
    /// `NotFound` if the name is not a registered component or the entity does not exist.
    pub fn add_component_default(
        &self,
        world: &mut World,
        entity: Entity,
        name: &str,
    ) -> Result<()> {
        if (self.access(name)?.insert_default)(world, entity) {
            Ok(())
        } else {
            Err(not_found("entity does not exist"))
        }
    }

    /// Removes the component from the entity.
    ///
    /// # Errors
    /// `NotFound` if the name is not a registered component or the entity did not have it.
    pub fn remove_component(&self, world: &mut World, entity: Entity, name: &str) -> Result<()> {
        if (self.access(name)?.remove)(world, entity) {
            Ok(())
        } else {
            Err(not_found(&format!("entity has no `{name}` component")))
        }
    }

    /// Calls `visit` with the name and value of every registered component the entity has,
    /// in name order, without allocating. The order and content equal those of
    /// [`TypeRegistry::components_of`] followed by [`TypeRegistry::component`].
    pub fn for_each_component<'w>(
        &self,
        world: &'w World,
        entity: Entity,
        mut visit: impl FnMut(&'static str, &'w dyn Reflect),
    ) {
        for (&name, registration) in &self.by_name {
            if let Some(component) = registration
                .component
                .as_ref()
                .and_then(|access| (access.get)(world, entity))
            {
                visit(name, component);
            }
        }
    }

    /// Calls `f` for every non-empty chunk of the world with its entities and, in name order,
    /// the columns of the registered components that chunk stores (row `i` of every column
    /// belongs to `entities[i]`). It reaches the same components as [`TypeRegistry::for_each_component`]
    /// without looking each entity up, which is much faster over a whole world. The order of
    /// chunks depends on how the world is stored.
    pub fn for_each_chunk(&self, world: &World, f: impl FnMut(&[Entity], &[ChunkColumn<'_>])) {
        self.for_each_chunk_of_part(world, 0, 1, f);
    }

    /// [`for_each_chunk`](Self::for_each_chunk) over part `part` of `parts`: every chunk is in
    /// exactly one part, chosen by its place in the order, so `parts` threads that take one part
    /// each see the whole world. `parts` 0 counts as 1.
    pub fn for_each_chunk_of_part(
        &self,
        world: &World,
        part: usize,
        parts: usize,
        mut f: impl FnMut(&[Entity], &[ChunkColumn<'_>]),
    ) {
        let mut place = 0;
        world.for_each_chunk_view(|view| {
            let here = place % parts.max(1) == part;
            place += 1;
            if !here {
                return;
            }
            let columns: Vec<ChunkColumn<'_>> = self
                .by_name
                .iter()
                .filter_map(|(name, registration)| {
                    let access = registration.component.as_ref()?;
                    let column = view.column(registration.type_id)?;
                    Some(ChunkColumn {
                        name,
                        column,
                        row: access.row,
                        digests: access.digests,
                        view,
                        type_id: registration.type_id,
                    })
                })
                .collect();
            f(view.entities(), &columns);
        });
    }

    /// Number of registered components the entity has.
    #[must_use]
    pub fn component_count(&self, world: &World, entity: Entity) -> usize {
        let mut count = 0;
        self.for_each_component(world, entity, |_, _| count += 1);
        count
    }

    /// Sorted names of the registered components the entity has.
    #[must_use]
    pub fn components_of(&self, world: &World, entity: Entity) -> Vec<&'static str> {
        let mut names: Vec<&'static str> = self
            .names()
            .filter(|name| self.component(world, entity, name).is_ok())
            .collect();
        names.sort_unstable();
        names
    }
}

#[cfg(test)]
#[path = "ecs_tests.rs"]
mod tests;
