//! Tests of loading the example scene.

use atlas_ecs::World;
use atlas_math::Transform;
use atlas_reflect::Value;
use atlas_scene::{
    propagate, FlattenCache, FlattenLimits, LocalTransform, Parent, Prefab, PrefabLibrary,
};

use super::{build, run, world_hash, Look, Spin, HOUSE, TOWN};
use crate::load::Label;

const TICKS: u32 = 120;
/// Entities after loading: the ground and 48 houses of eight (a root and seven pieces).
const ENTITIES: usize = 1 + 48 * 8;
/// Recorded from this example, again for world hash version 6 (EO-2); another change means the
/// loaded world or its stepping changed.
const GOLDEN_AFTER_LOAD: u64 = 0xa394_20e6_0a0e_07e7;
const GOLDEN_AFTER_STEPS: u64 = 0x702e_d8b5_5136_e8de;

#[test]
fn the_house_prefab_has_a_root_and_seven_children_with_parent_relations() {
    let house = Prefab::from_text("house.prefab.atl", HOUSE).unwrap();
    assert_eq!(house.entities.len(), 8);
    assert_eq!(house.entities[0].id.as_str(), "ent_house");
    assert_eq!(house.relations.len(), 7);
    assert!(house
        .relations
        .iter()
        .all(|r| r.kind == "parent" && r.to.len() == 1 && r.to[0].as_str() == "ent_house"));
}

#[test]
fn scene_load_golden_world_hash() {
    let sim = build(TOWN, HOUSE, 1).unwrap();
    assert_eq!(sim.world.len(), ENTITIES);
    assert_eq!(world_hash(&sim.world).unwrap(), GOLDEN_AFTER_LOAD);
    let (count, hash) = run(1, TICKS).unwrap();
    assert_eq!(count, ENTITIES);
    assert_eq!(hash, GOLDEN_AFTER_STEPS);
}

#[test]
fn the_headless_golden_hash_is_identical_at_1_2_4_and_8_threads() {
    let expected = run(1, TICKS).unwrap();
    for threads in [2, 4, 8] {
        assert_eq!(run(threads, TICKS).unwrap(), expected, "{threads} threads");
    }
    let loaded: Vec<u64> = [1, 4, 8]
        .iter()
        .map(|&t| world_hash(&build(TOWN, HOUSE, t).unwrap().world).unwrap())
        .collect();
    assert!(loaded.windows(2).all(|w| w[0] == w[1]));
}

fn number(value: &Value, name: &str) -> f64 {
    match value.field(name) {
        Some(Value::Float(v)) => *v,
        _ => panic!("{name} is not a number"),
    }
}

fn numbers(value: &Value, name: &str) -> Vec<f64> {
    match value.field(name) {
        Some(Value::List(items)) => items
            .iter()
            .map(|item| match item {
                Value::Float(v) => *v,
                _ => panic!("{name} holds a non-number"),
            })
            .collect(),
        _ => panic!("{name} is not a list"),
    }
}

/// The world the example built by hand: the same entities, each part spawned and inserted by
/// hand from the flattened rows, with the parents linked from the relations.
fn hand_built_hash() -> u64 {
    let mut library = PrefabLibrary::new();
    library.insert(
        "house",
        Prefab::from_text("house.prefab.atl", HOUSE).unwrap(),
    );
    let root = Prefab::from_text("town.scene.atl", TOWN).unwrap();
    let mut cache = FlattenCache::new();
    let flat = cache
        .flatten(&root, &library, &FlattenLimits::default())
        .unwrap();
    let mut world = World::new();
    let mut entities = Vec::new();
    for row in &flat.entities {
        let field = |name: &str| row.fields.iter().find(|(n, _)| n == name).map(|(_, v)| v);
        let mut transform = Transform::default();
        if let Some(t) = field("transform") {
            let p = numbers(t, "position");
            if !p.is_empty() {
                transform.translation = atlas_math::Vec3::new(p[0], p[1], p[2]);
            }
        }
        let label = Label {
            id: row.id.as_str().to_owned(),
        };
        let entity = world.spawn((LocalTransform(transform), label)).unwrap();
        if let Some(spin) = field("Spin") {
            world.insert(
                entity,
                Spin {
                    rate: number(spin, "rate"),
                    angle: number(spin, "angle"),
                },
            );
        }
        if let Some(look) = field("Look") {
            world.insert(
                entity,
                Look {
                    r: number(look, "r"),
                    g: number(look, "g"),
                    b: number(look, "b"),
                    sx: number(look, "sx"),
                    sy: number(look, "sy"),
                    sz: number(look, "sz"),
                },
            );
        }
        entities.push(entity);
    }
    for relation in flat.relations.iter().filter(|r| r.kind == "parent") {
        let child = flat
            .entities
            .iter()
            .position(|e| e.id == relation.from)
            .unwrap();
        let parent = flat
            .entities
            .iter()
            .position(|e| e.id == relation.to)
            .unwrap();
        world.insert(entities[child], Parent(entities[parent]));
    }
    propagate(&mut world).unwrap();
    world_hash(&world).unwrap()
}

#[test]
fn registry_load_equals_hand_built_load() {
    let expected = hand_built_hash();
    assert_eq!(expected, GOLDEN_AFTER_LOAD);
    for threads in [1, 4, 8] {
        let sim = build(TOWN, HOUSE, threads).unwrap();
        assert_eq!(
            world_hash(&sim.world).unwrap(),
            expected,
            "{threads} threads"
        );
    }
}
