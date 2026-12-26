//! The draw items of one scene entity, with no GPU. An entity with a `Look` (colour `r g b`,
//! size `sx sy sz`, optional `shape: "sphere"`) is a cuboid or a sphere of that size and colour;
//! an entity with a `Mesh` component is the model file it names (read through a
//! [`ModelSource`]); a model that cannot be shown is a grey marker cuboid and a reported
//! problem. An entity with neither, or whose `Mesh` names no file (an empty `path`), draws nothing
//! (the editor shows an icon).

use atlas_core::{AtlasError, Result};
use atlas_math::{Mat4, Quat, Real, Transform, Vec3};
use atlas_reflect::Value;

/// The field of an entity that places it.
pub const TRANSFORM: &str = "transform"; // fixed: the scene format's transform field
/// The component that gives an entity a colour and a size (the samples' convention).
pub const LOOK: &str = "Look"; // fixed: the look component of the sample scenes
/// The component that names a model file of the project.
pub const MESH: &str = "Mesh"; // fixed: the name of the `Mesh` component of atlas-scene
/// The size of the marker cuboid, metres.
pub const MARKER_SIZE: Real = 0.5; // fixed: half a metre, large enough to see and click at the default view
/// The colour of a marker (linear).
pub const MARKER_COLOR: [f32; 4] = [0.5, 0.5, 0.5, 1.0]; // fixed: neutral grey
/// The colour of a look with no colour fields (linear).
const LOOK_COLOR: [f32; 4] = [0.8, 0.8, 0.8, 1.0]; // fixed: light grey

/// What an item draws.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Shape {
    /// The unit cuboid (half extents 0.5), scaled by the item matrix.
    Cuboid,
    /// The unit sphere (radius 0.5), scaled by the item matrix.
    Sphere,
    /// Part `part` of the converted model named `model`.
    Model {
        /// The model name in the mesh library.
        model: String,
        /// The part index.
        part: usize,
    },
}

/// One thing to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewItem {
    /// The entity it shows.
    pub entity: String,
    /// The mesh.
    pub shape: Shape,
    /// The world matrix (`Real`), the size of the look folded in; shear is kept.
    pub matrix: Mat4,
    /// Linear RGBA colour.
    pub color: [f32; 4],
    /// The texture name in the mesh library, if any.
    pub texture: Option<String>,
    /// The material name in the mesh library, if any (the standard PBR model).
    pub material: Option<String>,
}

/// Where the models of `Mesh` components come from.
pub trait ModelSource {
    /// The draw items of the `Mesh` value of `entity` at `world`.
    ///
    /// # Errors
    /// A coded error naming the entity, the path and the cause.
    fn items(&mut self, entity: &str, mesh: &Value, world: Mat4) -> Result<Vec<ViewItem>>;

    /// Whether the files of the `Mesh` value are there (or known to be bad), so
    /// [`ModelSource::items`] says what is drawn; while they load the host draws its placeholder.
    fn ready(&mut self, mesh: &Value) -> bool {
        let _ = mesh;
        true
    }
}

/// A field of an entity by name.
#[must_use]
pub fn field<'a>(fields: &'a [(String, Value)], name: &str) -> Option<&'a Value> {
    fields.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

fn number(value: &Value) -> Option<Real> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "scene numbers written as integers are small"
    )]
    match value {
        Value::Float(f) if f.is_finite() => Some(*f as Real),
        Value::Int(i) => Some(*i as Real),
        Value::UInt(u) => Some(*u as Real),
        _ => None,
    }
}

pub(crate) fn numbers<const N: usize>(value: Option<&Value>) -> Option<[Real; N]> {
    let Some(Value::List(list)) = value else {
        return None;
    };
    if list.len() != N {
        return None;
    }
    let mut out = [0.0; N];
    for (slot, v) in out.iter_mut().zip(list) {
        *slot = number(v)?;
    }
    Some(out)
}

/// The local transform of a `transform` value: `position`, `rotation` (x y z w, normalised) and
/// `scale`; a part that is missing or not valid is the identity part.
#[must_use]
pub fn local_transform(value: Option<&Value>) -> Transform {
    let mut out = Transform::default();
    let Some(value) = value else { return out };
    if let Some(p) = numbers::<3>(value.field("position")) {
        out.translation = Vec3::new(p[0], p[1], p[2]);
    }
    if let Some(q) = numbers::<4>(value.field("rotation")) {
        let q = Quat::from_xyzw(q[0], q[1], q[2], q[3]);
        let length = q.length();
        if length.is_finite() && length > 0.0 {
            out.rotation = q / length;
        }
    }
    if let Some(s) = numbers::<3>(value.field("scale")) {
        if s.iter().all(|v| *v != 0.0) {
            out.scale = Vec3::new(s[0], s[1], s[2]);
        }
    }
    out
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "colours are stored as f32 for the GPU"
)]
fn channel(look: &Value, name: &str, default: f32) -> f32 {
    look.field(name)
        .and_then(number)
        .map_or(default, |v| v.clamp(0.0, 1.0) as f32)
}

/// The grey marker cuboid of `entity` at `world`.
#[must_use]
pub fn marker(entity: &str, world: Mat4) -> Vec<ViewItem> {
    vec![ViewItem {
        entity: entity.to_owned(),
        shape: Shape::Cuboid,
        matrix: world * Mat4::from_scale(Vec3::splat(MARKER_SIZE)),
        color: MARKER_COLOR,
        texture: None,
        material: None,
    }]
}

/// The item of a `Look` value of `entity` at `world`.
#[must_use]
pub fn look_items(entity: &str, look: &Value, world: Mat4) -> Vec<ViewItem> {
    let size = |name: &str| {
        look.field(name)
            .and_then(number)
            .filter(|v| *v != 0.0)
            .unwrap_or(1.0)
    };
    let shape = match look.field("shape") {
        Some(Value::Str(s)) if s == "sphere" => Shape::Sphere,
        _ => Shape::Cuboid,
    };
    vec![ViewItem {
        entity: entity.to_owned(),
        shape,
        matrix: world * Mat4::from_scale(Vec3::new(size("sx"), size("sy"), size("sz"))),
        color: [
            channel(look, "r", LOOK_COLOR[0]),
            channel(look, "g", LOOK_COLOR[1]),
            channel(look, "b", LOOK_COLOR[2]),
            1.0,
        ],
        texture: None,
        material: None,
    }]
}

/// Whether a `Mesh` value names no file: a component added and not filled in yet.
#[must_use]
pub fn names_nothing(mesh: &Value) -> bool {
    matches!(mesh.field("path"), Some(Value::Str(p)) if p.is_empty())
}

/// The items of one entity (its `fields`) at `world`: its model when it has a `Mesh` that names
/// one (a marker, and the error in `problems`, when the model cannot be shown), else its `Look`,
/// else nothing.
pub fn entity_items(
    entity: &str,
    fields: &[(String, Value)],
    world: Mat4,
    models: &mut dyn ModelSource,
    problems: &mut Vec<(String, AtlasError)>,
) -> Vec<ViewItem> {
    if let Some(mesh) = field(fields, MESH).filter(|m| !names_nothing(m)) {
        return match models.items(entity, mesh, world) {
            Ok(items) if !items.is_empty() => items,
            Ok(_) => marker(entity, world),
            Err(error) => {
                problems.push((entity.to_owned(), error));
                marker(entity, world)
            }
        };
    }
    field(fields, LOOK).map_or_else(Vec::new, |look| look_items(entity, look, world))
}
