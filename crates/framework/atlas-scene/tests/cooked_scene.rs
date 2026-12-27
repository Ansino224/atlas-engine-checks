//! The cooked form of a scene (TG-13, T-60): the world it spawns is the world of the text, it is
//! refused for another source and when it is damaged, and its first transform pass writes nothing.
//! Nothing here names a precision, so the same tests run with `atlas-math/precision-f32`.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

#[path = "../benches/scale/flat.rs"]
#[expect(dead_code, reason = "the benchmark uses the rest of the generator")]
mod flat;
#[path = "../benches/load/scene.rs"]
#[expect(dead_code, reason = "the benchmark uses the rest of the generator")]
mod town;

use std::fmt::Write as _;

use atlas_ecs::{Entity, World};
use atlas_math::Real;
use atlas_reflect::{reflect, TypeRegistry, Value};
use atlas_replay::hash_world;
use atlas_scene::{
    cook_scene, flatten, propagate, propagate_if_changed, spawn_flat_registered, Bare, CookedScene,
    Flat, FlattenLimits, Folder, Group, HierarchyCache, LocalTransform, Parent, Prefab,
    PrefabLibrary, Registry, WorldMatrix, COOKED_SCENE_VERSION,
};

const FILE: &str = "main.atl.cooked";
const KEY: [u8; 32] = [7; 32];

#[derive(Clone, Debug, Default, PartialEq)]
struct Body {
    x: f64,
    count: i64,
}
reflect!(Body { x: f64, count: i64 });

#[derive(Clone, Debug, Default, PartialEq)]
struct Tag {
    name: String,
    on: bool,
}
reflect!(Tag {
    name: String,
    on: bool
});

#[derive(Clone, Debug, Default, PartialEq)]
struct Name(String);

fn registry(named: bool) -> Registry {
    let mut r = Registry::new();
    r.register::<Body>().unwrap();
    r.register::<Tag>().unwrap();
    r.register::<Folder>().unwrap();
    r.register::<Group>().unwrap();
    if named {
        r.id_component(|id| Name(id.as_str().to_owned()));
    }
    r
}

fn types() -> TypeRegistry {
    let mut types = TypeRegistry::new();
    types.register_component::<Body>().unwrap();
    types.register_component::<Tag>().unwrap();
    types.register_component::<LocalTransform>().unwrap();
    types
}

fn flat_of(text: &str) -> Flat {
    let scene = Prefab::from_text("main.atl", text).unwrap();
    flatten(&scene, &PrefabLibrary::new(), &FlattenLimits::default()).unwrap()
}

/// A scene of `entities` rows of every kind: with and without a transform, bare ones, folders and
/// groups, registered components, and parents before and after their child.
fn mixed(entities: usize, seed: u64) -> String {
    let mut rng = flat::Rng::new(seed);
    let mut text = String::from("//! atlas prefab 1\n{ entities: [\n");
    for n in 0..entities {
        let _ = write!(text, "{{ id: \"{}\"", flat::id(n));
        let kind = rng.below(10);
        if kind < 6 {
            let mut number = || rng.below(2_000_001) as f64 / 7_000.0 - 140.0;
            let (x, y, z, w) = (number(), number(), number(), number() + 300.0);
            let _ = write!(
                text,
                ", transform: {{ position: [{x:?}, {y:?}, {z:?}], rotation: [{y:?}, {z:?}, {x:?}, {w:?}], scale: [1.5, {w:?}, 0.25] }}"
            );
        }
        match kind {
            7 => text.push_str(", Folder: {}"),
            0 | 8 => text.push_str(", Group: { primary: \"\" }"),
            _ => {}
        }
        if rng.below(3) == 0 {
            let _ = write!(
                text,
                ", Body: {{ x: {:?}, count: {n} }}",
                rng.below(1_000) as f64 / 3.0
            );
        }
        if rng.below(4) == 0 {
            let _ = write!(
                text,
                ", Tag: {{ name: \"tag {}\", on: true }}",
                rng.below(5)
            );
        }
        text.push_str(" },\n");
    }
    text.push_str("], relations: [\n");
    // Every link goes to a lower number of a shuffled order, so there is no cycle and half of
    // the parents come after their child in the table.
    let mut order: Vec<usize> = (0..entities).collect();
    for n in (1..entities).rev() {
        order.swap(n, rng.below(n as u64 + 1) as usize);
    }
    for at in 1..entities {
        if rng.below(3) > 0 {
            let parent = order[rng.below(at as u64) as usize];
            let _ = writeln!(
                text,
                "{{ kind: \"parent\", from: \"{}\", to: \"{}\" }},",
                flat::id(order[at]),
                flat::id(parent)
            );
        }
    }
    text.push_str("] }\n");
    text
}

