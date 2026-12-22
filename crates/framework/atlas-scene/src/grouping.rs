//! Folders and groups of a scene ([design](../../../../docs/design/studio/scene-grouping.md)
//! section 2): two engine components that give the hierarchy a meaning, and the readers over the
//! parent links that find things by folder and move a group as one.
//!
//! - A [`Folder`] only organises: its local transform is always the identity, so it never moves
//!   its children. A scene row with `Folder` and no `transform` loads with the identity; one with
//!   another transform is refused (`ATL-SCENE-0019`), as is [`set_local_transform`] writing one.
//! - A [`Group`] is one object made of parts: its local transform is the **pivot**, and moving it
//!   ([`set_group_pivot`]) is one write that the hierarchy pass carries to every part.
//!
//! **Tree order** is the order of the entity handles, which for a loaded scene is the order of
//! its table (entities are spawned row by row); every reader here sorts by it, so the answers do
//! not depend on the storage layout or the number of threads.
//!
//! ```text
//! { id: "ent_spawns", name: "Spawns", Folder: {} }
//! { id: "ent_cart", name: "Cart", transform: { position: [4.0, 0.0, 0.0] }, Group: { primary: "ent_body" } }
//! ```

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{bail, err, AtlasError, Result};
use atlas_ecs::{Entity, World};
use atlas_math::{Mat4, Quat, Transform, Vec3};
use atlas_reflect::{Describe, FieldInfo, Reflect, TypeInfo, Value};

use crate::errors::{FOLDER_TRANSFORM, NON_FINITE_TRANSFORM, NOT_A_GROUP, PARENT_CYCLE};
use crate::hierarchy::{LocalTransform, Parent};
use crate::kind::Kind;
use crate::links::Links;

/// Marks an entity as a folder: it organises the entities under it and never moves them. In a
/// scene document it is `Folder: {}`; a root Folder with `place` is a **section**, the folder new
/// entities of those kinds go into (`Folder: { place: ["light"] }`, see [`crate::section_for`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folder {
    /// The kinds this folder receives; empty for a plain folder, and then not written.
    pub place: Vec<Kind>,
}

/// The name of the one field of a [`Folder`].
const PLACE: &str = "place"; // fixed: the field name of the scene text

impl Reflect for Folder {
    fn to_value(&self) -> Value {
        if self.place.is_empty() {
            return Value::Struct(Vec::new());
        }
        Value::Struct(vec![(PLACE.to_owned(), self.place.to_value())])
    }

    fn apply(&mut self, value: &Value) -> Result<()> {
        let Value::Struct(fields) = value else {
            return Err(AtlasError::InvalidArgument(format!(
                "expected a struct for Folder, got {value:?}"
            )));
        };
        let mut place = self.place.clone();
        for (name, field) in fields {
            if name != PLACE {
                return Err(AtlasError::NotFound(format!(
                    "Folder has no field `{name}`"
                )));
            }
            place.apply(field)?;
        }
        self.place = place;
        Ok(())
    }

    fn field(&self, name: &str) -> Option<&dyn Reflect> {
        (name == PLACE).then_some(&self.place as &dyn Reflect)
    }

    fn field_mut(&mut self, name: &str) -> Option<&mut dyn Reflect> {
        (name == PLACE).then_some(&mut self.place as &mut dyn Reflect)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

impl Describe for Folder {
    const PERSISTENCE: atlas_reflect::Persistence = atlas_reflect::Persistence::Persisted;

    fn type_info() -> TypeInfo {
        // A list of words to an editor: each is one of the kinds, which `apply` checks.
        let place = FieldInfo::new(PLACE, "Vec<String>").default(Vec::<String>::new());
        TypeInfo::new("Folder", vec![place])
    }
}

/// Makes an entity one object made of its parts: its local transform is the pivot of the parts.
/// `primary` is the scene id of the descendant that stands for the whole (empty: none).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Group {
    /// The scene id of a descendant, or empty.
    pub primary: String,
}
atlas_reflect::reflect!(Group: Persisted {
    primary: String [default(String::new())]
});

/// Whether `t` is exactly the identity: at the origin, not turned, scale one.
#[must_use]
pub fn is_identity(t: &Transform) -> bool {
    t.translation == Vec3::ZERO && t.rotation == Quat::IDENTITY && t.scale == Vec3::ONE
}

/// The part of `t` that is not the identity, for an error message.
fn moved_part(t: &Transform) -> &'static str {
    if t.translation != Vec3::ZERO {
        "a translation"
    } else if t.rotation != Quat::IDENTITY {
        "a rotation"
    } else {
        "a scale"
    }
}

/// The name of an entity in an error: `index` `v` `generation`.
fn label(entity: Entity) -> String {
    format!("{}v{}", entity.index(), entity.generation())
}

/// Refuses a transform that is not the identity for a row or an entity that is a Folder.
pub(crate) fn check_folder_transform(entity: &str, t: &Transform) -> Result<()> {
    if is_identity(t) {
        return Ok(());
    }
    bail!(FOLDER_TRANSFORM, entity = entity, what = moved_part(t));
}

