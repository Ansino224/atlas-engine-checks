//! The generated scene of the load benchmark: houses of eight entities, the shape of
//! `examples/scene-load` (a root with `transform` and `Spin`, seven pieces with `transform`, a
//! `parent` relation and `Look`), instanced from one prefab. Shared by `benches/load.rs` and by
//! `tests/load_scene.rs`.

use std::collections::BTreeMap;
use std::fmt::Write;

use atlas_core::{AtlasError, Result};
use atlas_ecs::{Entity, World};
use atlas_math::{Quat, Real, Transform, Vec3};
use atlas_reflect::{reflect, TypeRegistry, Value};
use atlas_replay::{check_hash_registry, hash_world};
use atlas_scene::{
    flatten, spawn_flat, Flat, FlatEntity, FlattenLimits, LocalTransform, Parent, Prefab,
    PrefabLibrary, Registry,
};

/// Entities of one house (the root and seven pieces).
pub const ENTITIES_PER_HOUSE: usize = 8; // fixed: the shape of the house prefab
/// File name of the scene document, for messages.
pub const SCENE_FILE: &str = "load.scene.atl";
/// File name of the prefab document, for messages.
pub const PREFAB_FILE: &str = "house.prefab.atl";
/// Houses per row of the grid the houses stand on.
const COLUMNS: usize = 100; // fixed: the grid of the generated town
/// Metres between two houses of the grid, as in the example's town.
const CELL_METRES: usize = 12; // fixed: the spacing of the example's town
/// Turn rates of the houses, cycled by index (radians per second, as text).
const RATES: [&str; 7] = ["0.1", "-0.2", "0.3", "-0.4", "0.5", "-0.1", "0.2"]; // fixed: the turns of the generated town

/// The house prefab: a root and seven pieces, as in `examples/scene-load`.
pub const HOUSE_DOCUMENT: &str = r#"//! atlas prefab 1
// A house: a root (the place and the turn of the house) and seven pieces, each a child of the
// root with its own offset (metres, from the root). Each piece has a look (colour and size).
{
  entities: [
    { id: "ent_house", transform: { position: [0.0, 0.0, 0.0] }, Spin: { rate: 0.0, angle: 0.0 } },
    { id: "ent_wallfront", transform: { position: [0.0, 1.5, 2.5] },
      Look: { r: 0.92, g: 0.88, b: 0.78, sx: 5.0, sy: 3.0, sz: 0.4 } },
    { id: "ent_wallside", transform: { position: [-2.5, 1.5, 0.0], rotation: [0.0, 0.7071067811865476, 0.0, 0.7071067811865476] },
      Look: { r: 0.92, g: 0.88, b: 0.78, sx: 5.0, sy: 3.0, sz: 0.4 } },
    { id: "ent_wallback", transform: { position: [0.0, 1.5, -2.5] },
      Look: { r: 0.92, g: 0.88, b: 0.78, sx: 5.0, sy: 3.0, sz: 0.4 } },
    { id: "ent_wallright", transform: { position: [2.5, 1.5, 0.0], rotation: [0.0, 0.7071067811865476, 0.0, 0.7071067811865476] },
      Look: { r: 0.92, g: 0.88, b: 0.78, sx: 5.0, sy: 3.0, sz: 0.4 } },
    { id: "ent_rooftop", transform: { position: [0.0, 3.2, 0.0] },
      Look: { r: 0.62, g: 0.18, b: 0.16, sx: 6.0, sy: 0.5, sz: 6.0 } },
    { id: "ent_doorway", transform: { position: [0.0, 1.0, 2.7] },
      Look: { r: 0.42, g: 0.26, b: 0.12, sx: 1.0, sy: 2.0, sz: 0.2 } },
    { id: "ent_lantern", transform: { position: [1.8, 1.2, 2.9] },
      Look: { r: 1.0, g: 0.85, b: 0.3, sx: 0.4, sy: 0.8, sz: 0.4 } },
  ],
  relations: [
    { kind: "parent", from: "ent_wallfront", to: "ent_house" },
    { kind: "parent", from: "ent_wallside", to: "ent_house" },
    { kind: "parent", from: "ent_wallback", to: "ent_house" },
    { kind: "parent", from: "ent_wallright", to: "ent_house" },
    { kind: "parent", from: "ent_rooftop", to: "ent_house" },
    { kind: "parent", from: "ent_doorway", to: "ent_house" },
    { kind: "parent", from: "ent_lantern", to: "ent_house" },
  ],
}
"#;

/// Turn of a house root, radians per second.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spin {
    /// Turn, radians per second.
    pub rate: f64,
    /// Yaw, radians.
    pub angle: f64,
}
reflect!(Spin {
    rate: f64,
    angle: f64
});

/// Colour and size of a piece.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    /// Red.
    pub r: f64,
    /// Green.
    pub g: f64,
    /// Blue.
    pub b: f64,
    /// Width, metres.
    pub sx: f64,
    /// Height, metres.
    pub sy: f64,
    /// Depth, metres.
    pub sz: f64,
}
reflect!(Look {
    r: f64,
    g: f64,
    b: f64,
    sx: f64,
    sy: f64,
    sz: f64
});

