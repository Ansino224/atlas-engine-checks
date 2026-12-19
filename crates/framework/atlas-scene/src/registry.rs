//! Spawning a flattened scene from its document alone: a registry of component names.
//!
//! In an entity row of the document, a field named like a registered component holds that
//! component as a struct. A field the text leaves out takes its reflected `[default(..)]`, so a
//! field added to a component later does not break older scenes; a field that declares no
//! default is required (`ATL-SCENE-0015`). Three names are the
//! scene's own: `id` (skipped, it is the identity), `transform` (becomes [`LocalTransform`]) and
//! the `parent` relations of the table (become [`Parent`]).

use std::collections::BTreeMap;

use atlas_core::{bail, err, Result};
use atlas_ecs::{Component, Entity, World};
use atlas_format::StableId;
use atlas_math::{Quat, Real, Transform, Vec3};
use atlas_reflect::{Describe, Reflect, Value};

use crate::errors::{
    BAD_COMPONENT, BAD_COMPONENT_FIELD, BAD_PARENT, COMPONENT_REGISTERED, MISSING_COMPONENT_FIELD,
    UNKNOWN_COMPONENT,
};
use crate::flatten::{Flat, FlatEntity};
use crate::grouping::check_folder_transform;
use crate::hierarchy::{LocalTransform, Parent};
use crate::kind::{Kind, Kinds};

/// The relation kind that makes the `from` entity a child of the `to` entity.
const PARENT_KIND: &str = "parent";
/// Fields of an entity row that are not components.
const RESERVED: [&str; 2] = ["id", "transform"];

/// Marks an entity whose row has no component at all (an entity needs one to exist).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bare;

/// A component built and waiting for its entity: spawns the entity when there is none yet.
type Pending = Box<dyn FnOnce(&mut World, Option<Entity>) -> Result<Entity>>;
type Build = Box<dyn Fn(&StableId, &Value) -> Result<Pending> + Send + Sync>;
type Identity = Box<dyn Fn(&StableId) -> Pending + Send + Sync>;

fn place<T: Component>(value: T) -> Pending {
    Box::new(move |world, at| match at {
        None => world.spawn((value,)),
        Some(entity) => {
            world.insert(entity, value);
            Ok(entity)
        }
    })
}

/// Maps the component names of a scene document to constructors.
#[derive(Default)]
pub struct Registry {
    entries: BTreeMap<&'static str, Build>,
    identity: Option<Identity>,
    kinds: Kinds,
}

impl Registry {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `T` under its reflected name; its reflected fields are the schema.
    ///
    /// # Errors
    /// `ATL-SCENE-0016` if the name is taken (or is `id` or `transform`).
    pub fn register<T: Describe + Default + Reflect>(&mut self) -> Result<&mut Self> {
        let name = T::type_info().name;
        if self.entries.contains_key(name) || RESERVED.contains(&name) {
            bail!(COMPONENT_REGISTERED, component = name);
        }
        self.entries.insert(name, Box::new(build_component::<T>));
        Ok(self)
    }

    /// Registers `T` as [`Registry::register`] does and declares its kind: what the Studio's
    /// row, the placement commands and an agent read it as ([`crate::entity_kind`]). A package
    /// component registered without a kind falls back to the name rules ([`crate::kind_by_name`]).
    ///
    /// # Errors
    /// `ATL-SCENE-0016` if the name is taken (or is `id` or `transform`); nothing is declared then.
    pub fn register_kind<T: Describe + Default + Reflect>(
        &mut self,
        kind: Kind,
    ) -> Result<&mut Self> {
        self.register::<T>()?;
        self.kinds.declare(T::type_info().name, kind);
        Ok(self)
    }

    /// The kinds the components of this registry declared.
    #[must_use]
    pub fn kinds(&self) -> &Kinds {
        &self.kinds
    }

    /// Adds `make(id)` to every entity, built from its flattened identifier. A second call
    /// replaces the first.
    pub fn id_component<T: Component>(&mut self, make: fn(&StableId) -> T) -> &mut Self {
        self.identity = Some(Box::new(move |id| place(make(id))));
        self
    }

