//! Placement by kind, Organise by Kind and sibling order (HO-2,
//! [design](../../../../docs/design/studio/hierarchy-organisation.md) sections 3.3, 3.4 and 7):
//! `scene.entity.create { place }`, `scene.organise` and `scene.entity.reparent { index }`. World
//! matrices are read by loading the text with `atlas-scene`, the way a run reads it, so the
//! oracle is not the code under test.

use std::collections::BTreeMap;

use atlas_ecs::World;
use atlas_format::{parse, Limits};
use atlas_math::Mat4;
use atlas_reflect::Value;
use atlas_scene::{
    flatten, propagate, spawn_flat_registered, FlattenLimits, Folder, Group, Prefab, PrefabLibrary,
    Registry, WorldMatrix,
};

use crate::scene_group_tests::{id_of, parent_of, row_field};
use crate::scene_rig::{code, obj, text, Rig, SCENE_PATH};
use crate::section_problems;

/// A scene with a Lighting section, a plain folder with a child, and loose roots of each kind.
const SECTIONED: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_lighting\", name: \"Lighting\", Folder: { place: [\"light\", \"environment\"] } },
    { id: \"ent_floor1\", name: \"Floor\", transform: { position: [0.0, -0.5, 0.0] }, Look: { r: 0.5 } },
  ],
}
";