/// Everything a row of a world holds, bit for bit: what the two ways of loading must agree on.
type Row = (
    Entity,
    Option<String>,
    Option<Vec<u8>>,
    Option<Vec<u8>>,
    Option<Parent>,
    [bool; 3],
);

fn rows(world: &World, entities: &[Entity]) -> Vec<Row> {
    let bits = |v: &[Real]| v.iter().flat_map(|x| x.to_le_bytes()).collect();
    entities
        .iter()
        .map(|&e| {
            (
                e,
                world.get::<Name>(e).map(|n| n.0.clone()),
                world.get::<LocalTransform>(e).map(|l| {
                    let t = &l.0;
                    let mut all = t.translation.to_array().to_vec();
                    all.extend(t.rotation.to_array());
                    all.extend(t.scale.to_array());
                    bits(&all)
                }),
                world
                    .get::<WorldMatrix>(e)
                    .map(|m| bits(&m.0.to_cols_array())),
                world.get::<Parent>(e).copied(),
                [
                    world.contains::<Bare>(e),
                    world.contains::<Folder>(e),
                    world.contains::<Group>(e),
                ],
            )
        })
        .collect()
}

/// The world of `flat` loaded from the table and placed, and the one loaded from its cooked form.
fn both(flat: &Flat, named: bool) -> [(World, Vec<Entity>); 2] {
    let registry = registry(named);
    let mut text = World::new();
    let from_text = spawn_flat_registered(&mut text, flat, &registry).unwrap();
    propagate(&mut text).unwrap();
    let bytes = cook_scene(flat, &[], &KEY).unwrap();
    let scene = CookedScene::open(FILE, &bytes, &KEY).unwrap();
    let mut cooked = World::new();
    let from_cooked = scene.spawn(&mut cooked, &registry).unwrap();
    [(text, from_text), (cooked, from_cooked)]
}

#[test]
fn cooked_scene_spawns_the_same_world_as_text() {
    let mut scenes: Vec<Flat> = (0..24)
        .map(|seed| flat_of(&mixed(1 + 17 * seed as usize, seed)))
        .collect();
    scenes.push(flat_of(&flat::scene_text(3_000, flat::SEED)));
    scenes.push(Flat::default());
    for flat in &scenes {
        for named in [false, true] {
            let [(text, a), (cooked, b)] = both(flat, named);
            assert_eq!(a.len(), flat.entities.len());
            assert_eq!(rows(&text, &a), rows(&cooked, &b));
            assert_eq!(hash_world(&text, &types()), hash_world(&cooked, &types()));
            assert_eq!(text.len(), cooked.len());
        }
    }
}

/// The instances of a prefab are flattened before the cook, so a town of them spawns the same
/// world too; the registry is the one of the load benchmark.
#[test]
fn a_cooked_town_spawns_the_same_world_as_its_prefabs() {
    let flat = town::prepare(40).unwrap();
    let registry = town::registry().unwrap();
    let mut text = World::new();
    spawn_flat_registered(&mut text, &flat, &registry).unwrap();
    let bytes = cook_scene(&flat, &[], &KEY).unwrap();
    let mut cooked = World::new();
    let scene = CookedScene::open(FILE, &bytes, &KEY).unwrap();
    scene.spawn(&mut cooked, &registry).unwrap();
    assert_eq!(
        town::world_hash(&text).unwrap(),
        town::world_hash(&cooked).unwrap()
    );
}

#[test]
fn cooked_scene_is_refused_when_the_source_hash_differs() {
    let bytes = cook_scene(&flat_of(&mixed(20, 1)), &[], &KEY).unwrap();
    for at in [0, 31] {
        let mut other = KEY;
        other[at] ^= 1;
        let error = CookedScene::open(FILE, &bytes, &other).err().unwrap();
        assert_eq!(error.code().to_string(), "ATL-SCENE-0029");
        assert!(error.to_string().contains(FILE), "{error}");
    }
    // A newer version is said as such, not as damage.
    let mut newer = bytes;
    newer[8..12].copy_from_slice(&(COOKED_SCENE_VERSION + 1).to_le_bytes());
    let error = CookedScene::open(FILE, &newer, &KEY).err().unwrap();
    assert_eq!(error.code().to_string(), "ATL-FORMAT-0007");
}

