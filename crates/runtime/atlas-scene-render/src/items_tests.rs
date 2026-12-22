//! The items of one entity: a look with its size in the matrix, a sphere, nothing for an entity
//! with neither look nor mesh, a marker and a problem for a model that cannot be shown, and the
//! transform parts read with bad parts as the identity.

#![expect(
    clippy::float_cmp,
    reason = "the expected values are exact by construction"
)]

use atlas_core::{AtlasError, Result};
use atlas_math::{Mat4, Quat, Vec3};
use atlas_reflect::Value;

use crate::items::{entity_items, local_transform, ModelSource, Shape, ViewItem};
use crate::{MARKER_COLOR, MARKER_SIZE};

fn floats(v: &[f64]) -> Value {
    Value::List(v.iter().map(|f| Value::Float(*f)).collect())
}

fn look(fields: &[(&str, Value)]) -> Vec<(String, Value)> {
    vec![(
        "Look".to_owned(),
        Value::Struct(
            fields
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect(),
        ),
    )]
}

/// Fails every model with an internal error; counts the calls.
struct Failing(usize);

impl ModelSource for Failing {
    fn items(&mut self, _: &str, _: &Value, _: Mat4) -> Result<Vec<ViewItem>> {
        self.0 += 1;
        Err(AtlasError::Internal("no file".to_owned()))
    }
}

#[test]
fn a_look_gives_shape_size_colour_and_its_world() {
    let world = Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0));
    let fields = look(&[
        ("r", Value::Float(0.25)),
        ("g", Value::Float(2.0)),
        ("sx", Value::Float(4.0)),
        ("sy", Value::Int(2)),
        ("shape", Value::Str("sphere".into())),
    ]);
    let mut problems = Vec::new();
    let items = entity_items("ent_a", &fields, world, &mut Failing(0), &mut problems);
    assert_eq!(items.len(), 1);
    let item = &items[0];
    assert_eq!(item.shape, Shape::Sphere);
    assert_eq!(item.color, [0.25, 1.0, 0.8, 1.0], "clamped, default blue");
    assert_eq!(
        item.matrix,
        world * Mat4::from_scale(Vec3::new(4.0, 2.0, 1.0))
    );
    assert!(problems.is_empty());
}

#[test]
fn an_entity_with_neither_look_nor_mesh_draws_nothing() {
    let mut problems = Vec::new();
    let fields = vec![("note".to_owned(), Value::Str("data".into()))];
    let items = entity_items(
        "ent_a",
        &fields,
        Mat4::IDENTITY,
        &mut Failing(0),
        &mut problems,
    );
    assert!(items.is_empty() && problems.is_empty());
}

#[test]
fn a_run_draws_nothing_for_an_entity_without_a_model() {
    let named = |path: &str| {
        let mesh = Value::Struct(vec![("path".to_owned(), Value::Str(path.into()))]);
        vec![("Mesh".to_owned(), mesh)]
    };
    let mut source = Failing(0);
    let mut problems = Vec::new();
    let mut items = |fields: &[(String, Value)]| {
        entity_items("ent_a", fields, Mat4::IDENTITY, &mut source, &mut problems)
    };
    // A camera, a light or a body has neither look nor mesh; a mesh with no file names no model.
    let camera = vec![("Camera".to_owned(), Value::Struct(Vec::new()))];
    assert!(items(&camera).is_empty());
    assert!(items(&named("")).is_empty(), "no marker for no model");
    // Its look is drawn instead when it has one.
    let mut both = named("");
    both.extend(look(&[("r", Value::Float(0.5))]));
    assert_eq!(items(&both).len(), 1);
    // A file that cannot be shown is still a marker and a problem.
    assert_eq!(items(&named("models/lost.glb")).len(), 1);
    assert_eq!((source.0, problems.len()), (1, 1));
}

#[test]
fn a_model_that_fails_is_a_marker_and_one_problem() {
    let world = Mat4::from_translation(Vec3::new(0.0, 1.0, 0.0));
    let fields = vec![("Mesh".to_owned(), Value::Struct(Vec::new()))];
    let mut source = Failing(0);
    let mut problems = Vec::new();
    let items = entity_items("ent_m", &fields, world, &mut source, &mut problems);
    assert_eq!(source.0, 1);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].shape, Shape::Cuboid);
    assert_eq!(items[0].color, MARKER_COLOR);
    assert_eq!(
        items[0].matrix,
        world * Mat4::from_scale(Vec3::splat(MARKER_SIZE))
    );
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].0, "ent_m");
}

#[test]
fn transform_parts_are_read_and_bad_parts_are_identity() {
    let value = Value::Struct(vec![
        ("position".into(), floats(&[1.0, 2.0, 3.0])),
        ("rotation".into(), floats(&[0.0, 0.0, 0.0, 2.0])),
        ("scale".into(), floats(&[1.0, 0.0, 1.0])),
    ]);
    let t = local_transform(Some(&value));
    assert_eq!(t.translation, Vec3::new(1.0, 2.0, 3.0));
    assert_eq!(t.rotation, Quat::IDENTITY, "normalised");
    assert_eq!(t.scale, Vec3::ONE, "a zero scale is refused");
    assert_eq!(local_transform(None), atlas_math::Transform::default());
}
