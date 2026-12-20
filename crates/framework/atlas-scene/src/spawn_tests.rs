//! Tests of spawning a flattened scene into a world.

use atlas_core::Result;
use atlas_ecs::{Entity, World};
use atlas_format::StableId;
use atlas_reflect::{reflect, TypeRegistry, Value};
use atlas_replay::{check_hash_registry, hash_world};
use proptest::prelude::*;

use crate::{
    flatten, spawn_flat, Entity as Authored, Flat, FlatEntity, FlattenLimits, Instance, Override,
    OverrideOp, Prefab, PrefabLibrary,
};

#[derive(Clone, Debug, Default, PartialEq)]
struct Node {
    x: f64,
    tag: String,
}
reflect!(Node {
    x: f64,
    tag: String
});

#[expect(
    clippy::unnecessary_wraps,
    reason = "the shape of the builder spawn_flat takes"
)]
fn node(entity: &FlatEntity) -> Result<(Node,)> {
    let x = match entity.fields.iter().find(|(name, _)| name == "x") {
        Some((_, Value::Float(x))) => *x,
        _ => 0.0,
    };
    Ok((Node {
        x,
        tag: entity.id.as_str().to_owned(),
    },))
}

fn hash(world: &World) -> u64 {
    let mut registry = TypeRegistry::new();
    registry.register_component::<Node>().unwrap();
    check_hash_registry(&registry).unwrap();
    hash_world(world, &registry)
}

fn id(text: &str) -> StableId {
    StableId::parse(text).unwrap()
}

/// A chain of prefabs: level `n` holds some entities and some instances of level `n - 1`, each
/// instance overriding the first entity of its prefab. The last level is the scene.
fn tree(levels: &[(usize, usize, f64)]) -> (Prefab, PrefabLibrary) {
    let mut library = PrefabLibrary::new();
    let mut last = Prefab::default();
    for (level, &(entities, instances, bump)) in levels.iter().enumerate() {
        let mut prefab = Prefab {
            entities: (0..entities.max(1))
                .map(|n| Authored {
                    id: id(&format!("ent_l{level}n{n:03}")),
                    fields: vec![("x".to_owned(), Value::Float(bump + n as f64))],
                })
                .collect(),
            ..Prefab::default()
        };
        if level > 0 {
            for n in 0..instances {
                prefab.instances.push(Instance {
                    id: id(&format!("ins_l{level}i{n:03}")),
                    prefab: format!("p{}", level - 1),
                    overrides: vec![Override {
                        target: vec![id(&format!("ent_l{}n000", level - 1))],
                        path: vec!["x".to_owned()],
                        op: OverrideOp::Set(Value::Float(bump * n as f64)),
                    }],
                });
            }
        }
        library.insert(&format!("p{level}"), prefab.clone());
        last = prefab;
    }
    (last, library)
}

fn sequential(flat: &Flat) -> (World, Vec<Entity>) {
    let mut world = World::new();
    let ids = flat
        .entities
        .iter()
        .map(|e| world.spawn(node(e).unwrap()).unwrap())
        .collect();
    (world, ids)
}

#[test]
fn batched_spawn_equals_one_by_one_spawn_world_hash() {
    let (root, library) = tree(&[(3, 0, 1.0), (2, 4, 2.0), (2, 3, 0.5)]);
    let flat = flatten(&root, &library, &FlattenLimits::default()).unwrap();
    assert!(flat.entities.len() > 20);
    let (expected, expected_ids) = sequential(&flat);
    let mut batched = World::new();
    let ids = spawn_flat(&mut batched, &flat, node).unwrap();
    assert_eq!(ids, expected_ids);
    assert_eq!(hash(&batched), hash(&expected));
    assert_eq!(batched.len(), flat.entities.len());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn random_scene_trees_batched_spawn_hash_equals_sequential(
        levels in proptest::collection::vec((1_usize..5, 0_usize..4, 0.0_f64..100.0), 1..4)
    ) {
        let (root, library) = tree(&levels);
        let flat = flatten(&root, &library, &FlattenLimits::default()).unwrap();
        let (expected, expected_ids) = sequential(&flat);
        let mut batched = World::new();
        let ids = spawn_flat(&mut batched, &flat, node).unwrap();
        prop_assert_eq!(ids, expected_ids);
        prop_assert_eq!(hash(&batched), hash(&expected));
    }
}

