//! Tests of the world capture: the restored world has the same entities, the same persisted
//! components and the same hash; derived components are left out; entity references follow
//! their entities; damaged world data is a coded error.

use std::collections::BTreeSet;

use atlas_ecs::{Entity, LevelWriter, SimLod, World};
use atlas_reflect::{reflect, TypeRegistry, Value};
use atlas_replay::hash_world;

use crate::chosen::{Chosen, ChosenEntity};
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

/// One step of a world: whoever is due counts it, one entity takes another level and, every ninth
/// step, one leaves and one comes. Nothing depends on where the world keeps an entity.
fn step(world: &mut World) {
    let tick = world.tick();
    world
        .for_each_due::<(&mut Score,)>(|e, (c,)| {
            c.points = c
                .points
                .wrapping_mul(31)
                .wrapping_add(e.index() + tick as u32);
        })
        .unwrap();
    let mut ids: Vec<Entity> = world.iter_entities().collect();
    ids.sort_unstable();
    let at = tick as usize * 7;
    let lod = SimLod::ALL[(at + 1) % SimLod::COUNT];
    assert!(world.set_lod(&LevelWriter::claim(), ids[at % ids.len()], lod));
    if tick.is_multiple_of(9) {
        assert!(world.despawn(ids[at / 3 % ids.len()]));
        world.spawn((Score::default(),)).unwrap();
    }
    world.advance_tick();
}

/// 90 entities at three levels, with periods that are not the default ones.
fn levelled() -> World {
    let mut world = World::new();
    for (level, period) in [
        (SimLod::Simplified, 3),
        (SimLod::Statistical, 7),
        (SimLod::Dormant, 20),
    ] {
        world.set_lod_period(level, period).unwrap();
    }
    for i in 0..90_u32 {
        let e = world.spawn((Score { points: i },)).unwrap();
        let lod = SimLod::ALL[i as usize % 3];
        assert!(world.set_lod(&LevelWriter::claim(), e, lod));
    }
    world
}

#[test]
fn load_plus_ticks_equals_the_uninterrupted_run_with_levels() {
    let types = registry();
    let mut world = levelled();
    for _ in 0..50 {
        step(&mut world);
    }
    let bytes = capture_world(&world, &types, &refs()).unwrap();
    let mut loaded = restore_world("slot", &bytes, &types, &refs())
        .unwrap()
        .world;
    assert_eq!(loaded.lod_periods(), [1, 3, 7, 20, 0]);
    for _ in 0..50 {
        assert_eq!(
            hash_world(&loaded, &types),
            hash_world(&world, &types),
            "tick {}",
            world.tick()
        );
        step(&mut world);
        step(&mut loaded);
    }
    assert_eq!(hash_world(&loaded, &types), hash_world(&world, &types));
    assert_eq!(loaded.tick(), 100);
}

/// The world section with its `periods` replaced, or left out.
fn with_periods(world: &World, periods: Option<Value>) -> Vec<u8> {
    let bytes = capture_world(world, &registry(), &refs()).unwrap();
    let Value::Struct(mut fields) = atlas_wire::decode(&bytes).unwrap() else {
        panic!("a world section is a struct")
    };
    fields.retain(|(name, _)| name != "periods");
    fields.extend(periods.map(|p| ("periods".to_owned(), p)));
    atlas_wire::encode(&Value::Struct(fields)).unwrap()
}

#[test]
fn a_save_without_periods_has_the_default_ones_and_a_wrong_one_is_refused() {
    let types = registry();
    // What a build before EO-2 wrote for this world: the levels and no periods.
    let old = with_periods(&levelled(), None);
    let world = restore_world("slot", &old, &types, &refs()).unwrap().world;
    assert_eq!(world.lod_periods(), [1, 4, 16, 64, 0]);
    // A world with the default periods keeps its bytes.
    assert_eq!(capture_world(&world, &types, &refs()).unwrap(), old);

    let numbers = |list: &[u64]| Value::List(list.iter().map(|n| Value::UInt(*n)).collect());
    for wrong in [
        Value::UInt(4),
        numbers(&[1, 4, 16, 64]),
        numbers(&[1, 4, 16, 64, 0, 0]),
        numbers(&[1, 4, 16, u64::from(u32::MAX) + 1, 0]),
        numbers(&[2, 4, 16, 64, 0]),
        numbers(&[1, 4, 16, 64, 1]),
    ] {
        let bytes = with_periods(&levelled(), Some(wrong.clone()));
        let error = restore_world("slot", &bytes, &types, &refs()).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-SAVE-0010", "{wrong:?}");
        assert!(error.to_string().contains("period"), "{error}");
    }
}

#[test]
fn a_section_above_the_default_message_size_reads_back() {
    let types = registry();
    let long = "a".repeat((64 << 20) + 1);
    let mut world = World::new();
    let health = Health {
        value: 1.0,
        name: long.clone(),
    };
    let entity = world.spawn((health,)).unwrap();
    let bytes = capture_world(&world, &types, &refs()).unwrap();
    let restored = restore_world("slot", &bytes, &types, &refs()).unwrap();
    let same = restored.world.get::<Health>(entity).unwrap().name == long;
    assert!(same);

    let mut chosen = Chosen::default();
    let kept = ChosenEntity {
        keep: [("Health.name".to_owned(), Value::Str(long))].into(),
        disabled: BTreeSet::new(),
    };
    chosen.entities.insert("ent_first".to_owned(), kept);
    let bytes = chosen.encode().unwrap();
    let same = Chosen::decode("slot", &bytes).unwrap() == chosen;
    assert!(same);
}