    fn build_row(&self, entity: &FlatEntity) -> Result<Vec<Pending>> {
        let mut parts: Vec<Pending> = Vec::new();
        let mut seen: Vec<&str> = Vec::new();
        let has = |kind: &str| entity.fields.iter().any(|(name, _)| name == kind);
        // A Folder or a Group always has a transform (GR-1): the identity when the row gives
        // none, and a Folder's is only ever the identity.
        let folder = has("Folder");
        if (folder || has("Group")) && !has("transform") {
            parts.push(place(LocalTransform::default()));
        }
        for (name, value) in &entity.fields {
            if name == "id" {
                continue;
            }
            if seen.contains(&name.as_str()) {
                bail!(
                    BAD_COMPONENT,
                    entity = entity.id.as_str(),
                    component = name,
                    reason = "the field appears twice"
                );
            }
            seen.push(name);
            if name == "transform" {
                let local = local_transform(&entity.id, value)?;
                if folder {
                    check_folder_transform(entity.id.as_str(), &local.0)?;
                }
                parts.push(place(local));
            } else if let Some(build) = self.entries.get(name.as_str()) {
                parts.push(build(&entity.id, value)?);
            } else {
                bail!(
                    UNKNOWN_COMPONENT,
                    entity = entity.id.as_str(),
                    component = name
                );
            }
        }
        if let Some(identity) = &self.identity {
            parts.push(identity(&entity.id));
        }
        if parts.is_empty() {
            parts.push(place(Bare));
        }
        Ok(parts)
    }
}

fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Int(_) | Value::UInt(_) => "an integer",
        Value::Float(_) => "a float",
        Value::Str(_) => "text",
        Value::List(_) => "a list",
        Value::Struct(_) => "a struct",
    }
}

fn build_component<T: Describe + Default + Reflect>(
    entity: &StableId,
    value: &Value,
) -> Result<Pending> {
    let info = T::type_info();
    let Value::Struct(fields) = value else {
        bail!(
            BAD_COMPONENT,
            entity = entity.as_str(),
            component = info.name,
            reason = format!("got {}", kind_of(value))
        );
    };
    let mut component = T::default();
    for (at, (name, field)) in fields.iter().enumerate() {
        let problem = if !info.fields.iter().any(|f| f.name == name) {
            Some("the component has no such field".to_owned())
        } else if fields[..at].iter().any(|(earlier, _)| earlier == name) {
            Some("the field appears twice".to_owned())
        } else {
            component
                .apply(&Value::Struct(vec![(name.clone(), field.clone())]))
                .err()
                .map(|e| e.to_string())
        };
        if let Some(reason) = problem {
            bail!(
                BAD_COMPONENT_FIELD,
                entity = entity.as_str(),
                component = info.name,
                field = name,
                reason = reason
            );
        }
    }
    for missing in info
        .fields
        .iter()
        .filter(|f| !fields.iter().any(|(name, _)| name == f.name))
    {
        let Some(default) = &missing.default else {
            bail!(
                MISSING_COMPONENT_FIELD,
                entity = entity.as_str(),
                component = info.name,
                field = missing.name
            );
        };
        component
            .apply(&Value::Struct(vec![(
                missing.name.to_owned(),
                default.clone(),
            )]))
            .map_err(|e| {
                err!(
                    BAD_COMPONENT_FIELD,
                    entity = entity.as_str(),
                    component = info.name,
                    field = missing.name,
                    reason = format!("its declared default does not apply: {e}")
                )
            })?;
    }
    Ok(place(component))
}

/// `[x, y, z]` (or `[x, y, z, w]`) of finite numbers.
fn numbers<const N: usize>(value: &Value) -> std::result::Result<[f64; N], String> {
    let Value::List(items) = value else {
        return Err(format!(
            "expected a list of {N} numbers, got {}",
            kind_of(value)
        ));
    };
    if items.len() != N {
        return Err(format!("expected {N} numbers, got {}", items.len()));
    }
    let mut out = [0.0; N];
    for (slot, item) in out.iter_mut().zip(items) {
        *slot = match item {
            Value::Float(f) if f.is_finite() => *f,
            #[expect(clippy::cast_precision_loss, reason = "document integers are small")]
            Value::Int(i) => *i as f64,
            #[expect(clippy::cast_precision_loss, reason = "document integers are small")]
            Value::UInt(u) => *u as f64,
            other => return Err(format!("expected a finite number, got {}", kind_of(other))),
        };
    }
    Ok(out)
}

fn real(v: f64) -> Real {
    v as Real
}

fn vec3(v: [f64; 3]) -> Vec3 {
    Vec3::new(real(v[0]), real(v[1]), real(v[2]))
}

