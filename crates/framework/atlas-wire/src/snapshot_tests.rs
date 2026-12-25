//! Tests for the world snapshot.

use atlas_ecs::{Entity, LevelWriter, SimLod, World};
use atlas_reflect::{reflect, TypeRegistry, Value};
use atlas_replay::hash_world;
use proptest::prelude::*;

use crate::{Limits, Snapshot};

#[path = "snapshot_level_tests.rs"]
mod levels;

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
    w.set_lod(&LevelWriter::claim(), ids[0], SimLod::Dormant);
    w.set_lod(&LevelWriter::claim(), ids[7], SimLod::Frozen);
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
                Op::SetLod(i, l) => { if let Some(e) = ids.get(i % ids.len().max(1)) { w.set_lod(&LevelWriter::claim(), *e, SimLod::ALL[l]); } }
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
    w.set_lod_period(SimLod::Dormant, 40).unwrap();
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
            w.set_lod(
                &LevelWriter::claim(),
                *id,
                SimLod::ALL[at % SimLod::ALL.len()],
            );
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

// TG-12: `Snapshot::encode_world` writes the snapshot bytes straight from the world; they must
// equal `capture` followed by `encode_with`, errors included, on any number of threads.

/// The bytes or the error text, so two results compare whole.
fn outcome(r: atlas_core::Result<Vec<u8>>) -> std::result::Result<Vec<u8>, String> {
    r.map_err(|e| e.to_string())
}

/// A world made by `ops`, with labels (text), disabled components and the levels of detail and
/// identifier gaps the ops leave; every other one has a period of its own.
fn random_world(ops: &[Op], labels: &[(usize, String)], off: &[(usize, bool)]) -> World {
    let mut w = World::new();
    if ops.len() % 2 == 1 {
        w.set_lod_period(SimLod::Statistical, 300).unwrap();
    }
    let mut ids: Vec<Entity> = Vec::new();
    let pick = |ids: &[Entity], i: usize| ids.get(i % ids.len().max(1)).copied();
    for op in ops {
        match *op {
            Op::SpawnPos(f) => ids.push(w.spawn((Pos { x: f, y: f * 2.0 },)).unwrap()),
            Op::SpawnHp(h) => ids.push(w.spawn((Hp { value: h },)).unwrap()),
            Op::SpawnBoth(f, h) => ids.push(
                w.spawn((Pos { x: f, y: f64::NAN }, Hp { value: h }, Hidden(1)))
                    .unwrap(),
            ),
            Op::Despawn(i) => {
                if let Some(e) = pick(&ids, i) {
                    w.despawn(e);
                }
            }
            Op::AddHp(i, h) => {
                if let Some(e) = pick(&ids, i) {
                    w.insert(e, Hp { value: h });
                }
            }
            Op::RemovePos(i) => {
                if let Some(e) = pick(&ids, i) {
                    w.remove::<Pos>(e);
                }
            }
            Op::SetLod(i, l) => {
                if let Some(e) = pick(&ids, i) {
                    w.set_lod(&LevelWriter::claim(), e, SimLod::ALL[l]);
                }
            }
            Op::Tick => w.advance_tick(),
        }
    }
    for (i, text) in labels {
        if let Some(e) = pick(&ids, *i) {
            w.insert(e, Label { text: text.clone() });
        }
    }
    for &(i, hp) in off {
        if let Some(e) = pick(&ids, i) {
            if hp {
                w.set_enabled::<Hp>(e, false);
            } else {
                w.set_enabled::<Pos>(e, false);
            }
        }
    }
    w
}

proptest! {
    #[test]
    fn encode_world_equals_capture_then_encode(
        ops in ops(),
        labels in proptest::collection::vec((0_usize..40, "[a-z ]{0,8}"), 0..4),
        off in proptest::collection::vec((0_usize..40, any::<bool>()), 0..4),
    ) {
        let reg = registry();
        let w = random_world(&ops, &labels, &off);
        let limits = Limits::default();
        let snap = Snapshot::capture(&w, &reg);
        let tree = outcome(crate::encode_with(&snap.to_value(), &limits));
        prop_assert!(tree.is_ok());
        prop_assert_eq!(outcome(snap.encode_with(&limits)), tree.clone());
        prop_assert_eq!(outcome(Snapshot::encode_world(&w, &reg, &limits)), tree.clone());
        prop_assert_eq!(outcome(Snapshot::capture(&w, &reg).encode()), tree);
    }

    #[test]
    fn encode_world_respects_the_limits(
        ops in ops(),
        max_depth in 0_usize..7,
        max_bytes in 0_usize..600,
    ) {
        let reg = registry();
        let w = random_world(&ops, &[(0, "x".to_owned())], &[(1, true)]);
        let limits = Limits { max_depth, max_bytes, ..Limits::default() };
        prop_assert_eq!(
            outcome(Snapshot::encode_world(&w, &reg, &limits)),
            outcome(crate::encode_with(&Snapshot::capture(&w, &reg).to_value(), &limits))
        );
        prop_assert_eq!(
            outcome(Snapshot::capture(&w, &reg).encode_with(&limits)),
            outcome(crate::encode_with(&Snapshot::capture(&w, &reg).to_value(), &limits))
        );
    }
}

