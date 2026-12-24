//! Tests of the world capture: the restored world has the same entities, the same persisted
//! components and the same hash; derived components are left out; entity references follow
//! their entities; damaged world data is a coded error.

use atlas_ecs::{Entity, World};
use atlas_reflect::{reflect, TypeRegistry};
use atlas_replay::hash_world;

use crate::world::{capture_world, restore_world, EntityRef};

#[derive(Clone, Debug, Default, PartialEq)]
struct Health {
    value: f64,
    name: String,
}
reflect!(Health: Persisted {
    value: f64,
    name: String
});

#[derive(Clone, Debug, Default, PartialEq)]
struct Score {
    points: u32,
}
reflect!(Score { points: u32 });

#[derive(Clone, Debug, Default, PartialEq)]
struct Cache {
    hits: u32,
}
reflect!(Cache: Derived { hits: u32 });

/// A reference to another entity, saved through an [`EntityRef`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Follows(Entity);

fn registry() -> TypeRegistry {
    let mut r = TypeRegistry::new();
    r.register_component::<Health>().unwrap();
    r.register_component::<Score>().unwrap();
    r.register_component::<Cache>().unwrap();
    r
}

fn refs() -> Vec<EntityRef> {
    vec![EntityRef::new::<Follows>("Follows", |f| f.0, Follows)]
}

/// A world with despawned slots (so the allocator state matters), components of three kinds and
/// references between entities.
fn world() -> (World, Vec<Entity>) {
    let mut world = World::new();
    world.set_tick(17);
    let mut kept = Vec::new();
    for i in 0..12_u32 {
        let e = world
            .spawn((
                Health {
                    value: f64::from(i) * 1.5,
                    name: format!("e{i}"),
                },
                Score { points: i * 10 },
            ))
            .unwrap();
        if i % 3 == 0 {
            world.insert(e, Cache { hits: i });
        }
        kept.push(e);
    }
    for e in [kept[2], kept[5], kept[7]] {
        assert!(world.despawn(e));
    }
    kept.retain(|e| world.is_alive(*e));
    let reborn = world.spawn((Score { points: 999 },)).unwrap();
    world.insert(kept[0], Follows(kept[3]));
    world.insert(reborn, Follows(kept[0]));
    kept.push(reborn);
    (world, kept)
}

#[test]
fn load_restores_the_same_world_hash() {
    let types = registry();
    let (world, entities) = world();
    let bytes = capture_world(&world, &types, &refs()).unwrap();
    let restored = restore_world("slot", &bytes, &types, &refs()).unwrap();
    assert!(restored.dangling.is_empty());
    let mut back = restored.world;
    // Derived data is not saved: rebuild it, as a game's load step does, before comparing.
    for (i, e) in entities.iter().enumerate() {
        if let Some(cache) = world.get::<Cache>(*e) {
            back.insert(*e, cache.clone());
        }
        assert_eq!(
            back.get::<Health>(*e),
            world.get::<Health>(*e),
            "entity {i}"
        );
        assert_eq!(back.get::<Score>(*e), world.get::<Score>(*e), "entity {i}");
        assert_eq!(
            back.get::<Follows>(*e),
            world.get::<Follows>(*e),
            "entity {i}"
        );
    }
    assert_eq!(hash_world(&back, &types), hash_world(&world, &types));
    assert_eq!(back.tick(), 17);
    assert_eq!(back.allocator_state(), world.allocator_state());
    // The next entity gets the same identifier in both worlds.
    let mut original = world;
    let a = original.spawn((Score::default(),)).unwrap();
    let b = back.spawn((Score::default(),)).unwrap();
    assert_eq!(a, b);
}

#[test]
fn derived_components_are_not_saved_and_the_bytes_are_canonical() {
    let types = registry();
    let (world, entities) = world();
    let bytes = capture_world(&world, &types, &refs()).unwrap();
    assert_eq!(bytes, capture_world(&world, &types, &refs()).unwrap());
    let back = restore_world("slot", &bytes, &types, &refs())
        .unwrap()
        .world;
    assert!(world.get::<Cache>(entities[0]).is_some());
    assert!(
        back.get::<Cache>(entities[0]).is_none(),
        "derived data is rebuilt, not saved"
    );
}

#[test]
fn a_reference_to_an_entity_that_is_gone_is_reported() {
    let types = registry();
    let mut world = World::new();
    let a = world.spawn((Score::default(),)).unwrap();
    let b = world.spawn((Score::default(),)).unwrap();
    world.insert(a, Follows(b));
    assert!(world.despawn(b));
    let bytes = capture_world(&world, &types, &refs()).unwrap();
    let restored = restore_world("slot", &bytes, &types, &refs()).unwrap();
    assert_eq!(restored.dangling, [(a, "Follows")]);
    assert!(restored.world.get::<Follows>(a).is_none());
}