/// `transform: { position: [x, y, z], rotation: [x, y, z, w], scale: [x, y, z] }`, each part
/// optional (identity); the rotation is a quaternion that is normalised, the scale has no zero.
fn local_transform(entity: &StableId, value: &Value) -> Result<LocalTransform> {
    let bad = |field: &str, reason: String| {
        err!(
            BAD_COMPONENT_FIELD,
            entity = entity.as_str(),
            component = "transform",
            field = field,
            reason = reason
        )
    };
    let Value::Struct(fields) = value else {
        bail!(
            BAD_COMPONENT,
            entity = entity.as_str(),
            component = "transform",
            reason = format!("got {}", kind_of(value))
        );
    };
    let mut out = Transform::default();
    for (at, (name, field)) in fields.iter().enumerate() {
        if fields[..at].iter().any(|(earlier, _)| earlier == name) {
            return Err(bad(name, "the field appears twice".to_owned()));
        }
        match name.as_str() {
            "position" => out.translation = vec3(numbers::<3>(field).map_err(|e| bad(name, e))?),
            "scale" => {
                let s = numbers::<3>(field).map_err(|e| bad(name, e))?;
                if s.contains(&0.0) {
                    return Err(bad(name, "a scale cannot be zero".to_owned()));
                }
                out.scale = vec3(s);
            }
            "rotation" => {
                let q = numbers::<4>(field).map_err(|e| bad(name, e))?;
                let q = Quat::from_xyzw(real(q[0]), real(q[1]), real(q[2]), real(q[3]));
                let length = q.length();
                if !length.is_finite() || length == 0.0 {
                    return Err(bad(name, "a rotation cannot be zero".to_owned()));
                }
                out.rotation = q / length;
            }
            _ => return Err(bad(name, "no such part of a transform".to_owned())),
        }
    }
    Ok(LocalTransform(out))
}

/// The row of the parent of each entity, from the `parent` relations of the table.
fn parent_links(flat: &Flat) -> Result<Vec<Option<usize>>> {
    let index: BTreeMap<&StableId, usize> = flat
        .entities
        .iter()
        .enumerate()
        .rev()
        .map(|(row, e)| (&e.id, row))
        .collect();
    let mut links = vec![None; flat.entities.len()];
    for relation in flat.relations.iter().filter(|r| r.kind == PARENT_KIND) {
        let bad = |reason: &str| err!(BAD_PARENT, entity = relation.from.as_str(), reason = reason);
        let child = *index
            .get(&relation.from)
            .ok_or_else(|| bad("it is not in the table"))?;
        let parent = *index.get(&relation.to).ok_or_else(|| {
            bad(&format!(
                "its parent `{}` is not in the table",
                relation.to.as_str()
            ))
        })?;
        if links[child].replace(parent).is_some() {
            return Err(bad("it has more than one parent"));
        }
    }
    Ok(links)
}

/// Spawns one entity per row of `flat`, in table order, building each row's components from the
/// document through `registry`, and adds [`Parent`] from the `parent` relations. Everything the
/// document can get wrong is checked before the first entity exists, so an error spawns nothing.
/// Entities may be given [`LocalTransform`] by a `transform` field; [`crate::propagate`] then
/// places them.
///
/// # Errors
/// `ATL-SCENE-0012` to `0015` and `0017`, naming the entity (and component and field).
pub fn spawn_flat_registered(
    world: &mut World,
    flat: &Flat,
    registry: &Registry,
) -> Result<Vec<Entity>> {
    atlas_profile::zone!("scene.spawn");
    let links = parent_links(flat)?;
    let rows = flat
        .entities
        .iter()
        .map(|entity| registry.build_row(entity))
        .collect::<Result<Vec<_>>>()?;
    let mut entities = Vec::with_capacity(rows.len());
    for row in rows {
        let mut at = None;
        for part in row {
            at = Some(part(world, at)?);
        }
        entities.push(at.ok_or_else(|| atlas_core::AtlasError::Internal("empty row".into()))?);
    }
    for (child, parent) in links.iter().enumerate() {
        if let Some(parent) = parent {
            world.insert(entities[child], Parent(entities[*parent]));
        }
    }
    Ok(entities)
}

/// The bundle-building half of [`spawn_flat_registered`]: builds the components of every row
/// through `registry` and drops them, without a world. Returns the number of components built.
/// A measurement hook of the load benchmark; nothing is spawned.
///
/// # Errors
/// The errors of building a row (the same as [`spawn_flat_registered`]).
#[doc(hidden)]
pub fn build_flat_registered(flat: &Flat, registry: &Registry) -> Result<usize> {
    let mut built = 0;
    for entity in &flat.entities {
        built += registry.build_row(entity)?.len();
    }
    Ok(built)
}