/// Writes the local transform of `entity` (adding it when the entity has none).
///
/// # Errors
/// `ATL-SCENE-0019` if the entity is a [`Folder`] and `transform` is not the identity;
/// `NotFound` for an entity that is not alive. Nothing changes then.
pub fn set_local_transform(world: &mut World, entity: Entity, transform: Transform) -> Result<()> {
    if !world.is_alive(entity) {
        return Err(AtlasError::NotFound(format!(
            "entity {} is not alive",
            label(entity)
        )));
    }
    if world.get::<Folder>(entity).is_some() {
        check_folder_transform(&label(entity), &transform)?;
    }
    match world.get_mut::<LocalTransform>(entity) {
        Some(local) => local.0 = transform,
        None => {
            world.insert(entity, LocalTransform(transform));
        }
    }
    Ok(())
}

/// Every parent link, as the children of each parent in tree order.
fn child_lists(world: &mut World) -> Result<BTreeMap<Entity, Vec<Entity>>> {
    let mut lists: BTreeMap<Entity, Vec<Entity>> = BTreeMap::new();
    world.for_each::<(&Parent,)>(|child, (parent,)| {
        lists.entry(parent.0).or_default().push(child);
    })?;
    for list in lists.values_mut() {
        list.sort_unstable();
    }
    Ok(lists)
}

/// The children of `parent`, in tree order. An entity that is not alive has none.
///
/// # Errors
/// The error of the query (none for a well-formed world).
pub fn children(world: &mut World, parent: Entity) -> Result<Vec<Entity>> {
    if !world.is_alive(parent) {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    world.for_each::<(&Parent,)>(|child, (link,)| {
        if link.0 == parent {
            found.push(child);
        }
    })?;
    found.sort_unstable();
    Ok(found)
}

/// Every entity under `root` (not `root` itself), depth first in tree order: a child, then
/// everything under it, then its next sibling. An entity that is not alive has none.
///
/// # Errors
/// `ATL-SCENE-0001` if the parent links under `root` form a cycle.
pub fn descendants(world: &mut World, root: Entity) -> Result<Vec<Entity>> {
    if !world.is_alive(root) {
        return Ok(Vec::new());
    }
    let lists = child_lists(world)?;
    let mut out = Vec::new();
    let mut seen = BTreeSet::from([root]);
    let mut stack: Vec<Entity> = Vec::new();
    let push = |stack: &mut Vec<Entity>, of: Entity| {
        if let Some(list) = lists.get(&of) {
            stack.extend(list.iter().rev());
        }
    };
    push(&mut stack, root);
    while let Some(entity) = stack.pop() {
        if !seen.insert(entity) {
            bail!(PARENT_CYCLE, entity = label(entity));
        }
        out.push(entity);
        push(&mut stack, entity);
    }
    Ok(out)
}

/// The first entity under `root` for which `is_match` holds, depth first in tree order (the
/// order of [`descendants`]): deterministic, the same answer on every run. A run finds a part
/// by its name or its scene id through `is_match`, which reads the world (names are not
/// components of a run).
///
/// # Errors
/// As [`descendants`].
pub fn find_in(
    world: &mut World,
    root: Entity,
    mut is_match: impl FnMut(&World, Entity) -> bool,
) -> Result<Option<Entity>> {
    let found = descendants(world, root)?;
    Ok(found.into_iter().find(|&e| is_match(world, e)))
}

/// The world matrix of the pivot of a Group: the product of the local transforms from its root
/// down to it, in the order the hierarchy pass multiplies them, so it is the matrix the pass
/// writes (for finite transforms) without waiting for a pass. A parent without a local
/// transform, gone or turned off ends the chain as the pass does (an orphan is placed as a root).
///
/// # Errors
/// `ATL-SCENE-0020` if the entity is not a [`Group`]; `ATL-SCENE-0001` on a cycle above it.
pub fn group_pivot(world: &World, group: Entity) -> Result<Mat4> {
    if world.get::<Group>(group).is_none() {
        bail!(
            NOT_A_GROUP,
            entity = label(group),
            what = "it has no pivot to read"
        );
    }
    let mut chain = vec![group];
    let mut at = group;
    let links = Links::new(world);
    while let Some(parent) = links.parent(at).filter(|&p| links.transform(p).is_some()) {
        if chain.len() > world.len() {
            bail!(PARENT_CYCLE, entity = label(group));
        }
        chain.push(parent);
        at = parent;
    }
    let local = |e: Entity| {
        world
            .get::<LocalTransform>(e)
            .map_or(Mat4::IDENTITY, |l| l.0.matrix())
    };
    // `parent * local` from the top down, as the pass: no product with a leading identity,
    // which could turn a zero's sign.
    let matrix = chain.iter().rev().map(|&e| local(e)).reduce(|m, l| m * l);
    Ok(matrix.unwrap_or(Mat4::IDENTITY))
}

/// Moves a Group and every part under it as one: writes `pivot` as the Group's local transform
/// (relative to its parent) and nothing else; the hierarchy pass then places the parts. One write.
///
/// # Errors
/// `ATL-SCENE-0020` if the entity is not a [`Group`]; `ATL-SCENE-0018` if `pivot` is not finite.
/// Nothing changes then.
pub fn set_group_pivot(world: &mut World, group: Entity, pivot: Transform) -> Result<()> {
    if world.get::<Group>(group).is_none() {
        bail!(
            NOT_A_GROUP,
            entity = label(group),
            what = "its pivot cannot be set"
        );
    }
    if let Some(part) = LocalTransform(pivot).non_finite_part() {
        return Err(err!(
            NON_FINITE_TRANSFORM,
            entity = label(group),
            what = part
        ));
    }
    set_local_transform(world, group, pivot)
}