/// The flattened identifier of an entity.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Label {
    /// The identifier.
    pub id: String,
}
reflect!(Label { id: String });

/// The scene document of `houses` instances of the house prefab, on a grid.
#[must_use]
pub fn scene_text(houses: usize) -> String {
    let mut text = String::with_capacity(houses * 240 + 128);
    text.push_str(
        "//! atlas prefab 1\n// A town of generated houses: instances of house.prefab.atl on a grid.\n{\n  entities: [],\n  instances: [\n",
    );
    for index in 0..houses {
        let x = (index % COLUMNS) * CELL_METRES;
        let z = (index / COLUMNS) * CELL_METRES;
        let rate = RATES[index % RATES.len()];
        let _ = writeln!(
            text,
            "    {{ id: \"ins_{index:06}\", prefab: \"house\", overrides: [ {{ target: \"ent_house\", op: \"set\", path: \"transform.position\", value: [{x}.0, 0.0, {z}.0] }}, {{ target: \"ent_house\", op: \"set\", path: \"Spin.rate\", value: {rate} }} ] }},"
        );
    }
    text.push_str("  ],\n}\n");
    text
}

/// The library holding the house prefab.
///
/// # Errors
/// If the prefab does not read.
pub fn house_library() -> Result<PrefabLibrary> {
    let mut library = PrefabLibrary::new();
    library.insert("house", Prefab::from_text(PREFAB_FILE, HOUSE_DOCUMENT)?);
    Ok(library)
}

/// Parses and flattens the scene of `houses` houses (cold, no cache).
///
/// # Errors
/// If a document does not read or flatten.
pub fn prepare(houses: usize) -> Result<Flat> {
    let library = house_library()?;
    let root = Prefab::from_text(SCENE_FILE, &scene_text(houses))?;
    flatten(&root, &library, &FlattenLimits::default())
}

/// The registry of the components of the benchmark, under their document names.
///
/// # Errors
/// If a name is taken.
pub fn registry() -> Result<Registry> {
    let mut registry = Registry::new();
    registry.register::<Spin>()?;
    registry.register::<Look>()?;
    registry.id_component(|id| Label {
        id: id.as_str().to_owned(),
    });
    Ok(registry)
}

fn hash_registry() -> Result<TypeRegistry> {
    let mut registry = TypeRegistry::new();
    registry.register_component::<Spin>()?;
    registry.register_component::<Look>()?;
    registry.register_component::<Label>()?;
    check_hash_registry(&registry)?;
    Ok(registry)
}

/// Hashes `world` with the components of the benchmark (the components the hash registers).
///
/// # Errors
/// If the hash registry is refused.
pub fn world_hash(world: &World) -> Result<u64> {
    Ok(hash_world(world, &hash_registry()?))
}

/// Spawns the rows of `flat` in table order with hand-built bundles: consecutive rows of one
/// archetype go in one `spawn_bulk`, a piece gets its `Parent` from the relations (its root is
/// spawned earlier, in table order). The identifiers equal those of `spawn_flat_registered`.
///
/// # Errors
/// If a row lacks a component of its archetype, or a piece has no spawned parent.
pub fn spawn_bulk_rows(world: &mut World, flat: &Flat) -> Result<Vec<Entity>> {
    let parent_of = parent_rows(flat)?;
    let mut entities: Vec<Entity> = Vec::with_capacity(flat.entities.len());
    let mut roots: Vec<(LocalTransform, Spin, Label)> = Vec::new();
    let mut pieces: Vec<(LocalTransform, Look, Label, Parent)> = Vec::new();
    for (row, entity) in flat.entities.iter().enumerate() {
        if field(entity, "Spin").is_some() {
            if !pieces.is_empty() {
                entities.extend(world.spawn_bulk(std::mem::take(&mut pieces))?);
            }
            roots.push((
                LocalTransform(transform_of(entity)?),
                spin_of(entity)?,
                label_of(entity),
            ));
        } else {
            if !roots.is_empty() {
                entities.extend(world.spawn_bulk(std::mem::take(&mut roots))?);
            }
            let parent_row =
                parent_of[row].ok_or_else(|| bad_row(entity, "a piece has no parent"))?;
            let parent = *entities
                .get(parent_row)
                .ok_or_else(|| bad_row(entity, "its parent is not spawned yet"))?;
            pieces.push((
                LocalTransform(transform_of(entity)?),
                look_of(entity)?,
                label_of(entity),
                Parent(parent),
            ));
        }
    }
    if !roots.is_empty() {
        entities.extend(world.spawn_bulk(roots)?);
    }
    if !pieces.is_empty() {
        entities.extend(world.spawn_bulk(pieces)?);
    }
    Ok(entities)
}

