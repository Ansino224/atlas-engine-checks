//! Tests for the world snapshot.

use atlas_ecs::{Entity, SimLod, World};
use atlas_reflect::{reflect, TypeRegistry, Value};
use atlas_replay::hash_world;
use proptest::prelude::*;

use crate::Snapshot;

#[derive(Debug, Default, PartialEq, Clone)]
struct Pos {
    x: f64,
    y: f64,
}
reflect!(Pos { x: f64, y: f64 });

#[derive(Debug, Default, PartialEq, Clone)]
struct Hp {
    value: u32,
}
reflect!(Hp { value: u32 });

#[derive(Debug, Default, PartialEq, Clone)]
struct Label {
    text: String,
}
reflect!(Label { text: String });

/// Real ECS component that is not registered in reflection: it is not included in the
/// snapshot.
#[derive(Debug, Default, PartialEq, Clone, Copy)]
struct Hidden(u8);

fn registry() -> TypeRegistry {
    let mut r = TypeRegistry::new();
    r.register_component::<Pos>().unwrap();
    r.register_component::<Hp>().unwrap();
    r.register_component::<Label>().unwrap();
    r
}

fn sample_world() -> (World, Vec<Entity>) {
    let mut w = World::new();
    let ids: Vec<Entity> = (0..8)
        .map(|i| {
            let f = f64::from(i);
            match i % 3 {
                0 => w.spawn((Pos { x: f, y: -f },)).unwrap(),
                1 => w
                    .spawn((
                        Hp { value: i as u32 },
                        Label {
                            text: format!("n{i}"),
                        },
                    ))
                    .unwrap(),
                _ => w
                    .spawn((Pos { x: f, y: 0.5 }, Hp { value: 7 }, Hidden(3)))
                    .unwrap(),
            }
        })
        .collect();
    w.despawn(ids[2]);
    w.despawn(ids[5]);
    w.set_lod(ids[0], SimLod::Dormant);
    w.set_lod(ids[7], SimLod::Frozen);
    for _ in 0..5 {
        w.advance_tick();
    }
    (w, ids)
}

fn code<T>(r: atlas_core::Result<T>) -> String {
    match r {
        Err(e) => e.to_string(),
        Ok(_) => panic!("expected an error"),
    }
}

#[test]
fn restoring_a_snapshot_gives_the_same_world() {
    let reg = registry();
    let (original, ids) = sample_world();
    let copy = Snapshot::capture(&original, &reg).restore(&reg).unwrap();
    assert_eq!(hash_world(&copy, &reg), hash_world(&original, &reg));
    assert_eq!(copy.len(), original.len());
    assert_eq!(copy.tick(), original.tick());
    assert_eq!(copy.lod_of(ids[0]), Some(SimLod::Dormant));
    assert_eq!(copy.lod_of(ids[7]), Some(SimLod::Frozen));
    assert_eq!(copy.lod_of(ids[1]), Some(SimLod::Active));
    assert!(!copy.is_alive(ids[2]));
    assert!(
        copy.get::<Hidden>(ids[8 - 1]).is_none(),
        "unregistered components are not captured"
    );
}

#[test]
fn the_restored_world_continues_exactly_like_the_original() {
    let reg = registry();
    let (mut original, _) = sample_world();
    let mut copy = Snapshot::capture(&original, &reg).restore(&reg).unwrap();
    for i in 0..6 {
        let a = original.spawn((Hp { value: i },)).unwrap();
        let b = copy.spawn((Hp { value: i },)).unwrap();
        assert_eq!(a, b, "same ids, including reused slots");
    }
    assert_eq!(hash_world(&copy, &reg), hash_world(&original, &reg));
}

#[test]
fn the_encoded_snapshot_is_canonical_and_round_trips() {
    let reg = registry();
    let (a, _) = sample_world();
    let (b, _) = sample_world();
    let bytes = Snapshot::capture(&a, &reg).encode().unwrap();
    assert_eq!(
        bytes,
        Snapshot::capture(&b, &reg).encode().unwrap(),
        "same world, same bytes"
    );
    let decoded = Snapshot::decode(&bytes).unwrap();
    assert_eq!(decoded.encode().unwrap(), bytes);
    let restored = decoded.restore(&reg).unwrap();
    assert_eq!(hash_world(&restored, &reg), hash_world(&a, &reg));
}

