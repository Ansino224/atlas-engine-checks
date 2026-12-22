//! The scene-to-draw bridge: items per entity, the marker, the order, world transforms through
//! parents and the partial update from the change stream.

#![expect(
    clippy::float_cmp,
    reason = "the expected values are exact by construction"
)]

use atlas_math::{Mat4, Quat, Vec3};
use atlas_project::ComponentTypes;
use atlas_reflect::Value;

use super::bridge::{local_transform, SceneDraw, Shape, ViewItem};
use crate::project::{obj, text, Project};
use crate::studio_support::Folder;

pub const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_ground\", name: \"Ground\", transform: { position: [0.0, -0.1, 0.0] },
      Look: { r: 0.3, g: 0.35, b: 0.4, sx: 20.0, sy: 0.2, sz: 20.0 } },
    { id: \"ent_sphere\", name: \"Ball\", transform: { position: [2.0, 1.0, 0.0] },
      Look: { r: 1.0, g: 0.2, b: 0.1, sx: 1.0, sy: 1.0, sz: 1.0, shape: \"sphere\" } },
    { id: \"ent_crate\", name: \"Crate\", transform: { position: [-2.0, 0.5, 1.0] },
      Look: { r: 0.6, g: 0.4, b: 0.2, sx: 1.0, sy: 1.0, sz: 1.0 } },
    { id: \"ent_lever\", name: \"Arm\", transform: { position: [1.0, 0.0, 0.0] },
      Look: { r: 0.9, g: 0.9, b: 0.9, sx: 2.0, sy: 0.5, sz: 0.5 } },
    { id: \"ent_empty\", name: \"Empty\" },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_lever\", to: \"ent_crate\" },
  ],
}
";

fn open(test: &str) -> (Folder, Project) {
    let dir = Folder::project(test, SCENE);
    let project = Project::open(dir.path(), ComponentTypes::default()).unwrap();
    (dir, project)
}

fn set(project: &mut Project, id: &str, path: &str, value: Value) {
    project
        .run(
            "scene.entity.set",
            obj(&[("id", text(id)), ("path", text(path)), ("value", value)]),
        )
        .unwrap();
}

fn scale_of(item: &super::bridge::ViewItem) -> Vec3 {
    item.matrix.to_scale_rotation_translation().0
}

fn floats(v: &[f64]) -> Value {
    Value::List(v.iter().map(|f| Value::Float(*f)).collect())
}

#[test]
fn every_drawn_entity_gets_one_item_in_id_order() {
    let (_dir, project) = open("bridge-order");
    let mut draw = SceneDraw::default();
    let report = draw.sync(project.scene().unwrap());
    assert!(report.full);
    assert_eq!(report.updated, 5);
    let ids: Vec<&str> = draw.items().map(|i| i.entity.as_str()).collect();
    assert_eq!(ids, ["ent_crate", "ent_ground", "ent_lever", "ent_sphere"]);
    assert_eq!(draw.len(), 4);
}

#[test]
fn a_look_gives_shape_size_and_colour() {
    let (_dir, project) = open("bridge-look");
    let mut draw = SceneDraw::default();
    draw.sync(project.scene().unwrap());
    let ground = &draw.of("ent_ground")[0];
    assert_eq!(ground.shape, Shape::Cuboid);
    assert_eq!(ground.matrix.w_axis.truncate(), Vec3::new(0.0, -0.1, 0.0));
    assert_eq!(scale_of(ground), Vec3::new(20.0, 0.2, 20.0));
    assert_eq!(ground.color, [0.3, 0.35, 0.4, 1.0]);
    let ball = &draw.of("ent_sphere")[0];
    assert_eq!(ball.shape, Shape::Sphere);
    assert_eq!(ball.color, [1.0, 0.2, 0.1, 1.0]);
}

#[test]
fn an_entity_without_look_or_transform_shows_nothing() {
    let (_dir, project) = open("bridge-nowhere");
    let mut draw = SceneDraw::default();
    draw.sync(project.scene().unwrap());
    assert!(draw.of("ent_empty").is_empty());
    assert!(draw.icon("ent_empty").is_none(), "it stands nowhere");
}

#[test]
fn a_child_is_placed_in_its_parents_frame() {
    let (_dir, project) = open("bridge-parent");
    let mut draw = SceneDraw::default();
    draw.sync(project.scene().unwrap());
    let arm = &draw.of("ent_lever")[0];
    // crate at (-2, 0.5, 1) plus the arm's (1, 0, 0)
    assert_eq!(arm.matrix.w_axis.truncate(), Vec3::new(-1.0, 0.5, 1.0));
    assert_eq!(scale_of(arm), Vec3::new(2.0, 0.5, 0.5));
}

#[test]
fn an_edit_rebuilds_only_the_entity_and_its_subtree() {
    let (_dir, mut project) = open("bridge-partial");
    let mut draw = SceneDraw::default();
    draw.sync(project.scene().unwrap());
    set(
        &mut project,
        "ent_crate",
        "transform.position",
        floats(&[0.0, 0.5, 0.0]),
    );
    let report = draw.sync(project.scene().unwrap());
    assert!(!report.full);
    assert_eq!(report.updated, 2, "the crate and its child arm");
    assert_eq!(
        draw.of("ent_lever")[0].matrix.w_axis.truncate(),
        Vec3::new(1.0, 0.5, 0.0)
    );
    // Nothing new: nothing rebuilt.
    let quiet = draw.sync(project.scene().unwrap());
    assert_eq!(
        (
            quiet.full,
            quiet.updated,
            quiet.removed,
            quiet.problems.len()
        ),
        (false, 0, 0, 0)
    );
    set(&mut project, "ent_sphere", "Look.r", Value::Float(0.5));
    let report = draw.sync(project.scene().unwrap());
    assert_eq!((report.full, report.updated), (false, 1));
    assert_eq!(draw.of("ent_sphere")[0].color[0], 0.5);
}

#[test]
fn a_delete_drops_the_items_and_undo_brings_them_back() {
    let (_dir, mut project) = open("bridge-delete");
    let mut draw = SceneDraw::default();
    draw.sync(project.scene().unwrap());
    project
        .run("scene.entity.delete", obj(&[("id", text("ent_sphere"))]))
        .unwrap();
    let report = draw.sync(project.scene().unwrap());
    assert_eq!(report.removed, 1);
    assert!(draw.of("ent_sphere").is_empty());
    assert_eq!(draw.len(), 3);
    assert!(project.undo().unwrap());
    draw.sync(project.scene().unwrap());
    assert_eq!(draw.of("ent_sphere").len(), 1);
    assert_eq!(draw.len(), 4);
}

#[test]
fn a_created_entity_appears_as_an_icon_where_it_stands() {
    let (_dir, mut project) = open("bridge-create");
    let mut draw = SceneDraw::default();
    draw.sync(project.scene().unwrap());
    let made = project
        .run(
            "scene.entity.create",
            obj(&[
                ("name", text("New")),
                (
                    "fields",
                    obj(&[("transform", obj(&[("position", floats(&[1.0, 2.0, 3.0]))]))]),
                ),
            ]),
        )
        .unwrap();
    let id = crate::panel::arg_text(&made, "id").unwrap();
    let report = draw.sync(project.scene().unwrap());
    assert_eq!((report.full, report.updated), (false, 1));
    assert!(draw.of(&id).is_empty());
    let (_, at) = draw.icon(&id).expect("an icon");
    assert_eq!(at, Vec3::new(1.0, 2.0, 3.0));
    // It goes with the entity.
    assert!(project.undo().unwrap());
    draw.sync(project.scene().unwrap());
    assert!(draw.icon(&id).is_none() && draw.icons().count() == 0);
}

#[test]
fn transform_parts_are_read_and_bad_parts_are_identity() {
    let value = Value::Struct(vec![
        ("position".into(), floats(&[1.0, 2.0, 3.0])),
        ("rotation".into(), floats(&[0.0, 0.0, 0.0, 2.0])),
        ("scale".into(), floats(&[2.0, 0.0, 1.0])),
    ]);
    let t = local_transform(Some(&value));
    assert_eq!(t.translation, Vec3::new(1.0, 2.0, 3.0));
    assert_eq!(t.rotation, Quat::IDENTITY);
    assert_eq!(t.scale, Vec3::ONE, "a zero scale is refused whole");
    let short = Value::Struct(vec![("position".into(), floats(&[1.0, 2.0]))]);
    assert_eq!(local_transform(Some(&short)).translation, Vec3::ZERO);
    assert_eq!(local_transform(None), atlas_math::Transform::default());
}

#[test]
fn studio_incremental_sync_still_touches_only_changed_entities() {
    let tri = include_bytes!("../../tests/gate-a/tri.gltf");
    let scene = SCENE.replace(
        "{ id: \"ent_empty\", name: \"Empty\" },",
        "{ id: \"ent_empty\", name: \"Empty\" },
    { id: \"ent_model\", transform: { position: [0.0, 3.0, 0.0] },
      Mesh: { path: \"assets/tri.gltf\", texture: \"\", color: [] } },",
    );
    assert!(scene.contains("ent_model"));
    let dir = Folder::project("bridge-incremental-model", &scene);
    std::fs::create_dir_all(dir.path().join("assets")).unwrap();
    std::fs::write(dir.path().join("assets/tri.gltf"), tri).unwrap();
    let mut project = Project::open(dir.path(), ComponentTypes::default()).unwrap();
    let mut loader = super::loader::ModelLoader::default();
    loader.set_root(dir.path());
    let mut library = super::meshes::MeshLibrary::default();
    let mut draw = SceneDraw::default();
    let mut sync =
        |draw: &mut SceneDraw, project: &Project, loader: &mut super::loader::ModelLoader| {
            draw.sync_with(
                project.scene().unwrap(),
                &mut atlas_scene_render::Models::new(loader, &mut library),
            )
        };
    let first = sync(&mut draw, &project, &mut loader);
    assert!(
        first.full && first.problems.is_empty(),
        "{:?}",
        first.problems
    );
    assert_eq!(first.updated, 6);
    assert_eq!(loader.imports(), 1);
    let model_before = draw.of("ent_model").to_vec();
    let ground_before = draw.of("ent_ground").to_vec();
    // A colour edit of another entity rebuilds that entity only: the model is not read again.
    set(&mut project, "ent_sphere", "Look.r", Value::Float(0.0));
    let edit = sync(&mut draw, &project, &mut loader);
    assert_eq!((edit.full, edit.updated, edit.removed), (false, 1, 0));
    assert_eq!(loader.imports(), 1, "no import for an unrelated edit");
    assert_eq!(draw.of("ent_model"), model_before.as_slice());
    assert_eq!(draw.of("ent_ground"), ground_before.as_slice());
    // Moving the model rebuilds it from the cache, at its new matrix.
    set(
        &mut project,
        "ent_model",
        "transform.position",
        floats(&[0.0, 4.0, 0.0]),
    );
    let moved = sync(&mut draw, &project, &mut loader);
    assert_eq!((moved.full, moved.updated), (false, 1));
    assert_eq!(loader.imports(), 1, "the cache by content hash");
    assert_eq!(draw.of("ent_model")[0].matrix.w_axis.y, 4.0);
    assert_eq!(draw.of("ent_ground"), ground_before.as_slice());
}

/// Models that are there or still load, and how often they were built.
struct Coming {
    there: bool,
    built: usize,
}

impl atlas_scene_render::ModelSource for Coming {
    fn items(
        &mut self,
        entity: &str,
        _: &Value,
        matrix: Mat4,
    ) -> atlas_core::Result<Vec<ViewItem>> {
        self.built += 1;
        Ok(vec![ViewItem {
            entity: entity.to_owned(),
            shape: Shape::Cuboid,
            matrix,
            color: [1.0; 4],
            texture: None,
            material: None,
        }])
    }

    fn ready(&mut self, _: &Value) -> bool {
        self.there
    }
}

#[test]
fn a_new_version_still_on_its_way_keeps_the_last_one_drawn() {
    let scene = "//! atlas scene 1
{ entities: [ { id: \"ent_statue\", transform: {}, Mesh: { path: \"a.gltf\", color: [] } } ] }
";
    let dir = Folder::project("bridge-renew", scene);
    let project = Project::open(dir.path(), crate::studio_support::components()).unwrap();
    let scene = project.scene().unwrap();
    let mut models = Coming {
        there: true,
        built: 0,
    };
    let mut draw = SceneDraw::default();
    draw.sync_with(scene, &mut models);
    models.there = false;
    draw.renew(scene, &["ent_statue".to_owned()], &mut models);
    assert_eq!((draw.of("ent_statue").len(), models.built), (1, 1));
    assert!(draw.waiting().contains("ent_statue"));
    assert!(draw.icon("ent_statue").is_none(), "no placeholder over it");
    assert_eq!(draw.arrived(scene, &mut models).updated, 0);
    models.there = true;
    assert_eq!(draw.arrived(scene, &mut models).updated, 1);
    assert_eq!(models.built, 2);
    assert!(draw.waiting().is_empty());
}