/// The pieces of `flat` alone, with no relations.
#[must_use]
pub fn pieces_only(flat: &Flat) -> Flat {
    Flat {
        entities: flat
            .entities
            .iter()
            .filter(|e| field(e, "Look").is_some())
            .cloned()
            .collect(),
        relations: Vec::new(),
        dropped_relations: Vec::new(),
    }
}

/// Spawns the pieces of `pieces` with `spawn_flat` and one bundle type (transform, look, label).
///
/// # Errors
/// If a row lacks a component of its archetype.
pub fn spawn_pieces_with_bundles(world: &mut World, pieces: &Flat) -> Result<Vec<Entity>> {
    spawn_flat(world, pieces, |entity| {
        Ok((
            LocalTransform(transform_of(entity)?),
            look_of(entity)?,
            label_of(entity),
        ))
    })
}

/// A named field of an entity row.
#[must_use]
pub fn field<'a>(entity: &'a FlatEntity, name: &str) -> Option<&'a Value> {
    entity
        .fields
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v)
}

fn bad_row(entity: &FlatEntity, reason: &str) -> AtlasError {
    AtlasError::Internal(format!("scene row {}: {reason}", entity.id.as_str()))
}

/// The row of the parent of each row, from the `parent` relations.
fn parent_rows(flat: &Flat) -> Result<Vec<Option<usize>>> {
    let index: BTreeMap<&str, usize> = flat
        .entities
        .iter()
        .enumerate()
        .map(|(row, e)| (e.id.as_str(), row))
        .collect();
    let mut parents = vec![None; flat.entities.len()];
    for relation in flat.relations.iter().filter(|r| r.kind == "parent") {
        let missing = |id: &str| AtlasError::Internal(format!("relation to unknown `{id}`"));
        let child = index
            .get(relation.from.as_str())
            .copied()
            .ok_or_else(|| missing(relation.from.as_str()))?;
        let parent = index
            .get(relation.to.as_str())
            .copied()
            .ok_or_else(|| missing(relation.to.as_str()))?;
        parents[child] = Some(parent);
    }
    Ok(parents)
}

fn real(v: f64) -> Real {
    v as Real
}

fn vec3(v: [f64; 3]) -> Vec3 {
    Vec3::new(real(v[0]), real(v[1]), real(v[2]))
}

/// `N` numbers of a list value.
fn numbers<const N: usize>(entity: &FlatEntity, value: &Value) -> Result<[f64; N]> {
    let Value::List(items) = value else {
        return Err(bad_row(entity, "a list of numbers is expected"));
    };
    if items.len() != N {
        return Err(bad_row(entity, "a list of the wrong length"));
    }
    let mut out = [0.0; N];
    for (slot, item) in out.iter_mut().zip(items) {
        let Value::Float(f) = item else {
            return Err(bad_row(entity, "a number is expected"));
        };
        *slot = *f;
    }
    Ok(out)
}

/// The transform of a row, read the way the registry reads it (normalised rotation, identity
/// parts when absent), so the two paths produce the same values.
#[expect(
    clippy::many_single_char_names,
    reason = "the quaternion of a row is x, y, z, w"
)]
fn transform_of(entity: &FlatEntity) -> Result<Transform> {
    let mut transform = Transform::default();
    if let Some(Value::Struct(parts)) = field(entity, "transform") {
        for (name, value) in parts {
            match name.as_str() {
                "position" => transform.translation = vec3(numbers::<3>(entity, value)?),
                "rotation" => {
                    let [x, y, z, w] = numbers::<4>(entity, value)?;
                    let q = Quat::from_xyzw(real(x), real(y), real(z), real(w));
                    let length = q.length();
                    transform.rotation = q / length;
                }
                "scale" => transform.scale = vec3(numbers::<3>(entity, value)?),
                _ => {}
            }
        }
    }
    Ok(transform)
}

/// A number field of a component struct of a row.
fn component_number(entity: &FlatEntity, component: &str, name: &str) -> Result<f64> {
    if let Some(Value::Struct(parts)) = field(entity, component) {
        if let Some((_, Value::Float(f))) = parts.iter().find(|(n, _)| n == name) {
            return Ok(*f);
        }
    }
    Err(bad_row(
        entity,
        "a component field is missing or not a number",
    ))
}

fn spin_of(entity: &FlatEntity) -> Result<Spin> {
    Ok(Spin {
        rate: component_number(entity, "Spin", "rate")?,
        angle: component_number(entity, "Spin", "angle")?,
    })
}

fn look_of(entity: &FlatEntity) -> Result<Look> {
    Ok(Look {
        r: component_number(entity, "Look", "r")?,
        g: component_number(entity, "Look", "g")?,
        b: component_number(entity, "Look", "b")?,
        sx: component_number(entity, "Look", "sx")?,
        sy: component_number(entity, "Look", "sy")?,
        sz: component_number(entity, "Look", "sz")?,
    })
}

fn label_of(entity: &FlatEntity) -> Label {
    Label {
        id: entity.id.as_str().to_owned(),
    }
}