#[test]
fn encode_world_is_the_same_on_1_2_4_8_threads() {
    use atlas_jobs::{JobSystem, Perturbation};
    let reg = registry();
    let mut w = churned_world(5_000);
    let ids: Vec<Entity> = w.iter_entities().collect();
    for (k, e) in ids.iter().enumerate().step_by(37) {
        w.insert(
            *e,
            Label {
                text: format!("e{k}"),
            },
        );
        w.set_enabled::<Label>(*e, k % 2 == 0);
        w.set_lod(&LevelWriter::claim(), *e, SimLod::ALL[k % SimLod::COUNT]);
    }
    let limits = Limits::default();
    let expected = crate::encode_with(&Snapshot::capture(&w, &reg).to_value(), &limits).unwrap();
    assert_eq!(Snapshot::encode_world(&w, &reg, &limits).unwrap(), expected);
    for threads in [1, 2, 4, 8] {
        for perturbation in [Perturbation::None, Perturbation::Reverse] {
            let jobs = JobSystem::with_perturbation(threads, perturbation).unwrap();
            assert_eq!(
                Snapshot::encode_world_on(&jobs, &w, &reg, &limits).unwrap(),
                expected,
                "{threads} threads, {perturbation:?}"
            );
        }
    }
}

#[test]
fn encode_with_and_decode_with_take_the_limits_they_are_given() {
    let reg = registry();
    let (w, _) = sample_world();
    let snap = Snapshot::capture(&w, &reg);
    let bytes = snap.encode().unwrap();
    let exact = Limits {
        max_bytes: bytes.len(),
        ..Limits::default()
    };
    let short = Limits {
        max_bytes: bytes.len() - 1,
        ..Limits::default()
    };
    assert_eq!(snap.encode_with(&exact).unwrap(), bytes);
    assert!(code(snap.encode_with(&short)).contains("ATL-WIRE-0005"));
    assert_eq!(Snapshot::decode_with(&bytes, &exact).unwrap(), snap);
    assert!(code(Snapshot::decode_with(&bytes, &short)).contains("ATL-WIRE-0005"));
    // Raised limits take what the defaults refuse (a 1 M-entity snapshot is about 99 MB).
    let raised = Limits {
        max_bytes: 1 << 31,
        max_items: 1 << 28,
        ..Limits::default()
    };
    assert_eq!(snap.encode_with(&raised).unwrap(), bytes);
    assert_eq!(
        Snapshot::encode_world(&w, &reg, &exact).unwrap(),
        bytes,
        "the exact size passes"
    );
    assert!(code(Snapshot::encode_world(&w, &reg, &short)).contains("ATL-WIRE-0005"));
}

/// Every kind of value the sink writer sees, with containers that open and close at several
/// depths, empty ones included, and values after them.
#[derive(Debug, Default, PartialEq, Clone)]
struct Nested {
    flag: bool,
    signed: i64,
    absent: Option<i64>,
    empty: Vec<Vec<i64>>,
    deep: Vec<Vec<Vec<i64>>>,
    last: Vec<bool>,
}
reflect!(Nested {
    flag: bool,
    signed: i64,
    absent: Option<i64>,
    empty: Vec<Vec<i64>>,
    deep: Vec<Vec<Vec<i64>>>,
    last: Vec<bool>
});

#[test]
fn a_nested_component_is_written_and_refused_at_the_depth_of_the_value_tree() {
    let mut reg = registry();
    reg.register_component::<Nested>().unwrap();
    let deep = [
        vec![],
        vec![vec![]],
        vec![vec![vec![-1, 2], vec![], vec![3]], vec![], vec![vec![4]]],
    ];
    for deep in deep {
        let mut w = World::new();
        for signed in [i64::MIN, -3] {
            let nested = Nested {
                flag: signed == -3,
                signed,
                absent: None,
                empty: vec![vec![], vec![7]],
                deep: deep.clone(),
                last: vec![true, false],
            };
            w.spawn((nested, Hp { value: 1 })).unwrap();
        }
        let snap = Snapshot::capture(&w, &reg);
        let mut refused = 0;
        for max_depth in 0..12 {
            let limits = Limits {
                max_depth,
                ..Limits::default()
            };
            let tree = outcome(crate::encode_with(&snap.to_value(), &limits));
            refused += usize::from(tree.is_err());
            let direct = outcome(Snapshot::encode_world(&w, &reg, &limits));
            assert_eq!(direct, tree, "depth {max_depth}, {deep:?}");
            assert_eq!(outcome(snap.encode_with(&limits)), tree);
        }
        assert!((5..12).contains(&refused), "both outcomes were seen");
    }
}

#[test]
fn a_buffer_is_reserved_with_an_eighth_to_spare() {
    use crate::codec::room;
    assert_eq!(room(10, 80), 900);
    assert_eq!(room(0, 80), 0);
    assert_eq!(room(usize::MAX, 2), usize::MAX);
}

#[test]
fn a_world_is_split_in_four_ranges_per_thread_of_256_entities_or_more() {
    use crate::snapshot::range_size;
    assert_eq!(range_size(1_000_000, 6), 41_667);
    assert_eq!(range_size(1_000_000, 1), 250_000);
    assert_eq!(range_size(1_000, 8), 256);
    assert_eq!(range_size(0, 1), 256);
}