/// Opens, spawns and reads the document of `bytes`: the code of the first refusal.
fn load(bytes: &[u8]) -> Result<usize, String> {
    let registry = registry(true);
    let mut world = World::new();
    let result = CookedScene::open(FILE, bytes, &KEY).and_then(|scene| {
        let spawned = scene.spawn(&mut world, &registry)?.len();
        scene.document(|name| name == "Look")?;
        Ok(spawned)
    });
    if result.is_err() && !world.is_empty() {
        // Only the document, read after the spawn, may refuse with a world made.
        let scene = CookedScene::open(FILE, bytes, &KEY).unwrap();
        assert!(
            scene.document(|name| name == "Look").is_err(),
            "a refusal spawned"
        );
    }
    result.map_err(|e| e.code().to_string())
}

#[test]
fn truncated_cooked_scene_is_a_coded_error() {
    let look = Value::Struct(vec![
        (
            "r".to_owned(),
            Value::List(vec![Value::Null, Value::UInt(4)]),
        ),
        ("s".to_owned(), Value::Str("red".to_owned())),
    ]);
    let mut flat = flat_of(&mixed(12, 5));
    flat.entities[3].fields.push(("Look".to_owned(), look));
    let rest = [("title".to_owned(), Value::Str("a place".to_owned()))];
    let bytes = cook_scene(&flat, &rest, &KEY).unwrap();
    assert_eq!(load(&bytes), Ok(12));
    for length in 0..bytes.len() {
        assert_eq!(
            load(&bytes[..length]),
            Err("ATL-SCENE-0028".to_owned()),
            "{length} bytes"
        );
    }
    let mut longer = bytes.clone();
    longer.push(0);
    assert_eq!(load(&longer), Err("ATL-SCENE-0028".to_owned()));
    // Every byte changed in four ways: read as other data or refused with a code, never a panic
    // and never a reservation the bytes do not cover (a count of 2^32 rows would end the test).
    let known = [
        "ATL-SCENE-0012",
        "ATL-SCENE-0013",
        "ATL-SCENE-0014",
        "ATL-SCENE-0015",
        "ATL-SCENE-0028",
        "ATL-SCENE-0029",
        "ATL-FORMAT-0007",
    ];
    for at in 0..bytes.len() {
        for flip in [0x01, 0x80, 0x7f, 0xff] {
            let mut damaged = bytes.clone();
            damaged[at] ^= flip;
            if let Err(code) = load(&damaged) {
                assert!(known.contains(&code.as_str()), "byte {at}: {code}");
            }
        }
    }
}

#[test]
fn cooked_scene_skips_the_first_propagate() {
    let flat = flat_of(&mixed(300, 9));
    let [(mut text, _), (mut cooked, entities)] = both(&flat, true);
    let before = rows(&cooked, &entities);
    let placed = before.iter().filter(|row| row.2.is_some()).count();
    assert!(placed > 100);
    assert!(before.iter().all(|row| row.2.is_some() == row.3.is_some()));
    cooked.advance_tick();
    let mut cache = HierarchyCache::default();
    let first = propagate_if_changed(&mut cooked, &mut cache)
        .unwrap()
        .unwrap();
    assert_eq!(first.updated, 0, "no matrix is written");
    assert_eq!(first.orphans, propagate(&mut text).unwrap().orphans);
    assert_eq!(rows(&cooked, &entities), before);
    // The matrices were not marked as written either.
    let id = std::any::TypeId::of::<WorldMatrix>();
    let one = before.iter().find(|row| row.3.is_some()).unwrap().0;
    assert_eq!(cooked.changed_tick_id(one, id), Some(0));
    // The cache it leaves places what moves later, as after a full pass.
    for world in [&mut cooked, &mut text] {
        let local = world.get_mut::<LocalTransform>(one).unwrap();
        local.0.translation.x += 2.0;
    }
    let moved = propagate_if_changed(&mut cooked, &mut cache)
        .unwrap()
        .unwrap();
    assert!(moved.updated >= 1 && moved.updated < placed);
    propagate(&mut text).unwrap();
    assert_eq!(rows(&cooked, &entities), rows(&text, &entities));
}

