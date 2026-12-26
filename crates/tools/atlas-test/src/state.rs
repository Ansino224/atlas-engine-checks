//! What a test reads from a run: a field of an entity by scene id, and the whole world as rows
//! for a golden replay. The world place of an entity is `position` (`position.x`, `.y`, `.z`,
//! from its world matrix); the fields of an engine component, or of one the harness registers,
//! are `<Component>.<field>[.<field>...]`, read through reflection.

use atlas_ecs::{Entity, World};
use atlas_history::Hash;
use atlas_reflect::{TypeRegistry, Value};
use atlas_runtime::project::ProjectRun;
use atlas_runtime::SceneId;

use crate::golden::Row;
use crate::scenario::Target;

/// The field of the world place.
const POSITION: &str = "position"; // fixed: the name scenarios use for the world place
/// The axes of the world place.
const AXES: [&str; 3] = ["x", "y", "z"]; // fixed: the fields of `position`

/// The components a test may read: the registry (the engine's components and those the harness
/// registers) and the names of the registered ones, which a golden step's rows hold.
pub(crate) struct Readable<'a> {
    pub(crate) registry: &'a TypeRegistry,
    pub(crate) names: &'a [&'static str],
}

/// A value in one form: a whole number that fits is `Int`, so a value written and read back is
/// the same value.
pub(crate) fn canonical(value: &Value) -> Value {
    match value {
        Value::UInt(n) => i64::try_from(*n).map_or(Value::UInt(*n), Value::Int),
        Value::List(items) => Value::List(items.iter().map(canonical).collect()),
        Value::Struct(fields) => Value::Struct(
            fields
                .iter()
                .map(|(k, v)| (k.clone(), canonical(v)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Whether two stored values are the same: floats bit for bit (a NaN equals itself), the rest
/// in their canonical form.
pub(crate) fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Float(x), Value::Float(y)) => x.to_bits() == y.to_bits(),
        (Value::List(x), Value::List(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b))
        }
        _ => canonical(a) == canonical(b),
    }
}

fn entity_of(world: &World, id: &str) -> Option<Entity> {
    world
        .iter_entities()
        .find(|&e| world.get::<SceneId>(e).is_some_and(|s| s.0 == id))
}

fn no_entity(id: &str) -> String {
    format!("there is no entity with the scene id `{id}`")
}

/// The value at `path` (fields separated by dots, list elements by their index) in `value`.
fn at_path(value: &Value, component: &str, path: &str) -> Result<Value, String> {
    let mut here = value;
    for part in path.split('.').filter(|p| !p.is_empty()) {
        let next = match here {
            Value::List(items) => part.parse::<usize>().ok().and_then(|i| items.get(i)),
            other => other.field(part),
        };
        here = next.ok_or_else(|| format!("`{part}` is not a field of `{component}`"))?;
    }
    Ok(canonical(here))
}

/// Reads one field of one entity.
///
/// # Errors
/// A sentence naming what is missing: the entity, the component (or that the test does not
/// register it) or the field.
pub(crate) fn read_field(
    run: &mut ProjectRun,
    readable: &Readable<'_>,
    target: &Target,
) -> Result<Value, String> {
    let (head, rest) = target
        .field
        .split_once('.')
        .unwrap_or((target.field.as_str(), ""));
    if head == POSITION {
        let places = run.places().map_err(|e| e.to_string())?;
        let (_, place) = places
            .iter()
            .find(|(id, _)| *id == target.entity)
            .ok_or_else(|| no_entity(&target.entity))?;
        return match rest {
            "" => Ok(Value::List(
                place.iter().map(|&v| Value::Float(v)).collect(),
            )),
            axis => AXES
                .iter()
                .position(|a| *a == axis)
                .map(|i| Value::Float(place[i]))
                .ok_or_else(|| format!("`{axis}` is not a field of `position`: it has x, y and z")),
        };
    }
    let world = &run.host().sim().world;
    let entity = entity_of(world, &target.entity).ok_or_else(|| no_entity(&target.entity))?;
    if readable.registry.get(head).is_none() {
        return Err(format!(
            "`{head}` is not a component the test can read: register it with `Harness::component`, or read `position`"
        ));
    }
    let value = readable
        .registry
        .component_value(world, entity, head)
        .map_err(|_| format!("`{}` has no `{head}`", target.entity))?;
    at_path(&value, head, rest)
}

fn flatten(entity: &str, field: &str, value: &Value, out: &mut Vec<Row>) {
    match value {
        Value::Struct(fields) => {
            for (key, v) in fields {
                flatten(entity, &format!("{field}.{key}"), v, out);
            }
        }
        Value::List(items) => {
            for (i, v) in items.iter().enumerate() {
                flatten(entity, &format!("{field}.{i}"), v, out);
            }
        }
        leaf => out.push(Row {
            entity: entity.to_owned(),
            field: field.to_owned(),
            value: canonical(leaf),
        }),
    }
}

/// The rows of `targets`, sorted by entity and field (an element of a list is a row).
///
/// # Errors
/// The target that cannot be read, and the sentence of [`read_field`].
pub(crate) fn traced<'t>(
    run: &mut ProjectRun,
    readable: &Readable<'_>,
    targets: &'t [Target],
) -> Result<Vec<Row>, (&'t Target, String)> {
    let mut out = Vec::new();
    for target in targets {
        let value = read_field(run, readable, target).map_err(|reason| (target, reason))?;
        flatten(&target.entity, &target.field, &value, &mut out);
    }
    out.sort_by(|a, b| (&a.entity, &a.field).cmp(&(&b.entity, &b.field)));
    Ok(out)
}

/// The world as rows, sorted by entity and field: the place of every entity with a scene id
/// and every field of the readable components it has.
///
/// # Errors
/// A failed query of the places.
pub(crate) fn rows(run: &mut ProjectRun, readable: &Readable<'_>) -> atlas_core::Result<Vec<Row>> {
    let mut out = Vec::new();
    for (id, place) in run.places()? {
        for (axis, v) in AXES.iter().zip(place) {
            out.push(Row {
                entity: id.clone(),
                field: format!("{POSITION}.{axis}"),
                value: Value::Float(v),
            });
        }
    }
    let world = &run.host().sim().world;
    for entity in world.iter_entities() {
        let Some(id) = world.get::<SceneId>(entity) else {
            continue;
        };
        for name in readable.names {
            if let Ok(value) = readable.registry.component_value(world, entity, name) {
                flatten(&id.0, name, &value, &mut out);
            }
        }
    }
    out.sort_by(|a, b| (&a.entity, &a.field).cmp(&(&b.entity, &b.field)));
    Ok(out)
}

/// The hash of rows: SHA-256 of each row's entity, field and value (floats by their bits).
pub(crate) fn hash(rows: &[Row]) -> String {
    let mut bytes = Vec::new();
    for row in rows {
        bytes.extend_from_slice(row.entity.as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(row.field.as_bytes());
        bytes.push(0);
        let value = match &row.value {
            Value::Float(x) => format!("f{:016x}", x.to_bits()),
            other => format!("v{other:?}"),
        };
        bytes.extend_from_slice(value.as_bytes());
        bytes.push(b'\n');
    }
    Hash::of(&bytes).to_string()
}