#[test]
fn spawning_into_a_world_with_dead_slots_matches_sequential() {
    let (root, library) = tree(&[(5, 0, 1.0), (3, 2, 1.0)]);
    let flat = flatten(&root, &library, &FlattenLimits::default()).unwrap();
    let prepare = || {
        let mut world = World::new();
        let ids: Vec<_> = (0..6)
            .map(|_| world.spawn((Node::default(),)).unwrap())
            .collect();
        for dead in [ids[1], ids[4]] {
            assert!(world.despawn(dead));
        }
        world
    };
    let mut expected = prepare();
    for e in &flat.entities {
        expected.spawn(node(e).unwrap()).unwrap();
    }
    let mut batched = prepare();
    spawn_flat(&mut batched, &flat, node).unwrap();
    assert_eq!(hash(&batched), hash(&expected));
}

#[test]
fn a_failing_builder_spawns_nothing() {
    let (root, library) = tree(&[(3, 0, 1.0)]);
    let flat = flatten(&root, &library, &FlattenLimits::default()).unwrap();
    let mut world = World::new();
    let mut seen = 0;
    let result = spawn_flat(&mut world, &flat, |e| {
        seen += 1;
        if seen == 2 {
            Err(atlas_core::AtlasError::InvalidArgument("no".into()))
        } else {
            node(e)
        }
    });
    assert!(result.is_err());
    assert!(world.is_empty());
}

#[test]
fn a_spawned_copy_derives_its_ids_relations_and_refs_from_its_key() {
    let flat = Flat {
        entities: vec![
            FlatEntity {
                id: id("ent_stand"),
                origin: Vec::new(),
                fields: vec![("x".to_owned(), Value::Float(1.0))],
            },
            FlatEntity {
                id: id("lit_globe"),
                origin: Vec::new(),
                fields: vec![(
                    "follow".to_owned(),
                    Value::Struct(vec![("ref".to_owned(), Value::Str("ent_stand".to_owned()))]),
                )],
            },
        ],
        relations: vec![crate::FlatRelation {
            from: id("lit_globe"),
            kind: "parent".to_owned(),
            to: id("ent_stand"),
        }],
        dropped_relations: Vec::new(),
    };
    let copy = crate::spawn_copy(&flat, "lamp/7").unwrap();
    let derived = |text: &str| {
        StableId::derive(id(text).prefix(), format!("lamp/7/{text}").as_bytes()).unwrap()
    };
    let stand = derived("ent_stand");
    let globe = derived("lit_globe");
    assert_eq!(copy.entities[0].id, stand);
    assert_eq!(copy.entities[1].id, globe);
    assert!(globe.as_str().starts_with("lit_"), "the prefix stays");
    assert_eq!(copy.entities[0].fields, flat.entities[0].fields);
    assert_eq!(
        copy.entities[1].fields[0].1,
        Value::Struct(vec![(
            "ref".to_owned(),
            Value::Str(stand.as_str().to_owned())
        )]),
        "a ref inside the copy names the copy"
    );
    assert_eq!(copy.relations.len(), 1);
    assert_eq!(
        (&copy.relations[0].from, &copy.relations[0].to),
        (&globe, &stand)
    );
    let other = crate::spawn_copy(&flat, "lamp/8").unwrap();
    assert_ne!(other.entities[0].id, stand, "another key, other ids");
    assert_eq!(
        crate::spawn_copy(&flat, "lamp/7").unwrap(),
        copy,
        "the same key, the same ids"
    );
}