#[test]
fn damaged_snapshots_are_refused_never_trusted() {
    let reg = registry();
    let (w, _) = sample_world();
    let bytes = Snapshot::capture(&w, &reg).encode().unwrap();
    for cut in 0..bytes.len() {
        assert!(Snapshot::decode(&bytes[..cut]).is_err(), "cut at {cut}");
    }
    // An entity whose generation the identifier allocator does not have alive.
    let mut snap = Snapshot::capture(&w, &reg);
    snap.entities[0].generation += 1;
    assert!(code(snap.restore(&reg)).contains("ATL-WIRE-0008"));
    // A repeated entity.
    let mut snap = Snapshot::capture(&w, &reg);
    snap.entities.push(snap.entities[0].clone());
    assert!(code(snap.restore(&reg)).contains("ATL-WIRE-0008"));
    // A live entity is missing.
    let mut snap = Snapshot::capture(&w, &reg);
    snap.entities.pop();
    assert!(code(snap.restore(&reg)).contains("ATL-WIRE-0008"));
    // A component that does not exist in the registry.
    let mut snap = Snapshot::capture(&w, &reg);
    snap.entities[0]
        .components
        .push(("Nope".into(), Value::Null));
    assert!(snap.restore(&reg).is_err());
    // Inconsistent identifier state.
    let mut snap = Snapshot::capture(&w, &reg);
    snap.allocator.free = vec![999];
    assert!(snap.restore(&reg).is_err());
    // Value of another type in a field.
    let mut snap = Snapshot::capture(&w, &reg);
    let first = snap
        .entities
        .iter_mut()
        .find(|e| !e.components.is_empty())
        .unwrap();
    first.components[0].1 = Value::Str("not a struct".into());
    assert!(snap.restore(&reg).is_err());
}

#[derive(Clone, Debug)]
enum Op {
    SpawnPos(f64),
    SpawnHp(u32),
    SpawnBoth(f64, u32),
    Despawn(usize),
    AddHp(usize, u32),
    RemovePos(usize),
    SetLod(usize, usize),
    Tick,
}

fn ops() -> impl Strategy<Value = Vec<Op>> {
    proptest::collection::vec(
        prop_oneof![
            (-100.0..100.0_f64).prop_map(Op::SpawnPos),
            any::<u32>().prop_map(Op::SpawnHp),
            ((-100.0..100.0_f64), any::<u32>()).prop_map(|(f, h)| Op::SpawnBoth(f, h)),
            (0_usize..40).prop_map(Op::Despawn),
            ((0_usize..40), any::<u32>()).prop_map(|(i, h)| Op::AddHp(i, h)),
            (0_usize..40).prop_map(Op::RemovePos),
            ((0_usize..40), (0_usize..5)).prop_map(|(i, l)| Op::SetLod(i, l)),
            Just(Op::Tick),
        ],
        0..60,
    )
}