/// The document holds what the registry does not build: the scene's own fields and the rows with
/// a component the run reads itself; nothing of the rest.
#[test]
fn a_cooked_document_has_what_the_registry_leaves() {
    let text = "//! atlas prefab 1\n{ entities: [\n\
        { id: \"ent_first\", transform: { position: [1.0, 2.0, 3.0] } },\n\
        { id: \"ent_second\", Body: { x: 1.0, count: 3 }, Look: { shape: \"box\", r: 0.5, n: -3 } },\n] }\n";
    let rest = vec![("layers".to_owned(), Value::List(vec![Value::Bool(true)]))];
    let bytes = cook_scene(&flat_of(text), &rest, &KEY).unwrap();
    let scene = CookedScene::open(FILE, &bytes, &KEY).unwrap();
    let look = Value::Struct(vec![
        ("shape".to_owned(), Value::Str("box".to_owned())),
        ("r".to_owned(), Value::Float(0.5)),
        ("n".to_owned(), Value::Int(-3)),
    ]);
    let row = Value::Struct(vec![
        ("id".to_owned(), Value::Str("ent_second".to_owned())),
        ("Look".to_owned(), look),
    ]);
    assert_eq!(
        scene.document(|name| name == "Look").unwrap(),
        Value::Struct(vec![
            rest[0].clone(),
            ("entities".to_owned(), Value::List(vec![row])),
        ])
    );
}

/// What the text path refuses is refused by the cook with the same code, before any byte.
#[test]
fn a_scene_the_text_path_refuses_is_not_cooked() {
    for (row, code) in [
        ("transform: { scale: [1.0, 0.0, 1.0] }", "ATL-SCENE-0014"),
        ("transform: { place: [1.0, 0.0, 1.0] }", "ATL-SCENE-0014"),
        ("transform: 3", "ATL-SCENE-0013"),
        (
            "Folder: {}, transform: { position: [1.0, 0.0, 0.0] }",
            "ATL-SCENE-0019",
        ),
    ] {
        let flat = flat_of(&format!(
            "//! atlas prefab 1\n{{ entities: [ {{ id: \"ent_first\", {row} }} ] }}\n"
        ));
        let text = spawn_flat_registered(&mut World::new(), &flat, &registry(false));
        assert_eq!(text.unwrap_err().code().to_string(), code);
        let cooked = cook_scene(&flat, &[], &KEY);
        assert_eq!(cooked.unwrap_err().code().to_string(), code);
    }
    let cycle = flat_of(
        "//! atlas prefab 1\n{ entities: [ { id: \"ent_first\", transform: {} }, \
         { id: \"ent_second\", transform: {} } ], relations: [ \
         { kind: \"parent\", from: \"ent_first\", to: \"ent_second\" }, \
         { kind: \"parent\", from: \"ent_second\", to: \"ent_first\" } ] }\n",
    );
    let error = cook_scene(&cycle, &[], &KEY).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SCENE-0001");
}

/// Where the bytes of the section `index` of a cooked scene start.
fn section(bytes: &[u8], index: usize) -> usize {
    let mut at = 64;
    for _ in 0..index {
        let size = u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        at += 8 + usize::try_from(size).unwrap();
    }
    at + 8
}

/// A matrix that is not the product it should be does no harm: the first pass writes it, and those
/// below it.
#[test]
fn a_wrong_cooked_matrix_is_computed_again() {
    let flat = flat_of(&mixed(120, 4));
    let [(mut text, _), (cooked, entities)] = both(&flat, true);
    drop(cooked);
    let mut bytes = cook_scene(&flat, &[], &KEY).unwrap();
    let matrices = section(&bytes, 6);
    // The place of every matrix, a whole number away.
    for at in (matrices + 12 * size_of::<Real>()..bytes.len()).step_by(16 * size_of::<Real>()) {
        bytes[at + size_of::<Real>() - 1] ^= 0x80;
    }
    let scene = CookedScene::open(FILE, &bytes, &KEY).unwrap();
    let mut cooked = World::new();
    scene.spawn(&mut cooked, &registry(true)).unwrap();
    assert_ne!(rows(&cooked, &entities), rows(&text, &entities));
    let first = propagate_if_changed(&mut cooked, &mut HierarchyCache::default())
        .unwrap()
        .unwrap();
    assert!(first.updated > 0);
    propagate(&mut text).unwrap();
    assert_eq!(rows(&cooked, &entities), rows(&text, &entities));
}

