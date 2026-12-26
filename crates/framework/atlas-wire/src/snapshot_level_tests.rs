//! Tests of the level state in a snapshot (EO-2): the level of each entity and the period of each
//! level come back, and with them the turns, so the world goes on as if it had not been copied.

use atlas_ecs::{Entity, LevelWriter, SimLod, World};
use atlas_reflect::{TypeRegistry, Value};
use atlas_replay::hash_world;

use super::{code, registry, sample_world, Hp};
use crate::Snapshot;

/// One step of a world: whoever is due counts it, one entity takes another level and, every ninth
/// step, one leaves and one comes. Nothing depends on where the world keeps an entity.
fn step(world: &mut World) {
    let tick = world.tick();
    world
        .for_each_due::<(&mut Hp,)>(|e, (c,)| {
            c.value = c
                .value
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
        world.spawn((Hp::default(),)).unwrap();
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
        let e = world.spawn((Hp { value: i },)).unwrap();
        let lod = SimLod::ALL[i as usize % 3];
        assert!(world.set_lod(&LevelWriter::claim(), e, lod));
    }
    world
}

#[test]
fn a_snapshot_plus_ticks_equals_the_uninterrupted_run_with_levels() {
    let reg = registry();
    let mut world = levelled();
    for _ in 0..50 {
        step(&mut world);
    }
    let bytes = Snapshot::capture(&world, &reg).encode().unwrap();
    let mut copy = Snapshot::decode(&bytes).unwrap().restore(&reg).unwrap();
    assert_eq!(copy.lod_periods(), [1, 3, 7, 20, 0]);
    for _ in 0..50 {
        assert_eq!(
            hash_world(&copy, &reg),
            hash_world(&world, &reg),
            "tick {}",
            world.tick()
        );
        step(&mut world);
        step(&mut copy);
    }
    assert_eq!(hash_world(&copy, &reg), hash_world(&world, &reg));
    assert_eq!(copy.tick(), 100);
}

/// The bytes that the engine before EO-2 (main at 8ef80ccd6) wrote for [`old_world`].
const BEFORE_THE_PERIODS: &[u8] = &[
    8, 4, 4, 116, 105, 99, 107, 4, 9, 6, 115, 99, 104, 101, 109, 97, 4, 175, 223, 174, 175, 254,
    244, 147, 187, 70, 9, 97, 108, 108, 111, 99, 97, 116, 111, 114, 8, 3, 11, 103, 101, 110, 101,
    114, 97, 116, 105, 111, 110, 115, 7, 2, 4, 0, 4, 0, 5, 97, 108, 105, 118, 101, 7, 2, 2, 2, 4,
    102, 114, 101, 101, 7, 0, 8, 101, 110, 116, 105, 116, 105, 101, 115, 7, 2, 8, 4, 5, 105, 110,
    100, 101, 120, 4, 0, 10, 103, 101, 110, 101, 114, 97, 116, 105, 111, 110, 4, 0, 3, 108, 111,
    100, 4, 0, 10, 99, 111, 109, 112, 111, 110, 101, 110, 116, 115, 8, 1, 2, 72, 112, 8, 1, 5, 118,
    97, 108, 117, 101, 4, 7, 8, 4, 5, 105, 110, 100, 101, 120, 4, 1, 10, 103, 101, 110, 101, 114,
    97, 116, 105, 111, 110, 4, 0, 3, 108, 111, 100, 4, 3, 10, 99, 111, 109, 112, 111, 110, 101,
    110, 116, 115, 8, 1, 2, 72, 112, 8, 1, 5, 118, 97, 108, 117, 101, 4, 8,
];

fn old_world() -> (World, TypeRegistry) {
    let mut types = TypeRegistry::new();
    types.register_component::<Hp>().unwrap();
    let mut world = World::new();
    world.set_tick(9);
    world.spawn((Hp { value: 7 },)).unwrap();
    let far = world.spawn((Hp { value: 8 },)).unwrap();
    assert!(world.set_lod(&LevelWriter::claim(), far, SimLod::Dormant));
    (world, types)
}

#[test]
fn a_snapshot_made_before_the_periods_loads_with_the_default_ones() {
    let (world, types) = old_world();
    let back = Snapshot::decode(BEFORE_THE_PERIODS)
        .unwrap()
        .restore(&types)
        .unwrap();
    assert_eq!(back.lod_periods(), [1, 4, 16, 64, 0]);
    assert_eq!(hash_world(&back, &types), hash_world(&world, &types));
    // A world with the default periods still has the same bytes.
    let now = Snapshot::capture(&world, &types).encode().unwrap();
    assert_eq!(now, BEFORE_THE_PERIODS);
}

/// The value of a snapshot with these `periods` in it.
fn with_periods(periods: Value) -> Value {
    let (world, _) = sample_world();
    let Value::Struct(mut fields) = Snapshot::capture(&world, &registry()).to_value() else {
        panic!("a snapshot is a struct")
    };
    fields.push(("periods".to_owned(), periods));
    Value::Struct(fields)
}

#[test]
fn periods_no_world_can_have_are_refused() {
    let numbers = |list: &[u64]| Value::List(list.iter().map(|n| Value::UInt(*n)).collect());
    for shape in [
        Value::UInt(4),
        numbers(&[1, 4, 16, 64]),
        numbers(&[1, 4, 16, 64, 0, 0]),
        numbers(&[1, 4, 16, u64::from(u32::MAX) + 1, 0]),
    ] {
        let error = code(Snapshot::from_value(&with_periods(shape)));
        assert!(error.contains("ATL-WIRE-0008"), "{error}");
        assert!(error.contains("periods"), "{error}");
    }
    // `Active` runs every step and `Frozen` never.
    for list in [[2, 4, 16, 64, 0], [1, 4, 16, 64, 1]] {
        let snap = Snapshot::from_value(&with_periods(numbers(&list))).unwrap();
        let error = code(snap.restore(&registry()));
        assert!(error.contains("ATL-ECS-0008"), "{error}");
    }
}