proptest! {
    #[test]
    fn any_world_survives_a_snapshot(ops in ops()) {
        let reg = registry();
        let mut w = World::new();
        let mut ids: Vec<Entity> = Vec::new();
        for op in ops {
            match op {
                Op::SpawnPos(f) => ids.push(w.spawn((Pos { x: f, y: f * 2.0 },)).unwrap()),
                Op::SpawnHp(h) => ids.push(w.spawn((Hp { value: h },)).unwrap()),
                Op::SpawnBoth(f, h) => ids.push(w.spawn((Pos { x: f, y: 0.0 }, Hp { value: h })).unwrap()),
                Op::Despawn(i) => { if let Some(e) = ids.get(i % ids.len().max(1)) { w.despawn(*e); } }
                Op::AddHp(i, h) => { if let Some(e) = ids.get(i % ids.len().max(1)) { w.insert(*e, Hp { value: h }); } }
                Op::RemovePos(i) => { if let Some(e) = ids.get(i % ids.len().max(1)) { w.remove::<Pos>(*e); } }
                Op::SetLod(i, l) => { if let Some(e) = ids.get(i % ids.len().max(1)) { w.set_lod(*e, SimLod::ALL[l]); } }
                Op::Tick => w.advance_tick(),
            }
        }
        let snap = Snapshot::capture(&w, &reg);
        let bytes = snap.encode().unwrap();
        let mut copy = Snapshot::decode(&bytes).unwrap().restore(&reg).unwrap();
        prop_assert_eq!(hash_world(&copy, &reg), hash_world(&w, &reg));
        prop_assert_eq!(copy.tick(), w.tick());
        for e in w.iter_entities() {
            prop_assert_eq!(copy.lod_of(e), w.lod_of(e));
        }
        prop_assert_eq!(copy.spawn((Hp { value: 1 },)).unwrap(), w.spawn((Hp { value: 1 },)).unwrap());
    }
}

/// The fastest of five restores of a world of `n` entities whose components are not
/// registered: each entity costs only its lookup, so a step faster than linear shows.
fn restore_time(n: usize) -> std::time::Duration {
    let reg = TypeRegistry::new();
    let mut w = World::new();
    w.spawn_batch((0..n).map(|i| (Hidden((i % 251) as u8),)))
        .unwrap();
    let snap = Snapshot::capture(&w, &reg);
    (0..5)
        .map(|_| {
            let started = std::time::Instant::now();
            let restored = snap.restore(&reg).unwrap();
            let took = started.elapsed();
            assert_eq!(restored.len(), n);
            took
        })
        .min()
        .unwrap()
}

#[test]
fn restore_is_linear_in_entities() {
    // Sizes large enough that a busy machine's noise is small next to the work (2 000 entities
    // took about 70 microseconds and flaked at 25.8x under two agents' builds, 2026-11-28).
    // Ten times the entities: linear is about 10x; the old linear find per entity was about
    // 100x. 25x leaves room for a busy machine. A load burst can still hit one pair (58x under
    // three agents' builds, 2026-12-06), so a pair over the bound is measured again, up to
    // three pairs: a linear restore passes at least one, a quadratic one passes none.
    let mut seen = Vec::new();
    for _ in 0..3 {
        let small = restore_time(10_000);
        let large = restore_time(100_000);
        let ratio = large.as_secs_f64() / small.as_secs_f64().max(1e-9);
        if ratio < 25.0 {
            return;
        }
        seen.push(format!("{small:?} -> {large:?}: {ratio:.1}x"));
    }
    panic!("restore is not linear in three pairs: {}", seen.join("; "));
}

/// A world of `n` entities with slots reused at higher generations, gaps, and every level.
fn churned_world(n: usize) -> World {
    let mut w = World::new();
    let mut ids = Vec::new();
    for i in 0..n {
        let f = i as f64;
        ids.push(match i % 3 {
            0 => w.spawn((Pos { x: f, y: -f },)).unwrap(),
            1 => w.spawn((Hp { value: i as u32 },)).unwrap(),
            _ => w
                .spawn((
                    Pos { x: f, y: 1.0 },
                    Label {
                        text: format!("n{i}"),
                    },
                ))
                .unwrap(),
        });
    }
    for (at, id) in ids.iter().enumerate() {
        if at % 7 == 3 {
            w.despawn(*id);
        }
    }
    for i in 0..n / 14 {
        w.spawn((Hp {
            value: 9_000 + i as u32,
        },))
            .unwrap();
    }
    for (at, id) in ids.iter().enumerate() {
        if at % 5 == 1 && w.is_alive(*id) {
            w.set_lod(*id, SimLod::ALL[at % SimLod::ALL.len()]);
        }
    }
    w.advance_tick();
    w
}