/// A cycle no cook writes is reported by the first pass, as for a scene of text.
#[test]
fn a_cycle_in_a_cooked_scene_is_reported_by_the_first_pass() {
    let text = "//! atlas prefab 1\n{ entities: [\n\
        { id: \"ent_first\", transform: {} },\n\
        { id: \"ent_second\", transform: {} },\n\
        { id: \"ent_third\", transform: {} },\n\
        ], relations: [ { kind: \"parent\", from: \"ent_second\", to: \"ent_first\" } ] }\n";
    let mut bytes = cook_scene(&flat_of(text), &[], &KEY).unwrap();
    let parents = section(&bytes, 2);
    assert_eq!(bytes[parents..parents + 4], u32::MAX.to_le_bytes());
    bytes[parents..parents + 4].copy_from_slice(&1_u32.to_le_bytes());
    let scene = CookedScene::open(FILE, &bytes, &KEY).unwrap();
    let mut world = World::new();
    scene.spawn(&mut world, &registry(true)).unwrap();
    let error = propagate_if_changed(&mut world, &mut HierarchyCache::default())
        .err()
        .unwrap();
    assert_eq!(error.code().to_string(), "ATL-SCENE-0001");
}

/// A value nested deeper than a document may be is refused, not followed down the stack; two rows of
/// one identifier are refused.
#[test]
fn a_deep_value_and_a_repeated_identifier_are_refused() {
    let mut value = Value::Null;
    for _ in 0..70 {
        value = Value::List(vec![value]);
    }
    let mut flat = flat_of(&mixed(3, 2));
    flat.entities[1].fields.push(("Look".to_owned(), value));
    let bytes = cook_scene(&flat, &[], &KEY).unwrap();
    assert_eq!(load(&bytes), Err("ATL-SCENE-0028".to_owned()));
    let mut bytes = cook_scene(&flat_of(&mixed(3, 2)), &[], &KEY).unwrap();
    let ids = section(&bytes, 0) + 3;
    let length = flat.entities[0].id.as_str().len();
    bytes.copy_within(ids..ids + length, ids + length);
    assert_eq!(load(&bytes), Err("ATL-SCENE-0028".to_owned()));
}

/// Rows out of order and a transform that is not a number are refused when the scene is opened.
#[test]
fn rows_out_of_order_and_a_transform_that_is_not_finite_are_refused() {
    let text = "//! atlas prefab 1\n{ entities: [\n\
        { id: \"ent_first\", transform: {} },\n\
        { id: \"ent_second\", transform: {} },\n] }\n";
    let bytes = cook_scene(&flat_of(text), &[], &KEY).unwrap();
    assert!(CookedScene::open(FILE, &bytes, &KEY).is_ok());
    // The transforms: how many, the row of each, then ten numbers of each.
    let count = section(&bytes, 1);
    let (rows, numbers) = (count + 4, count + 12);
    let mut swapped = bytes.clone();
    swapped[rows..rows + 4].copy_from_slice(&1_u32.to_le_bytes());
    swapped[rows + 4..rows + 8].copy_from_slice(&0_u32.to_le_bytes());
    let mut not_finite = bytes;
    not_finite[numbers..numbers + 8].copy_from_slice(&f64::NAN.to_le_bytes());
    for (damaged, reason) in [(swapped, "in order"), (not_finite, "is not finite")] {
        let error = CookedScene::open(FILE, &damaged, &KEY).err().unwrap();
        assert_eq!(error.code().to_string(), "ATL-SCENE-0028", "{error}");
        assert!(error.to_string().contains(reason), "{error}");
    }
}

/// A new parent that closes a cycle is reported though every matrix still is the product it was.
#[test]
fn a_cycle_of_identities_made_by_a_new_parent_is_reported() {
    let mut world = World::new();
    let top = world.spawn((LocalTransform::default(),)).unwrap();
    let below = world
        .spawn((LocalTransform::default(), Parent(top)))
        .unwrap();
    let mut cache = HierarchyCache::default();
    propagate_if_changed(&mut world, &mut cache).unwrap();
    world.advance_tick();
    world.insert(top, Parent(below));
    let error = propagate_if_changed(&mut world, &mut cache).err().unwrap();
    assert_eq!(error.code().to_string(), "ATL-SCENE-0001");
}
