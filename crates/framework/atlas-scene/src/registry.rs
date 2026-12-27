//! Spawning a flattened scene from its document alone: a registry of component names.
//!
//! In an entity row of the document, a field named like a registered component holds that
//! component as a struct. A field the text leaves out takes its reflected `[default(..)]`, so a
//! field added to a component later does not break older scenes; a field that declares no
//! default is required (`ATL-SCENE-0015`). Three names are the
//! scene's own: `id` (skipped, it is the identity), `transform` (becomes [`LocalTransform`]) and
//! the `parent` relations of the table (become [`Parent`]).

use std::collections::BTreeMap;

use atlas_core::{bail, err, AtlasError, Result};
use atlas_ecs::{Component, Entity, World};
use atlas_format::StableId;
use atlas_math::{Quat, Real, Transform, Vec3};
use atlas_reflect::{Describe, Reflect, TypeInfo, Value};

use crate::errors::{
    BAD_COMPONENT, BAD_COMPONENT_FIELD, BAD_PARENT, COMPONENT_REGISTERED, MISSING_COMPONENT_FIELD,
    UNKNOWN_COMPONENT,
};
use crate::flatten::{Flat, FlatEntity};
use crate::grouping::check_folder_transform;
use crate::hierarchy::{LocalTransform, Parent};
use crate::kind::{Kind, Kinds};
use crate::spawn::{spawn_named, spawn_unnamed, Rows};

/// The relation kind that makes the `from` entity a child of the `to` entity.
const PARENT_KIND: &str = "parent";
/// Fields of an entity row that are not components.
const RESERVED: [&str; 2] = ["id", "transform"];

/// Marks an entity whose row has no component at all (an entity needs one to exist).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bare;

/// A component built and waiting for its entity: spawns the entity when there is none yet.
pub(crate) type Pending = Box<dyn FnOnce(&mut World, Option<Entity>) -> Result<Entity>>;
type Build = Box<dyn Fn(&StableId, &Value) -> Result<Pending> + Send + Sync>;
type IdentityOf = Box<dyn Fn(&StableId) -> Pending + Send + Sync>;
type SpawnRows = Box<dyn Fn(&mut World, &Rows<'_, '_>) -> Result<()> + Send + Sync>;

/// The component made from the identifier of every entity.
struct Identity {
    /// The component of one entity.
    one: IdentityOf,
    /// The rows of a cooked scene spawned with it, in runs.
    rows: SpawnRows,
}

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
        self.identity = Some(Identity {
            one: Box::new(move |id| place(make(id))),
            rows: Box::new(move |world, rows| spawn_named(world, rows, make)),
        });
        self
    }

    /// Whether a component of this name is registered.
    pub(crate) fn knows(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    /// The registered component `name` of `entity` built from `value`, waiting for its entity;
    /// `None` when no component has the name.
    pub(crate) fn build(
        &self,
        name: &str,
        entity: &StableId,
        value: &Value,
    ) -> Option<Result<Pending>> {
        self.entries.get(name).map(|build| build(entity, value))
    }

    /// Spawns the rows of a cooked scene in table order, each with its transform, matrix, parent
    /// and identity component; one that has none of them gets [`Bare`].
    pub(crate) fn spawn_rows(&self, world: &mut World, rows: &Rows<'_, '_>) -> Result<()> {
        match &self.identity {
            Some(identity) => (identity.rows)(world, rows),
            None => spawn_unnamed(world, rows),
        }
    }

    /// Whether every entity gets a component of its identifier.
    pub(crate) fn names_entities(&self) -> bool {
        self.identity.is_some()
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
            parts.push((identity.one)(&entity.id));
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
    let mut component = T::default();
    fill(&mut component, &T::type_info(), entity, value)?;
    Ok(place(component))
}

/// Writes the fields of `value` over `component`, whose type is `info`, then the declared default
/// of each field it leaves out. Not generic on purpose: a copy for every component type was
/// 250 KB of a game (TG-10).
fn fill(
    component: &mut dyn Reflect,
    info: &TypeInfo,
    entity: &StableId,
    value: &Value,
) -> Result<()> {
    let Value::Struct(fields) = value else {
        bail!(
            BAD_COMPONENT,
            entity = entity.as_str(),
            component = info.name,
            reason = format!("got {}", kind_of(value))
        );
    };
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
    Ok(())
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

/// The numbers of a `transform` as a scene writes it: the position, the rotation and the scale.
pub(crate) type TransformNumbers = [f64; 10];

/// The numbers of the identity transform.
pub(crate) const IDENTITY: TransformNumbers = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]; // fixed: no move, no turn, scale one

/// The numbers of `transform: { position: [x, y, z], rotation: [x, y, z, w], scale: [x, y, z] }`,
/// each part optional (identity).
pub(crate) fn transform_numbers(entity: &StableId, value: &Value) -> Result<TransformNumbers> {
    let Value::Struct(fields) = value else {
        bail!(
            BAD_COMPONENT,
            entity = entity.as_str(),
            component = "transform",
            reason = format!("got {}", kind_of(value))
        );
    };
    let mut out = IDENTITY;
    for (at, (name, field)) in fields.iter().enumerate() {
        if fields[..at].iter().any(|(earlier, _)| earlier == name) {
            return Err(bad_transform(entity, name, "the field appears twice"));
        }
        let read = match name.as_str() {
            "position" => numbers::<3>(field).map(|v| out[..3].copy_from_slice(&v)),
            "rotation" => numbers::<4>(field).map(|v| out[3..7].copy_from_slice(&v)),
            "scale" => numbers::<3>(field).map(|v| out[7..].copy_from_slice(&v)),
            _ => Err("no such part of a transform".to_owned()),
        };
        read.map_err(|reason| bad_transform(entity, name, reason))?;
    }
    Ok(out)
}

/// The refusal of the part `field` of a transform.
pub(crate) fn bad_transform(
    entity: &StableId,
    field: &str,
    reason: impl std::fmt::Display,
) -> AtlasError {
    err!(
        BAD_COMPONENT_FIELD,
        entity = entity.as_str(),
        component = "transform",
        field = field,
        reason = reason
    )
}

/// The transform of `numbers`: the rotation is a quaternion that is normalised, the scale has no
/// zero. What does not fit is the name of the part and the reason.
pub(crate) fn transform_of(
    numbers: &TransformNumbers,
) -> std::result::Result<LocalTransform, (&'static str, &'static str)> {
    let [px, py, pz, qx, qy, qz, qw, sx, sy, sz] = *numbers;
    if [sx, sy, sz].contains(&0.0) {
        return Err(("scale", "a scale cannot be zero"));
    }
    let rotation = Quat::from_xyzw(real(qx), real(qy), real(qz), real(qw));
    let length = rotation.length();
    if !length.is_finite() || length == 0.0 {
        return Err(("rotation", "a rotation cannot be zero"));
    }
    Ok(LocalTransform(Transform {
        translation: vec3([px, py, pz]),
        rotation: rotation / length,
        scale: vec3([sx, sy, sz]),
    }))
}

/// The local transform of the `transform` field `value` of `entity`.
fn local_transform(entity: &StableId, value: &Value) -> Result<LocalTransform> {
    transform_of(&transform_numbers(entity, value)?)
        .map_err(|(field, reason)| bad_transform(entity, field, reason))
}

/// The row of the parent of each entity, from the `parent` relations of the table.
pub(crate) fn parent_links(flat: &Flat) -> Result<Vec<Option<usize>>> {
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
        entities.push(at.ok_or_else(|| AtlasError::Internal("empty row".into()))?);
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