#[test]
fn restore_result_unchanged() {
    let reg = registry();
    let mut original = churned_world(3_000);
    let snap = Snapshot::capture(&original, &reg);
    let mut copy = snap.restore(&reg).unwrap();
    assert_eq!(
        Snapshot::capture(&copy, &reg),
        snap,
        "same entities, same order"
    );
    assert_eq!(hash_world(&copy, &reg), hash_world(&original, &reg));
    for e in original.iter_entities() {
        assert_eq!(copy.lod_of(e), original.lod_of(e));
    }
    for i in 0..300 {
        let a = original.spawn((Hp { value: i },)).unwrap();
        let b = copy.spawn((Hp { value: i },)).unwrap();
        assert_eq!(a, b, "the same slots are reused in the same order");
    }
    // Each refusal keeps its reason.
    let reason = |snap: &Snapshot| code(snap.restore(&reg));
    let mut bad = snap.clone();
    bad.entities[10].generation += 1;
    assert!(
        reason(&bad).contains("an entity is not alive in the identifier state"),
        "{}",
        reason(&bad)
    );
    let mut bad = snap.clone();
    bad.entities[10].index = u32::MAX;
    assert!(reason(&bad).contains("not alive"), "{}", reason(&bad));
    let mut bad = snap.clone();
    let last = bad.entities.len() - 1;
    bad.entities[last] = bad.entities[0].clone();
    assert!(
        reason(&bad).contains("an entity appears twice"),
        "{}",
        reason(&bad)
    );
    let mut bad = snap.clone();
    bad.entities.remove(1_000);
    assert!(
        reason(&bad).contains("a live entity is missing from the snapshot"),
        "{}",
        reason(&bad)
    );
}

#[test]
fn a_snapshot_keeps_disabled_components() {
    let reg = registry();
    let (mut original, ids) = sample_world();
    assert!(original.set_enabled::<Hp>(ids[1], false));
    assert!(original.set_enabled::<Label>(ids[8 - 1], false));
    assert!(original.set_enabled::<Hp>(ids[8 - 1], false));
    let snap = Snapshot::capture(&original, &reg);
    let back = Snapshot::decode(&snap.encode().unwrap()).unwrap();
    assert_eq!(back, snap);
    let copy = back.restore(&reg).unwrap();
    assert_eq!(copy.is_enabled::<Hp>(ids[1]), Some(false));
    assert_eq!(copy.is_enabled::<Label>(ids[1]), Some(true));
    assert_eq!(copy.is_enabled::<Label>(ids[8 - 1]), Some(false));
    assert_eq!(copy.is_enabled::<Hp>(ids[8 - 1]), Some(false));
    assert_eq!(copy.disabled_count(), 3);
    assert_eq!(hash_world(&copy, &reg), hash_world(&original, &reg));
    // Unchanged bytes for a world without marks: the field is only written when non-empty.
    let (plain, _) = sample_world();
    let value = Snapshot::capture(&plain, &reg).to_value();
    let Some(Value::List(entities)) = value.field("entities") else {
        panic!("entities")
    };
    assert!(entities.iter().all(|e| e.field("disabled").is_none()));
}

#[test]
fn a_disabled_mark_on_a_missing_component_is_refused() {
    let reg = registry();
    let (mut original, ids) = sample_world();
    assert!(original.set_enabled::<Hp>(ids[1], false));
    let mut snap = Snapshot::capture(&original, &reg);
    let at = snap
        .entities
        .iter()
        .position(|e| !e.disabled.is_empty())
        .unwrap();
    snap.entities[at].disabled = vec!["Pos".to_owned()];
    assert!(code(snap.restore(&reg)).contains("Pos"));
    snap.entities[at].disabled = vec!["Nope".to_owned()];
    assert!(snap.restore(&reg).is_err());
    let mut bad = Snapshot::capture(&original, &reg).to_value();
    if let Value::Struct(fields) = &mut bad {
        if let Some((_, Value::List(entities))) = fields.iter_mut().find(|(n, _)| n == "entities") {
            if let Value::Struct(entity) = &mut entities[at] {
                for (name, value) in entity.iter_mut() {
                    if name == "disabled" {
                        *value = Value::UInt(3);
                    }
                }
            }
        }
    }
    assert!(code(Snapshot::from_value(&bad)).contains("disabled"));
}