#[test]
fn damaged_world_data_is_a_coded_error() {
    let types = registry();
    let (world, _) = world();
    let bytes = capture_world(&world, &types, &refs()).unwrap();
    for cut in [0, 1, bytes.len() / 2, bytes.len() - 1] {
        let error = restore_world("slot", &bytes[..cut], &types, &refs()).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-SAVE-0010", "cut at {cut}");
    }
    // A component the build does not know.
    let mut fewer = TypeRegistry::new();
    fewer.register_component::<Score>().unwrap();
    let error = restore_world("slot", &bytes, &fewer, &refs()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SAVE-0010");
    assert!(error.to_string().contains("Health"), "{error}");
    // A reference kind the build does not declare.
    let error = restore_world("slot", &bytes, &types, &[]).unwrap_err();
    assert!(error.to_string().contains("Follows"), "{error}");
    // A value that is not a world.
    let not_world = atlas_wire::encode(&atlas_reflect::Value::UInt(3)).unwrap();
    let error = restore_world("slot", &not_world, &types, &refs()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SAVE-0010");
}

#[test]
fn levels_of_detail_and_descriptions_survive() {
    let types = registry();
    let mut world = World::new();
    let quiet = world.spawn((Score { points: 1 },)).unwrap();
    let busy = world.spawn((Score { points: 2 },)).unwrap();
    assert!(world.set_lod(
        &atlas_ecs::LevelWriter::claim(),
        quiet,
        atlas_ecs::SimLod::Statistical
    ));
    let bytes = capture_world(&world, &types, &refs()).unwrap();
    let restored = restore_world("slot", &bytes, &types, &refs()).unwrap();
    assert_eq!(
        restored.world.lod_of(quiet),
        Some(atlas_ecs::SimLod::Statistical)
    );
    assert_eq!(restored.world.lod_of(busy), Some(atlas_ecs::SimLod::Active));
    let shown = format!("{restored:?}");
    assert!(
        shown.contains("entities: 2") && shown.contains("dangling"),
        "{shown}"
    );
    let declared = &refs()[0];
    assert_eq!(declared.name(), "Follows");
    assert!(format!("{declared:?}").contains("Follows"));
}

#[test]
fn disabled_components_and_references_survive_a_save() {
    let types = registry();
    let (mut world, entities) = world();
    assert!(world.set_enabled::<Health>(entities[1], false));
    assert!(world.set_enabled::<Follows>(entities[0], false));
    // A derived component is not saved, so neither is its mark.
    assert!(world.set_enabled::<Cache>(entities[0], false));
    let bytes = capture_world(&world, &types, &refs()).unwrap();
    let back = restore_world("slot", &bytes, &types, &refs())
        .unwrap()
        .world;
    assert_eq!(back.is_enabled::<Health>(entities[1]), Some(false));
    assert_eq!(back.is_enabled::<Score>(entities[1]), Some(true));
    assert_eq!(back.is_enabled::<Follows>(entities[0]), Some(false));
    assert_eq!(back.disabled_count(), 2);
    // A world without marks keeps its bytes: the list is written only when non-empty.
    let (plain, _) = crate::world_tests::world();
    let value = atlas_wire::decode(&capture_world(&plain, &types, &refs()).unwrap()).unwrap();
    let Some(atlas_reflect::Value::List(items)) = value.field("entities") else {
        panic!("entities")
    };
    assert!(items.iter().all(|e| e.field("disabled").is_none()));
}

#[test]
fn a_disabled_mark_the_build_cannot_place_is_refused() {
    let types = registry();
    let mut world = World::new();
    let e = world.spawn((Score { points: 1 },)).unwrap();
    assert!(world.set_enabled::<Score>(e, false));
    let bytes = capture_world(&world, &types, &refs()).unwrap();
    // Rename the mark to a component the entity does not have.
    let mut value = atlas_wire::decode(&bytes).unwrap();
    rename_disabled(&mut value, "Health");
    let error = restore_world(
        "slot",
        &atlas_wire::encode(&value).unwrap(),
        &types,
        &refs(),
    )
    .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SAVE-0010");
    assert!(error.to_string().contains("Health"), "{error}");
    rename_disabled(&mut value, "Unknown");
    let error = restore_world(
        "slot",
        &atlas_wire::encode(&value).unwrap(),
        &types,
        &refs(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("Unknown"), "{error}");
}

fn rename_disabled(value: &mut atlas_reflect::Value, to: &str) {
    use atlas_reflect::Value;
    let Value::Struct(fields) = value else { return };
    for (name, entities) in fields.iter_mut() {
        let (true, Value::List(items)) = (name == "entities", entities) else {
            continue;
        };
        for item in items {
            let Value::Struct(entity) = item else {
                continue;
            };
            for (field, marks) in entity.iter_mut() {
                if field == "disabled" {
                    *marks = Value::List(vec![Value::Str(to.to_owned())]);
                }
            }
        }
    }
}
