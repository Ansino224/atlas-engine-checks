//! Property watch: which properties of one component changed since a tool last looked.
//!
//! A tool (the Studio inspector, a script debugger) watches the few components it shows. The
//! chunk change tick of `atlas-ecs` says cheaply that a column may have changed; a diff of the
//! component's flattened value turns that into exact per-property marks with old and new
//! values. Nothing marks fields on the write path, and a watch never writes the world.

use std::any::TypeId;

use atlas_core::Result;
use atlas_ecs::{Entity, Timeline, World};

use crate::{Reflect, TypeRegistry, Value};

/// One changed leaf of a watched component.
#[derive(Clone, Debug, PartialEq)]
pub struct PropertyChanged {
    /// Path of the leaf in the syntax of [`Path::parse`](crate::Path::parse) (`a.b`); empty
    /// for a component that is one leaf.
    pub path: String,
    /// Value at the last read.
    pub old: Value,
    /// Value now.
    pub new: Value,
}

/// Result of [`PropertyWatch::poll`].
#[derive(Clone, Debug, PartialEq)]
pub enum WatchPoll {
    /// No leaf changed since the last read.
    Unchanged,
    /// These leaves changed, in declaration order.
    Changed(Vec<PropertyChanged>),
    /// The entity or its component is absent; the watch keeps its last values.
    Gone,
}

/// Watch of one component of one entity.
#[derive(Clone, Debug)]
pub struct PropertyWatch {
    entity: Entity,
    name: String,
    type_id: TypeId,
    leaves: Vec<(String, Value)>,
    seen: u64,
    timeline: Timeline,
}

impl PropertyWatch {
    /// Reads the component now as the baseline.
    ///
    /// # Errors
    /// `NotFound` as [`TypeRegistry::component`].
    pub fn new(
        registry: &TypeRegistry,
        world: &World,
        entity: Entity,
        component: &str,
    ) -> Result<Self> {
        let current = registry.component(world, entity, component)?;
        let type_id = current.as_any().type_id();
        let mut leaves = Vec::new();
        flatten(current, current.to_value(), String::new(), &mut leaves);
        Ok(Self {
            entity,
            name: component.to_owned(),
            type_id,
            leaves,
            seen: world.tick(),
            timeline: world.timeline(),
        })
    }

    /// Entity watched.
    #[must_use]
    pub fn entity(&self) -> Entity {
        self.entity
    }

    /// Registered name of the component watched.
    #[must_use]
    pub fn component(&self) -> &str {
        &self.name
    }

    /// Which leaves changed since the last read.
    ///
    /// Within one timeline of the world (`World::timeline`), a column whose change tick is below the tick of the last
    /// read is not read (strictly below, so a write in the tick of the read is never missed).
    /// Otherwise the component is read and compared leaf by leaf; floats by canonical bits
    /// (`NaN` equals `NaN`, `-0.0` differs from `0.0`). An absent entity or component is
    /// [`WatchPoll::Gone`] and keeps the last values for when it is back.
    pub fn poll(&mut self, registry: &TypeRegistry, world: &World) -> WatchPoll {
        let Some(tick) = world.changed_tick_id(self.entity, self.type_id) else {
            return WatchPoll::Gone;
        };
        if world.timeline() == self.timeline && tick < self.seen {
            return WatchPoll::Unchanged;
        }
        let Ok(current) = registry.component(world, self.entity, &self.name) else {
            return WatchPoll::Gone;
        };
        let mut leaves = Vec::new();
        flatten(current, current.to_value(), String::new(), &mut leaves);
        let changes: Vec<PropertyChanged> = leaves
            .iter()
            .filter_map(|(path, new)| {
                let old = self
                    .leaves
                    .iter()
                    .find(|(p, _)| p == path)
                    .map_or(Value::Null, |(_, v)| v.clone());
                (!same(&old, new)).then(|| PropertyChanged {
                    path: path.clone(),
                    old,
                    new: new.clone(),
                })
            })
            .collect();
        self.leaves = leaves;
        self.seen = world.tick();
        self.timeline = world.timeline();
        if changes.is_empty() {
            WatchPoll::Unchanged
        } else {
            WatchPoll::Changed(changes)
        }
    }
}

/// Flattens a value into its leaves in declaration order. A struct whose every field the
/// object reaches by name is split into `prefix.field`; anything else (a scalar, a list, an
/// option, an enum's `{ Variant: payload }`) is one leaf.
fn flatten(object: &dyn Reflect, value: Value, prefix: String, out: &mut Vec<(String, Value)>) {
    let value = match value {
        Value::Struct(fields)
            if !fields.is_empty() && fields.iter().all(|(n, _)| object.field(n).is_some()) =>
        {
            for (name, field) in fields {
                let path = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}.{name}")
                };
                if let Some(child) = object.field(&name) {
                    flatten(child, field, path, out);
                }
            }
            return;
        }
        other => other,
    };
    out.push((prefix, value));
}

/// Equality of two leaves with floats by canonical bits, the world hash rule.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Float(x), Value::Float(y)) => {
            x.to_bits() == y.to_bits() || (x.is_nan() && y.is_nan())
        }
        (Value::List(x), Value::List(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b))
        }
        (Value::Struct(x), Value::Struct(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y)
                    .all(|((na, a), (nb, b))| na == nb && same(a, b))
        }
        _ => a == b,
    }
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
