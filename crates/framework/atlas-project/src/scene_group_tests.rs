//! Group, ungroup and pivot (GR-2): the world place of every part is kept within one rounding,
//! rotation and scale are kept bit for bit, and each command is one undo step that restores the
//! text byte for byte. World matrices are read by loading the text with `atlas-scene`, the way a
//! run reads it, so the oracle is not the code under test.

#![expect(
    clippy::float_cmp,
    reason = "grouping must keep rotation and scale bit for bit"
)]

use std::collections::BTreeMap;
use std::f64::consts::FRAC_1_SQRT_2;
use std::fmt::Write as _;

use atlas_command::RunResult;
use atlas_ecs::World;
use atlas_format::{parse, Limits};
use atlas_math::Mat4;
use atlas_reflect::Value;
use atlas_scene::{
    flatten, propagate, spawn_flat_registered, FlattenLimits, Folder, Group, Prefab, PrefabLibrary,
    Registry, WorldMatrix,
};
use proptest::prelude::*;

use crate::scene_rig::{code, obj, text, Rig, SCENE_PATH};

/// Three turned, scaled boxes about 10 km from the origin, a turned floor with a lamp on it, and
/// a stretched entity (a non-uniform scale).
pub(crate) const BOXES: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_floor1\", name: \"Floor\", transform: { position: [5.0, 0.0, 0.0], rotation: [0.0, 0.7071067811865476, 0.0, 0.7071067811865476] } },
    { id: \"ent_cubea\", name: \"A\", transform: { position: [10000.1, 1.5, -10000.7], rotation: [0.0, 0.3826834323650898, 0.0, 0.9238795325112867], scale: [2.0, 0.5, 1.25] } },
    { id: \"ent_cubeb\", name: \"B\", transform: { position: [10003.3, 0.5, -9998.9], rotation: [0.1, 0.2, 0.3, 0.9], scale: [1.0, 3.0, 1.0] } },
    // the third box
    { id: \"ent_cubec\", name: \"C\", transform: { position: [9997.7, 2.25, -10001.3], scale: [0.5, 0.5, 0.5] } },
    { id: \"ent_lampx\", name: \"Lamp\", transform: { position: [1.0, 2.0, 3.0] } },
    { id: \"ent_stretch\", name: \"Stretch\", transform: { scale: [3.0, 1.0, 1.0] } },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_lampx\", to: \"ent_floor1\" },
  ],
}
";

const CUBES: [&str; 3] = ["ent_cubea", "ent_cubeb", "ent_cubec"];

/// A quarter turn about Y, as `[x, y, z, w]`.
pub(crate) const QUARTER_Y: [f64; 4] = [0.0, FRAC_1_SQRT_2, 0.0, FRAC_1_SQRT_2];
/// An eighth of a turn about Y.
pub(crate) const EIGHTH_Y: [f64; 4] = [0.0, 0.382_683_432_365_089_8, 0.0, 0.923_879_532_511_286_7];

/// The world matrix of every entity, by id, as a run computes it from the text.
pub(crate) fn worlds(scene: &str) -> BTreeMap<String, Mat4> {
    let document = parse(SCENE_PATH, scene, &Limits::default()).unwrap();
    let mut value = document.value;
    // Names are data the registry does not spawn.
    if let Value::Struct(fields) = &mut value {
        for (name, field) in fields.iter_mut() {
            if let (true, Value::List(rows)) = (name == "entities", field) {
                for row in rows {
                    if let Value::Struct(f) = row {
                        f.retain(|(k, _)| k != "name");
                    }
                }
            }
        }
    }
    let prefab = Prefab::from_value(SCENE_PATH, &value).unwrap();
    let flat = flatten(&prefab, &PrefabLibrary::new(), &FlattenLimits::default()).unwrap();
    let mut registry = Registry::new();
    registry.register::<Folder>().unwrap();
    registry.register::<Group>().unwrap();
    let mut world = World::new();
    let spawned = spawn_flat_registered(&mut world, &flat, &registry).unwrap();
    propagate(&mut world).unwrap();
    flat.entities
        .iter()
        .zip(spawned)
        .map(|(row, entity)| {
            let matrix = world
                .get::<WorldMatrix>(entity)
                .map_or(Mat4::IDENTITY, |m| m.0);
            (row.id.as_str().to_owned(), matrix)
        })
        .collect()
}

pub(crate) fn ids(list: &[&str]) -> Value {
    Value::List(list.iter().map(|s| text(s)).collect())
}

pub(crate) fn floats(values: &[f64]) -> Value {
    Value::List(values.iter().map(|v| Value::Float(*v)).collect())
}

pub(crate) fn id_of(done: &RunResult) -> String {
    match done.value.field("id") {
        Some(Value::Str(id)) => id.clone(),
        other => panic!("no id in {other:?}"),
    }
}

/// A field of an entity row of the open scene (`transform`, `Group`, ...).
pub(crate) fn row_field(rig: &Rig, id: &str, name: &str) -> Option<Value> {
    let doc = rig.session().scene(SCENE_PATH).unwrap();
    let row = doc.entity(id)?;
    row.fields
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.clone())
}

pub(crate) fn parent_of(rig: &Rig, id: &str) -> Option<String> {
    let doc = rig.session().scene(SCENE_PATH).unwrap();
    doc.entity(id).and_then(|r| r.parent.clone())
}

fn position_of(rig: &Rig, id: &str) -> [f64; 3] {
    let transform = row_field(rig, id, "transform").unwrap();
    let Some(Value::List(items)) = transform.field("position") else {
        panic!("no position in {transform:?}")
    };
    let mut out = [0.0; 3];
    for (slot, item) in out.iter_mut().zip(items) {
        *slot = match item {
            Value::Float(f) => *f,
            Value::Int(i) => *i as f64,
            other => panic!("{other:?}"),
        };
    }
    out
}

/// Each entry of `after` equals `before` within one rounding of the larger of the coordinates
/// involved (the entry and the pivot component of its row); the rotation and scale columns are
/// equal exactly.
pub(crate) fn assert_one_rounding(before: &Mat4, after: &Mat4, pivot: [f64; 3], what: &str) {
    let (a, b) = (before.to_cols_array(), after.to_cols_array());
    for column in 0..3 {
        for row in 0..4 {
            let k = column * 4 + row;
            assert_eq!(a[k], b[k], "{what}: column {column} row {row}");
        }
    }
    for (row, along) in pivot.iter().enumerate() {
        let k = 12 + row;
        let larger = a[k].abs().max(b[k].abs()).max(along.abs());
        assert!(
            (a[k] - b[k]).abs() <= f64::EPSILON * larger,
            "{what}: translation {row}: {} against {}",
            a[k],
            b[k]
        );
    }
}

/// Every entry within `relative` of the larger entry (for edits that turn or scale).
pub(crate) fn assert_close(before: &Mat4, after: &Mat4, relative: f64, what: &str) {
    for (k, (a, b)) in before
        .to_cols_array()
        .iter()
        .zip(after.to_cols_array())
        .enumerate()
    {
        let larger = a.abs().max(b.abs()).max(1.0);
        assert!(
            (a - b).abs() <= relative * larger,
            "{what}: entry {k}: {a} against {b}"
        );
    }
}

fn group_cubes(rig: &mut Rig, kind: &str) -> RunResult {
    rig.run(
        "scene.group.create",
        &[("ids", ids(&CUBES)), ("kind", text(kind))],
    )
    .unwrap()
}

#[test]
fn group_keeps_world_place_within_one_rounding() {
    let mut rig = Rig::with_scene(BOXES);
    let before = worlds(&rig.scene_text());
    let done = group_cubes(&mut rig, "group");
    let group = id_of(&done);
    let after = worlds(&rig.scene_text());
    let pivot = position_of(&rig, &group);
    for cube in CUBES {
        assert_eq!(parent_of(&rig, cube).as_deref(), Some(group.as_str()));
        assert_one_rounding(&before[cube], &after[cube], pivot, cube);
    }
    assert_eq!(
        parent_of(&rig, &group),
        None,
        "the group goes under the parent"
    );
    assert_eq!(row_field(&rig, &group, "Group"), Some(obj(&[])));
    assert_eq!(
        done.value.field("name"),
        Some(&text("Group")),
        "the default name"
    );
    // The untouched entities keep their text.
    for id in ["ent_floor1", "ent_lampx", "ent_stretch"] {
        assert_eq!(before[id], after[id], "{id}");
    }
}

#[test]
fn group_keeps_rotation_and_scale_bit_for_bit() {
    let mut rig = Rig::with_scene(BOXES);
    let rotations: Vec<_> = CUBES
        .iter()
        .map(|c| row_field(&rig, c, "transform").unwrap())
        .collect();
    group_cubes(&mut rig, "group");
    for (cube, old) in CUBES.iter().zip(&rotations) {
        let new = row_field(&rig, cube, "transform").unwrap();
        assert_eq!(new.field("rotation"), old.field("rotation"), "{cube}");
        assert_eq!(new.field("scale"), old.field("scale"), "{cube}");
    }
}

#[test]
fn group_pivot_is_the_bottom_centre_of_the_bounds() {
    let mut rig = Rig::with_scene(BOXES);
    let group = id_of(&group_cubes(&mut rig, "group"));
    let centre = f64::midpoint;
    assert_eq!(
        position_of(&rig, &group),
        [centre(9997.7, 10003.3), 0.5, centre(-10001.3, -9998.9)]
    );
    let transform = row_field(&rig, &group, "transform").unwrap();
    assert_eq!(transform.field("rotation"), None, "identity rotation");
    assert_eq!(transform.field("scale"), None, "scale one");
    // A pivot the caller gives (the Studio's bounds of the drawn items) is used as it is.
    let mut rig = Rig::with_scene(BOXES);
    let given = rig
        .run(
            "scene.group.create",
            &[
                ("ids", ids(&CUBES)),
                ("pivot", floats(&[10000.0, 0.0, -10000.0])),
            ],
        )
        .unwrap();
    assert_eq!(position_of(&rig, &id_of(&given)), [10000.0, 0.0, -10000.0]);
}

#[test]
fn group_refuses_ids_under_different_parents() {
    let mut rig = Rig::with_scene(BOXES);
    let before = rig.scene_text();
    let mixed = rig.run(
        "scene.group.create",
        &[("ids", ids(&["ent_cubea", "ent_lampx"]))],
    );
    assert_eq!(code(&mixed), "ATL-PROJECT-0038");
    let unknown = rig.run(
        "scene.group.create",
        &[("ids", ids(&["ent_cubea", "ent_nothing"]))],
    );
    assert_eq!(code(&unknown), "ATL-PROJECT-0012");
    let twice = rig.run(
        "scene.group.create",
        &[("ids", ids(&["ent_cubea", "ent_cubea"]))],
    );
    assert_eq!(code(&twice), "ATL-PROJECT-0014");
    let kind = rig.run(
        "scene.group.create",
        &[("ids", ids(&["ent_cubea"])), ("kind", text("model"))],
    );
    assert_eq!(code(&kind), "ATL-PROJECT-0014");
    assert_eq!(rig.scene_text(), before, "nothing changed");
}

#[test]
fn group_into_folder_has_identity_transform() {
    let mut rig = Rig::with_scene(BOXES);
    let before_text: Vec<_> = CUBES
        .iter()
        .map(|c| row_field(&rig, c, "transform"))
        .collect();
    let before = worlds(&rig.scene_text());
    let folder = id_of(&group_cubes(&mut rig, "folder"));
    assert_eq!(row_field(&rig, &folder, "Folder"), Some(obj(&[])));
    assert_eq!(row_field(&rig, &folder, "transform"), None);
    assert_eq!(row_field(&rig, &folder, "Group"), None);
    let after = worlds(&rig.scene_text());
    for (cube, old) in CUBES.iter().zip(before_text) {
        assert_eq!(row_field(&rig, cube, "transform"), old, "{cube}: text kept");
        assert_eq!(before[*cube], after[*cube], "{cube}: world kept exactly");
    }
    let done = rig.run("scene.get", &[("id", text(&folder))]).unwrap();
    assert_eq!(done.value.field("name"), Some(&text("Folder")));
}

#[test]
fn empty_folder_is_created_under_the_parent() {
    let mut rig = Rig::with_scene(BOXES);
    let make = |rig: &mut Rig, kind: &str, parent: Option<&str>| {
        let mut args = vec![("ids", ids(&[])), ("kind", text(kind))];
        if let Some(parent) = parent {
            args.push(("parent", text(parent)));
        }
        let done = rig.run("scene.group.create", &args).unwrap();
        (id_of(&done), done.value.field("name").cloned())
    };
    let (first, name) = make(&mut rig, "folder", Some("ent_floor1"));
    assert_eq!(parent_of(&rig, &first).as_deref(), Some("ent_floor1"));
    assert_eq!(name, Some(text("Folder")));
    let (second, name) = make(&mut rig, "folder", Some("ent_floor1"));
    assert_eq!(name, Some(text("Folder 2")), "the next free number");
    assert_ne!(first, second);
    let (root, name) = make(&mut rig, "group", None);
    assert_eq!(parent_of(&rig, &root), None);
    assert_eq!(name, Some(text("Group")));
    let named = rig
        .run(
            "scene.group.create",
            &[
                ("ids", ids(&[])),
                ("name", text("Props")),
                ("id", text("ent_props")),
            ],
        )
        .unwrap();
    assert_eq!(id_of(&named), "ent_props");
    assert_eq!(named.value.field("name"), Some(&text("Props")));
    let missing = rig.run(
        "scene.group.create",
        &[("ids", ids(&[])), ("parent", text("ent_nothing"))],
    );
    assert_eq!(code(&missing), "ATL-PROJECT-0012");
}

#[test]
fn ungroup_keeps_world_place_and_deletes_the_group() {
    let mut rig = Rig::with_scene(BOXES);
    let original = worlds(&rig.scene_text());
    let group = id_of(&group_cubes(&mut rig, "group"));
    let pivot = position_of(&rig, &group);
    let done = rig
        .run("scene.group.ungroup", &[("id", text(&group))])
        .unwrap();
    assert_eq!(
        done.value.field("children"),
        Some(&ids(&CUBES)),
        "the children, in tree order"
    );
    let doc = rig.session().scene(SCENE_PATH).unwrap();
    assert!(doc.entity(&group).is_none(), "the group is deleted");
    let after = worlds(&rig.scene_text());
    for cube in CUBES {
        assert_eq!(parent_of(&rig, cube), None);
        assert_one_rounding(&original[cube], &after[cube], pivot, cube);
    }
    // The children take the group's place among its siblings.
    let order: Vec<String> = rig
        .session()
        .scene(SCENE_PATH)
        .unwrap()
        .entities()
        .iter()
        .filter(|e| e.parent.is_none())
        .map(|e| e.id.clone())
        .collect();
    assert_eq!(
        order,
        [
            "ent_floor1",
            "ent_cubea",
            "ent_cubeb",
            "ent_cubec",
            "ent_stretch"
        ]
    );
}

#[test]
fn ungroup_of_a_turned_group_keeps_the_world_place() {
    let mut rig = Rig::with_scene(BOXES);
    let group = id_of(&group_cubes(&mut rig, "group"));
    // Turn the group a quarter about Y (its parts follow).
    rig.run(
        "scene.entity.set",
        &[
            ("id", text(&group)),
            ("path", text("transform.rotation")),
            ("value", floats(&QUARTER_Y)),
        ],
    )
    .unwrap();
    let turned = worlds(&rig.scene_text());
    rig.run("scene.group.ungroup", &[("id", text(&group))])
        .unwrap();
    let after = worlds(&rig.scene_text());
    for cube in CUBES {
        assert_close(&turned[cube], &after[cube], 1e-12, cube);
    }
}

#[test]
fn ungroup_refuses_a_plain_entity() {
    let mut rig = Rig::with_scene(BOXES);
    let before = rig.scene_text();
    let plain = rig.run("scene.group.ungroup", &[("id", text("ent_floor1"))]);
    assert_eq!(code(&plain), "ATL-PROJECT-0039");
    let missing = rig.run("scene.group.ungroup", &[("id", text("ent_nothing"))]);
    assert_eq!(code(&missing), "ATL-PROJECT-0012");
    assert_eq!(rig.scene_text(), before);
    // A Folder ungroups too, and its children's text is kept exactly.
    let folder = id_of(&group_cubes(&mut rig, "folder"));
    rig.run("scene.group.ungroup", &[("id", text(&folder))])
        .unwrap();
    assert_eq!(rig.scene_text(), before, "a folder round trip is exact");
}

#[test]
fn pivot_moves_the_group_not_its_children() {
    let mut rig = Rig::with_scene(BOXES);
    let group = id_of(&group_cubes(&mut rig, "group"));
    let grouped = worlds(&rig.scene_text());
    let kept: Vec<_> = CUBES
        .iter()
        .map(|c| row_field(&rig, c, "transform").unwrap())
        .collect();
    rig.run(
        "scene.group.pivot",
        &[
            ("id", text(&group)),
            (
                "transform",
                obj(&[("position", floats(&[10001.0, 0.0, -10000.0]))]),
            ),
        ],
    )
    .unwrap();
    assert_eq!(position_of(&rig, &group), [10001.0, 0.0, -10000.0]);
    let moved = worlds(&rig.scene_text());
    for (cube, old) in CUBES.iter().zip(&kept) {
        assert_close(&grouped[*cube], &moved[*cube], f64::EPSILON * 2.0, cube);
        let new = row_field(&rig, cube, "transform").unwrap();
        assert_eq!(new.field("rotation"), old.field("rotation"), "{cube}");
        assert_eq!(new.field("scale"), old.field("scale"), "{cube}");
    }
    // A turned pivot: the parts are written again and stay where they were.
    rig.run(
        "scene.group.pivot",
        &[
            ("id", text(&group)),
            (
                "transform",
                obj(&[
                    ("position", floats(&[10001.0, 0.0, -10000.0])),
                    ("rotation", floats(&QUARTER_Y)),
                ]),
            ),
        ],
    )
    .unwrap();
    let turned = worlds(&rig.scene_text());
    for cube in CUBES {
        assert_close(&grouped[cube], &turned[cube], 1e-12, cube);
    }
    // A stretched pivot over turned parts would need a shear: refused, nothing changes.
    let before = rig.scene_text();
    let stretched = rig.run(
        "scene.group.pivot",
        &[
            ("id", text(&group)),
            ("transform", obj(&[("scale", floats(&[2.0, 1.0, 1.0]))])),
        ],
    );
    assert_eq!(code(&stretched), "ATL-PROJECT-0041");
    assert_eq!(rig.scene_text(), before);
    let plain = rig.run(
        "scene.group.pivot",
        &[("id", text("ent_floor1")), ("transform", obj(&[]))],
    );
    assert_eq!(code(&plain), "ATL-PROJECT-0040");
}

/// A pivot that only moves leaves the turn and the scale of every part as they are written, also
/// in a turned, stretched and mirrored group, where the parts' places are computed.
#[test]
fn a_moved_pivot_keeps_the_turn_and_scale_text_of_the_parts() {
    let mut rig = Rig::with_scene(BOXES);
    let group = id_of(&group_cubes(&mut rig, "group"));
    for (path, value) in [
        ("transform.rotation", floats(&EIGHTH_Y)),
        ("transform.scale", floats(&[3.0, -0.7, 1.3])),
    ] {
        let args = [("id", text(&group)), ("path", text(path)), ("value", value)];
        rig.run("scene.entity.set", &args).unwrap();
    }
    let before = worlds(&rig.scene_text());
    let kept: Vec<_> = CUBES
        .iter()
        .map(|c| row_field(&rig, c, "transform").unwrap())
        .collect();
    let place = obj(&[
        ("position", floats(&[10001.0, 0.3, -10000.0])),
        ("rotation", floats(&EIGHTH_Y)),
        ("scale", floats(&[3.0, -0.7, 1.3])),
    ]);
    let args = [("id", text(&group)), ("transform", place)];
    rig.run("scene.group.pivot", &args).unwrap();
    let after = worlds(&rig.scene_text());
    for (cube, old) in CUBES.iter().zip(&kept) {
        assert_close(&before[*cube], &after[*cube], f64::EPSILON * 8.0, cube);
        let new = row_field(&rig, cube, "transform").unwrap();
        assert_ne!(new.field("position"), old.field("position"), "{cube}");
        assert_eq!(new.field("rotation"), old.field("rotation"), "{cube}");
        assert_eq!(new.field("scale"), old.field("scale"), "{cube}");
    }
}

#[test]
fn pivot_in_world_space_converts_to_local() {
    let mut rig = Rig::with_scene(BOXES);
    // A group of the lamp sits under the turned floor.
    let group = id_of(
        &rig.run("scene.group.create", &[("ids", ids(&["ent_lampx"]))])
            .unwrap(),
    );
    assert_eq!(parent_of(&rig, &group).as_deref(), Some("ent_floor1"));
    let before = worlds(&rig.scene_text());
    rig.run(
        "scene.group.pivot",
        &[
            ("id", text(&group)),
            ("space", text("world")),
            ("transform", obj(&[("position", floats(&[8.0, 0.0, -1.0]))])),
        ],
    )
    .unwrap();
    let after = worlds(&rig.scene_text());
    let at = after[&group].to_cols_array();
    for (row, want) in [8.0, 0.0, -1.0].iter().enumerate() {
        assert!(
            (at[12 + row] - want).abs() <= 1e-12,
            "pivot {row}: {}",
            at[12 + row]
        );
    }
    assert_close(&before["ent_lampx"], &after["ent_lampx"], 1e-12, "lamp");
    // Under a stretched parent a turned world pivot cannot be a local transform.
    let mut rig = Rig::with_scene(BOXES);
    rig.run(
        "scene.entity.reparent",
        &[("id", text("ent_cubec")), ("parent", text("ent_stretch"))],
    )
    .unwrap();
    let group = id_of(
        &rig.run("scene.group.create", &[("ids", ids(&["ent_cubec"]))])
            .unwrap(),
    );
    let before = rig.scene_text();
    let sheared = rig.run(
        "scene.group.pivot",
        &[
            ("id", text(&group)),
            ("space", text("world")),
            ("transform", obj(&[("rotation", floats(&EIGHTH_Y))])),
        ],
    );
    assert_eq!(code(&sheared), "ATL-PROJECT-0041");
    assert_eq!(rig.scene_text(), before);
    let space = rig.run(
        "scene.group.pivot",
        &[
            ("id", text(&group)),
            ("space", text("screen")),
            ("transform", obj(&[])),
        ],
    );
    assert_eq!(code(&space), "ATL-PROJECT-0014");
}

#[test]
fn every_group_command_is_one_undo_step() {
    let mut rig = Rig::with_scene(BOXES);
    let original = rig.scene_text();
    let created = group_cubes(&mut rig, "group");
    let group = id_of(&created);
    let grouped = rig.scene_text();
    let pivoted = rig
        .run(
            "scene.group.pivot",
            &[
                ("id", text(&group)),
                ("transform", obj(&[("position", floats(&[1.0, 2.0, 3.0]))])),
            ],
        )
        .unwrap();
    let after_pivot = rig.scene_text();
    let ungrouped = rig
        .run("scene.group.ungroup", &[("id", text(&group))])
        .unwrap();
    let ana = rig.ana.clone();
    rig.undo(&ana, ungrouped.undo.as_deref().unwrap()).unwrap();
    assert_eq!(rig.scene_text(), after_pivot, "undo of ungroup");
    rig.undo(&ana, pivoted.undo.as_deref().unwrap()).unwrap();
    assert_eq!(rig.scene_text(), grouped, "undo of pivot");
    rig.undo(&ana, created.undo.as_deref().unwrap()).unwrap();
    assert_eq!(rig.scene_text(), original, "undo of group");
    let reparented = rig
        .run(
            "scene.entity.reparent",
            &[("id", text("ent_cubea")), ("parent", text("ent_floor1"))],
        )
        .unwrap();
    assert_ne!(rig.scene_text(), original);
    rig.undo(&ana, reparented.undo.as_deref().unwrap()).unwrap();
    assert_eq!(rig.scene_text(), original, "undo of a keep-world reparent");
    let changes = rig
        .run("scene.changes", &[("since", Value::Int(0))])
        .unwrap();
    assert_eq!(
        changes.value.field("count"),
        Some(&Value::Int(8)),
        "four commands and four undos, one record each"
    );
}

/// A tree: a > (b > e), (d > f); c is a root between them in the file.
const TREE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_nodea\", name: \"a\" },
    { id: \"ent_nodeb\", name: \"b\" },
    { id: \"ent_nodec\", name: \"c\" },
    { id: \"ent_noded\", name: \"d\" },
    { id: \"ent_nodee\", name: \"e\" },
    { id: \"ent_nodef\", name: \"f\" },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_nodeb\", to: \"ent_nodea\" },
    { kind: \"parent\", from: \"ent_noded\", to: \"ent_nodea\" },
    { kind: \"parent\", from: \"ent_nodee\", to: \"ent_nodeb\" },
    { kind: \"parent\", from: \"ent_nodef\", to: \"ent_noded\" },
  ],
}
";

#[test]
fn find_under_lists_descendants_in_tree_order() {
    let mut rig = Rig::with_scene(TREE);
    let found = rig
        .run("scene.find", &[("under", text("ent_nodea"))])
        .unwrap();
    assert_eq!(
        crate::scene_rig::texts_of_ids(&found.value),
        ["ent_nodeb", "ent_nodee", "ent_noded", "ent_nodef"],
        "depth first, siblings in file order"
    );
    let leaf = rig
        .run("scene.find", &[("under", text("ent_nodec"))])
        .unwrap();
    assert!(crate::scene_rig::texts_of_ids(&leaf.value).is_empty());
    let named = rig
        .run(
            "scene.find",
            &[("under", text("ent_nodea")), ("name", text("f"))],
        )
        .unwrap();
    assert_eq!(crate::scene_rig::texts_of_ids(&named.value), ["ent_nodef"]);
    let missing = rig.run("scene.find", &[("under", text("ent_nothing"))]);
    assert_eq!(code(&missing), "ATL-PROJECT-0012");
}

/// A scene of `parts` roots with the given position, rotation (x, y, z, w) and scale.
fn parts_scene(parts: &[([f64; 3], [f64; 4], [f64; 3])]) -> String {
    let mut rows = String::new();
    for (k, (p, r, s)) in parts.iter().enumerate() {
        let _ = writeln!(
            rows,
            "    {{ id: \"ent_part{k}x\", name: \"P{k}\", transform: {{ position: [{:?}, {:?}, {:?}], rotation: [{:?}, {:?}, {:?}, {:?}], scale: [{:?}, {:?}, {:?}] }} }},",
            p[0], p[1], p[2], r[0], r[1], r[2], r[3], s[0], s[1], s[2]
        );
    }
    format!("//! atlas scene 1\n{{\n  entities: [\n{rows}  ],\n}}\n")
}

fn part() -> impl Strategy<Value = ([f64; 3], [f64; 4], [f64; 3])> {
    let coordinate = -20_000.0..20_000.0_f64;
    let turn = -1.0..1.0_f64;
    let size = 0.25..4.0_f64;
    (
        [coordinate.clone(), coordinate.clone(), coordinate],
        [turn.clone(), turn.clone(), turn.clone(), 0.2..1.0_f64],
        [size.clone(), size.clone(), size],
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn group_then_ungroup_keeps_every_world_place_and_undo_restores_the_text(
        parts in proptest::collection::vec(part(), 1..5)
    ) {
        let scene = parts_scene(&parts);
        let mut rig = Rig::with_scene(&scene);
        let before = worlds(&scene);
        let all: Vec<String> = (0..parts.len()).map(|k| format!("ent_part{k}x")).collect();
        let list: Vec<&str> = all.iter().map(String::as_str).collect();
        let created = rig.run("scene.group.create", &[("ids", ids(&list))]).unwrap();
        let group = id_of(&created);
        let pivot = position_of(&rig, &group);
        let grouped_text = rig.scene_text();
        let grouped = worlds(&grouped_text);
        for id in &list {
            assert_one_rounding(&before[*id], &grouped[*id], pivot, id);
        }
        let ungrouped = rig.run("scene.group.ungroup", &[("id", text(&group))]).unwrap();
        let after = worlds(&rig.scene_text());
        for id in &list {
            assert_one_rounding(&before[*id], &after[*id], pivot, id);
        }
        let ana = rig.ana.clone();
        rig.undo(&ana, ungrouped.undo.as_deref().unwrap()).unwrap();
        prop_assert_eq!(rig.scene_text(), grouped_text);
        rig.undo(&ana, created.undo.as_deref().unwrap()).unwrap();
        prop_assert_eq!(rig.scene_text(), scene);
    }
}