/// Loose roots of every default section, a root Group, a plain Folder with a child, and a lamp
/// under the floor.
const FLAT: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_floor1\", name: \"Floor\", transform: { position: [10000.1, -0.5, -10000.7], rotation: [0.0, 0.3826834323650898, 0.0, 0.9238795325112867], scale: [2.0, 0.5, 1.25] }, Look: { r: 0.5 } },
    { id: \"ent_lampx\", name: \"Lamp\", transform: { position: [1.0, 2.0, 3.0] }, PointLight: { range: 4.0 } },
    { id: \"ent_sunxx\", name: \"Sun\", transform: { rotation: [0.1, 0.2, 0.3, 0.9] }, DirectionalLight: { lux: 3.0 } },
    { id: \"ent_viewx\", name: \"View\", transform: { position: [0.0, 3.0, 6.0] }, Camera: { fov_y: 60.0 } },
    { id: \"ent_hudxx\", name: \"HUD\", UiScreen: { layout: \"hud.atl\" } },
    { id: \"ent_shelf\", name: \"Shelf\", Folder: {}, ScriptNote: { text: \"a script kind on a folder\" } },
    { id: \"ent_bookx\", name: \"Book\", transform: { position: [-3.0, 1.0, 0.25] } },
    { id: \"ent_crate\", name: \"Crate\", transform: { position: [7.0, 0.0, -2.0] }, Group: {} },
    { id: \"ent_humxx\", name: \"Hum\", transform: { position: [-1.0, 0.0, 9.0] }, SoundSource: { clip: \"hum.wav\" } },
    { id: \"ent_skyxx\", name: \"Sky\", Environment: { ambient: 0.4 } },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_lampx\", to: \"ent_floor1\" },
    { kind: \"parent\", from: \"ent_bookx\", to: \"ent_shelf\" },
  ],
}
";

/// A tree: a > (b, d); c is a root.
const TREE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_nodea\", name: \"a\" },
    { id: \"ent_nodeb\", name: \"b\" },
    { id: \"ent_nodec\", name: \"c\" },
    { id: \"ent_noded\", name: \"d\" },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_nodeb\", to: \"ent_nodea\" },
    { kind: \"parent\", from: \"ent_noded\", to: \"ent_nodea\" },
  ],
}
";

fn light() -> Value {
    obj(&[("PointLight", obj(&[("range", Value::Float(2.0))]))])
}

/// The world matrix of every entity, by id, as a run computes it from the text; every field but
/// the transform, `Folder` and `Group` is left out (the registry spawns only those).
fn worlds(scene: &str) -> BTreeMap<String, Mat4> {
    let document = parse(SCENE_PATH, scene, &Limits::project()).unwrap();
    let mut value = document.value;
    if let Value::Struct(fields) = &mut value {
        for (name, field) in fields.iter_mut() {
            if let (true, Value::List(rows)) = (name == "entities", field) {
                for row in rows {
                    if let Value::Struct(f) = row {
                        f.retain(|(k, _)| {
                            ["id", "transform", "Folder", "Group"].contains(&k.as_str())
                        });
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

/// Every matrix equal bit for bit, but for the sign of a zero: the hierarchy pass multiplies a
/// child by its Folder's identity, and `-0.0 + 0.0` is `+0.0` (the same place).
fn assert_same_bits(before: &BTreeMap<String, Mat4>, after: &BTreeMap<String, Mat4>) {
    for (id, matrix) in before {
        let moved = after.get(id).unwrap_or_else(|| panic!("{id} is gone"));
        let bits = |m: &Mat4| {
            m.to_cols_array().map(|v| {
                if v.to_bits() << 1 == 0 {
                    0
                } else {
                    v.to_bits()
                }
            })
        };
        assert_eq!(bits(matrix), bits(moved), "{id}");
    }
}

/// The root ids of the open scene, in file order.
fn roots(rig: &Rig) -> Vec<String> {
    let doc = rig.session().scene(SCENE_PATH).unwrap();
    doc.entities()
        .iter()
        .filter(|e| e.parent.is_none())
        .map(|e| e.id.clone())
        .collect()
}

/// The children of `parent` (the roots for `None`), in the sibling order.
fn children(rig: &Rig, parent: Option<&str>) -> Vec<String> {
    let doc = rig.session().scene(SCENE_PATH).unwrap();
    doc.entities()
        .iter()
        .filter(|e| e.parent.as_deref() == parent)
        .map(|e| e.id.clone())
        .collect()
}

/// The root folder of the open scene named `name`.
fn folder_named(rig: &Rig, name: &str) -> String {
    let doc = rig.session().scene(SCENE_PATH).unwrap();
    doc.entities()
        .iter()
        .find(|e| e.parent.is_none() && e.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no root named {name}"))
        .id
        .clone()
}

fn place_of(rig: &Rig, id: &str) -> Vec<String> {
    let folder = row_field(rig, id, "Folder").unwrap_or_else(|| panic!("{id} is no folder"));
    match folder.field("place") {
        Some(Value::List(items)) => items
            .iter()
            .map(|i| match i {
                Value::Str(s) => s.clone(),
                other => panic!("{other:?}"),
            })
            .collect(),
        other => panic!("no place: {other:?}"),
    }
}

#[test]
fn create_existing_places_into_the_section() {
    let mut rig = Rig::with_scene(SECTIONED);
    let made = rig
        .run(
            "scene.entity.create",
            &[("name", text("Lamp")), ("fields", light())],
        )
        .unwrap();
    let lamp = id_of(&made);
    assert_eq!(parent_of(&rig, &lamp).as_deref(), Some("ent_lighting"));
    assert_eq!(made.value.field("section"), None, "no section was made");
    // A drawn entity has no section here, so it stays at the root.
    let cube = rig
        .run(
            "scene.entity.create",
            &[
                ("name", text("Cube")),
                ("fields", obj(&[("Look", obj(&[("r", Value::Float(1.0))]))])),
                ("place", text("existing")),
            ],
        )
        .unwrap();
    assert_eq!(parent_of(&rig, &id_of(&cube)), None);
    // `none` puts even a light at the root.
    let loose = rig
        .run(
            "scene.entity.create",
            &[
                ("name", text("Loose")),
                ("fields", light()),
                ("place", text("none")),
            ],
        )
        .unwrap();
    assert_eq!(parent_of(&rig, &id_of(&loose)), None);
}

#[test]
fn create_existing_without_a_section_stays_at_the_root() {
    let mut rig = Rig::new();
    let before = rig.session().scene(SCENE_PATH).unwrap().entities().len();
    let made = rig
        .run(
            "scene.entity.create",
            &[("name", text("Lamp")), ("fields", light())],
        )
        .unwrap();
    assert_eq!(parent_of(&rig, &id_of(&made)), None);
    let after = rig.session().scene(SCENE_PATH).unwrap().entities().len();
    assert_eq!(after, before + 1, "no folder was made");
}

#[test]
fn create_create_makes_the_missing_section_in_one_undo_step() {
    let mut rig = Rig::new();
    let original = rig.scene_text();
    let made = rig
        .run(
            "scene.entity.create",
            &[
                ("name", text("Lamp")),
                ("fields", light()),
                ("place", text("create")),
            ],
        )
        .unwrap();
    let lamp = id_of(&made);
    let Some(Value::Str(section)) = made.value.field("section").cloned() else {
        panic!("no section in {:?}", made.value)
    };
    assert_eq!(parent_of(&rig, &lamp).as_deref(), Some(section.as_str()));
    assert_eq!(parent_of(&rig, &section), None, "a section is a root");
    assert_eq!(place_of(&rig, &section), ["light", "environment"]);
    assert_eq!(folder_named(&rig, "Lighting"), section);
    // The section is the last root: after the floor, before nothing.
    assert_eq!(roots(&rig).last(), Some(&section));
    // A second light goes into the same section without a new one.
    let count = rig.session().scene(SCENE_PATH).unwrap().entities().len();
    let second = rig
        .run(
            "scene.entity.create",
            &[
                ("name", text("Lamp 2")),
                ("fields", light()),
                ("place", text("create")),
            ],
        )
        .unwrap();
    assert_eq!(second.value.field("section"), None);
    assert_eq!(
        parent_of(&rig, &id_of(&second)).as_deref(),
        Some(section.as_str())
    );
    let after = rig.session().scene(SCENE_PATH).unwrap().entities().len();
    assert_eq!(after, count + 1);
    let ana = rig.ana.clone();
    rig.undo(&ana, second.undo.as_deref().unwrap()).unwrap();
    rig.undo(&ana, made.undo.as_deref().unwrap()).unwrap();
    assert_eq!(rig.scene_text(), original, "one undo step removes both");
    // The name a host gives (the person's language) is the section's name.
    let named = rig
        .run(
            "scene.entity.create",
            &[
                ("name", text("View")),
                ("fields", obj(&[("Camera", obj(&[]))])),
                ("place", text("create")),
                ("names", obj(&[("cameras", text("Kameras"))])),
            ],
        )
        .unwrap();
    assert_eq!(
        parent_of(&rig, &id_of(&named)),
        Some(folder_named(&rig, "Kameras"))
    );
    assert_eq!(place_of(&rig, &folder_named(&rig, "Kameras")), ["camera"]);
}

#[test]
fn create_place_is_refused_when_not_a_word_it_knows() {
    let mut rig = Rig::new();
    let original = rig.scene_text();
    let bad = rig.run(
        "scene.entity.create",
        &[("name", text("Lamp")), ("place", text("everywhere"))],
    );
    assert_eq!(code(&bad), "ATL-PROJECT-0014");
    let bad_name = rig.run(
        "scene.entity.create",
        &[
            ("name", text("Lamp")),
            ("fields", light()),
            ("place", text("create")),
            ("names", obj(&[("lighting", text(""))])),
        ],
    );
    assert_eq!(code(&bad_name), "ATL-PROJECT-0014");
    let bad_key = rig.run(
        "scene.organise",
        &[("names", obj(&[("lights", text("Lights"))]))],
    );
    assert_eq!(code(&bad_key), "ATL-PROJECT-0014");
    assert_eq!(rig.scene_text(), original);
}

#[test]
fn explicit_parent_wins_over_place() {
    let mut rig = Rig::with_scene(SECTIONED);
    let original_len = rig.session().scene(SCENE_PATH).unwrap().entities().len();
    for place in ["existing", "create"] {
        let made = rig
            .run(
                "scene.entity.create",
                &[
                    ("name", text("Lamp")),
                    ("fields", light()),
                    ("parent", text("ent_floor1")),
                    ("place", text(place)),
                ],
            )
            .unwrap();
        assert_eq!(
            parent_of(&rig, &id_of(&made)).as_deref(),
            Some("ent_floor1")
        );
        assert_eq!(made.value.field("section"), None);
    }
    let len = rig.session().scene(SCENE_PATH).unwrap().entities().len();
    assert_eq!(len, original_len + 2, "no section was made");
}

#[test]
fn organise_moves_root_entities_by_kind() {
    let mut rig = Rig::with_scene(FLAT);
    let done = rig.run("scene.organise", &[]).unwrap();
    let world = folder_named(&rig, "World");
    let lighting = folder_named(&rig, "Lighting");
    let cameras = folder_named(&rig, "Cameras");
    let interface = folder_named(&rig, "Interface");
    let audio = folder_named(&rig, "Audio");
    // The sections in the order of the table, after the folder a person made.
    assert_eq!(
        roots(&rig),
        ["ent_shelf", &world, &lighting, &cameras, &interface, &audio]
    );
    assert_eq!(
        place_of(&rig, &world),
        [
            "character",
            "drawn",
            "physics",
            "effect",
            "script",
            "group",
            "empty"
        ]
    );
    assert_eq!(place_of(&rig, &lighting), ["light", "environment"]);
    assert_eq!(place_of(&rig, &cameras), ["camera"]);
    assert_eq!(place_of(&rig, &interface), ["interface"]);
    assert_eq!(place_of(&rig, &audio), ["audio"]);
    // Order inside a section is the scene order it had.
    assert_eq!(children(&rig, Some(&world)), ["ent_floor1", "ent_crate"]);
    assert_eq!(children(&rig, Some(&lighting)), ["ent_sunxx", "ent_skyxx"]);
    assert_eq!(children(&rig, Some(&cameras)), ["ent_viewx"]);
    assert_eq!(children(&rig, Some(&interface)), ["ent_hudxx"]);
    assert_eq!(children(&rig, Some(&audio)), ["ent_humxx"]);
    let Some(Value::List(moved)) = done.value.field("moved") else {
        panic!("no moved in {:?}", done.value)
    };
    assert_eq!(moved.len(), 7);
    let Some(Value::List(sections)) = done.value.field("sections") else {
        panic!("no sections in {:?}", done.value)
    };
    assert_eq!(sections.len(), 5);
    // A second run finds nothing to move and changes nothing.
    let text = rig.scene_text();
    let again = rig.run("scene.organise", &[]).unwrap();
    assert_eq!(rig.scene_text(), text);
    assert_eq!(again.value.field("moved"), Some(&Value::List(Vec::new())));
}

#[test]
fn organise_uses_existing_sections_and_makes_only_the_missing() {
    let mut rig = Rig::with_scene(SECTIONED);
    rig.create("Loose");
    rig.run("scene.organise", &[]).unwrap();
    let world = folder_named(&rig, "World");
    assert_eq!(roots(&rig), ["ent_lighting", &world]);
    assert_eq!(children(&rig, Some("ent_lighting")), Vec::<String>::new());
    assert_eq!(children(&rig, Some(&world)).len(), 2);
}

#[test]
fn organise_keeps_world_matrices_bit_for_bit() {
    let mut rig = Rig::with_scene(FLAT);
    let before = worlds(&rig.scene_text());
    rig.run("scene.organise", &[]).unwrap();
    assert_same_bits(&before, &worlds(&rig.scene_text()));
    // The same on the feature lab, the design's proof: made flat again, without its sections and
    // their relations (HO-8 organised it), and then as it is, where nothing is left to move.
    let lab_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../samples/feature-lab/scenes/lab.atl"
    );
    let lab = std::fs::read_to_string(lab_path).unwrap();
    let flat: String = lab
        .lines()
        .filter(|l| !l.contains("Folder: {"))
        .filter(|l| !l.contains("kind: \"parent\"") || l.contains("ent_mannequin1"))
        .flat_map(|l| [l, "\n"])
        .collect();
    let mut rig = Rig::with_scene(&flat);
    let before_roots = roots(&rig).len();
    let before = worlds(&rig.scene_text());
    let original = rig.scene_text();
    let done = rig.run("scene.organise", &[]).unwrap();
    assert_same_bits(&before, &worlds(&rig.scene_text()));
    let after = roots(&rig);
    assert!(before_roots > 40, "{before_roots} roots before");
    let world = folder_named(&rig, "World");
    let lighting = folder_named(&rig, "Lighting");
    let cameras = folder_named(&rig, "Cameras");
    let interface = folder_named(&rig, "Interface");
    assert_eq!(
        after,
        [
            world.clone(),
            lighting.clone(),
            cameras.clone(),
            interface.clone()
        ]
    );
    assert_eq!(children(&rig, Some(&lighting)), ["ent_environment1"]);
    assert_eq!(children(&rig, Some(&cameras)), ["ent_camera1"]);
    assert_eq!(parent_of(&rig, "ent_player1"), Some(world.clone()));
    assert_eq!(
        parent_of(&rig, "ent_mannequin1").as_deref(),
        Some("ent_player1")
    );
    let placed: usize = after.iter().map(|s| children(&rig, Some(s)).len()).sum();
    assert_eq!(placed, before_roots, "every root went to a section");
    let ana = rig.ana.clone();
    rig.undo(&ana, done.undo.as_deref().unwrap()).unwrap();
    assert_eq!(rig.scene_text(), original);
    let mut rig = Rig::with_scene(&lab);
    let done = rig.run("scene.organise", &[]).unwrap();
    assert_eq!(done.value.field("moved"), Some(&Value::List(Vec::new())));
    assert_eq!(rig.scene_text(), lab);
}

#[test]
fn organise_leaves_folders_and_children_in_place() {
    let mut rig = Rig::with_scene(FLAT);
    rig.run("scene.organise", &[]).unwrap();
    assert_eq!(
        parent_of(&rig, "ent_shelf"),
        None,
        "a person's folder stays"
    );
    assert_eq!(parent_of(&rig, "ent_bookx").as_deref(), Some("ent_shelf"));
    assert_eq!(parent_of(&rig, "ent_lampx").as_deref(), Some("ent_floor1"));
    assert!(
        row_field(&rig, "ent_shelf", "Folder")
            .unwrap()
            .field("place")
            .is_none(),
        "no place is written on a person's folder"
    );
    // The book and the lamp keep their transform text.
    for (id, line) in [
        ("ent_bookx", "position: [-3.0, 1.0, 0.25]"),
        ("ent_lampx", "position: [1.0, 2.0, 3.0]"),
    ] {
        assert!(rig.scene_text().contains(line), "{id}");
    }
}

#[test]
fn organise_undo_restores_the_text() {
    let mut rig = Rig::with_scene(FLAT);
    let original = rig.scene_text();
    let hash = rig.session().scene(SCENE_PATH).unwrap().content_hash();
    let done = rig.run("scene.organise", &[]).unwrap();
    assert_ne!(rig.scene_text(), original);
    let ana = rig.ana.clone();
    rig.undo(&ana, done.undo.as_deref().unwrap()).unwrap();
    assert_eq!(rig.scene_text(), original);
    assert_eq!(
        rig.session().scene(SCENE_PATH).unwrap().content_hash(),
        hash
    );
}

#[test]
fn reparent_index_places_among_siblings() {
    let mut rig = Rig::with_scene(TREE);
    let original = rig.scene_text();
    let a = Some("ent_nodea");
    // c goes under a, first.
    let first = rig
        .run(
            "scene.entity.reparent",
            &[
                ("id", text("ent_nodec")),
                ("parent", text("ent_nodea")),
                ("index", Value::Int(0)),
            ],
        )
        .unwrap();
    assert_eq!(children(&rig, a), ["ent_nodec", "ent_nodeb", "ent_noded"]);
    // d moves among its own siblings, to the middle.
    rig.run(
        "scene.entity.reparent",
        &[
            ("id", text("ent_noded")),
            ("parent", text("ent_nodea")),
            ("index", Value::Int(1)),
        ],
    )
    .unwrap();
    assert_eq!(children(&rig, a), ["ent_nodec", "ent_noded", "ent_nodeb"]);
    // c goes last: the index of the end is the count of the other siblings.
    rig.run(
        "scene.entity.reparent",
        &[
            ("id", text("ent_nodec")),
            ("parent", text("ent_nodea")),
            ("index", Value::Int(2)),
        ],
    )
    .unwrap();
    assert_eq!(children(&rig, a), ["ent_noded", "ent_nodeb", "ent_nodec"]);
    // Back to the root, before a.
    rig.run(
        "scene.entity.reparent",
        &[("id", text("ent_nodeb")), ("index", Value::UInt(0))],
    )
    .unwrap();
    assert_eq!(children(&rig, None), ["ent_nodeb", "ent_nodea"]);
    assert_eq!(children(&rig, a), ["ent_noded", "ent_nodec"]);
    // A place it already has changes nothing in the order.
    let text_now = rig.scene_text();
    rig.run(
        "scene.entity.reparent",
        &[("id", text("ent_nodeb")), ("index", Value::Int(0))],
    )
    .unwrap();
    assert_eq!(rig.scene_text(), text_now);
    // Undo of the first step brings c back as it was.
    let ana = rig.ana.clone();
    let mut fresh = Rig::with_scene(TREE);
    let once = fresh
        .run(
            "scene.entity.reparent",
            &[
                ("id", text("ent_nodec")),
                ("parent", text("ent_nodea")),
                ("index", Value::Int(0)),
            ],
        )
        .unwrap();
    fresh.undo(&ana, once.undo.as_deref().unwrap()).unwrap();
    assert_eq!(fresh.scene_text(), original);
    assert!(first.undo.is_some());
}

#[test]
fn reparent_index_out_of_range_is_refused() {
    let mut rig = Rig::with_scene(TREE);
    let original = rig.scene_text();
    // a has two children, so c may go at 0, 1 or 2.
    let past = rig.run(
        "scene.entity.reparent",
        &[
            ("id", text("ent_nodec")),
            ("parent", text("ent_nodea")),
            ("index", Value::Int(3)),
        ],
    );
    assert_eq!(code(&past), "ATL-PROJECT-0044");
    // b's own place does not count: under a it has one other sibling, so 2 is past the end.
    let own = rig.run(
        "scene.entity.reparent",
        &[
            ("id", text("ent_nodeb")),
            ("parent", text("ent_nodea")),
            ("index", Value::Int(2)),
        ],
    );
    assert_eq!(code(&own), "ATL-PROJECT-0044");
    let negative = rig.run(
        "scene.entity.reparent",
        &[("id", text("ent_nodec")), ("index", Value::Int(-1))],
    );
    assert_eq!(code(&negative), "ATL-PROJECT-0014");
    assert_eq!(rig.scene_text(), original);
}

#[test]
fn two_folders_placing_one_kind_are_reported() {
    const TWICE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_lightsa\", name: \"Lights A\", Folder: { place: [\"light\"] } },
    { id: \"ent_lightsb\", name: \"Lights B\", Folder: { place: [\"camera\", \"light\"] } },
    { id: \"ent_inner\", name: \"Inner\", Folder: { place: [\"light\"] } },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_inner\", to: \"ent_lightsb\" },
  ],
}
";
    let mut rig = Rig::with_scene(TWICE);
    let doc = rig.session().scene(SCENE_PATH).unwrap();
    let problems = section_problems(doc);
    assert_eq!(problems.len(), 1, "{problems:?}");
    let problem = &problems[0];
    assert_eq!(problem.code().to_string(), "ATL-PROJECT-0045");
    let message = problem.to_string();
    for part in ["`light`", "ent_lightsa", "ent_lightsb"] {
        assert!(message.contains(part), "{message}");
    }
    // The first in tree order wins.
    let made = rig
        .run(
            "scene.entity.create",
            &[("name", text("Lamp")), ("fields", light())],
        )
        .unwrap();
    assert_eq!(
        parent_of(&rig, &id_of(&made)).as_deref(),
        Some("ent_lightsa")
    );
    // A scene without sections, or with one per kind, has none.
    let rig = Rig::with_scene(FLAT);
    assert!(section_problems(rig.session().scene(SCENE_PATH).unwrap()).is_empty());
}
