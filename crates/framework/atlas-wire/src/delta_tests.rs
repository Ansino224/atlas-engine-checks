//! Tests of schema hashing and deltas between snapshots.

use atlas_ecs::{AllocatorState, Entity, LevelWriter, SimLod, World};
use atlas_reflect::{reflect, TypeRegistry, Value};
use atlas_replay::hash_world;
use proptest::prelude::*;

use crate::{encode_with, schema_hash, Delta, EntityChange, EntitySnapshot, Limits, Snapshot};

#[derive(Debug, Default, PartialEq, Clone)]
struct Pos {
    x: f64,
    y: f64,
}
reflect!(Pos { x: f64, y: f64 });

#[derive(Debug, Default, PartialEq, Clone)]
struct Energy {
    value: u32,
}
reflect!(Energy { value: u32 });

#[derive(Debug, Default, PartialEq, Clone)]
struct Extra {
    flag: bool,
}
reflect!(Extra { flag: bool });

fn registry() -> TypeRegistry {
    let mut r = TypeRegistry::new();
    r.register_component::<Pos>().unwrap();
    r.register_component::<Energy>().unwrap();
    r
}

fn code<T>(r: atlas_core::Result<T>) -> String {
    match r {
        Err(e) => e.to_string(),
        Ok(_) => panic!("expected an error"),
    }
}

#[test]
fn the_schema_hash_follows_the_registered_types_and_fields() {
    let a = registry();
    assert_eq!(schema_hash(&a), schema_hash(&registry()), "stable");
    let mut b = registry();
    b.register_component::<Extra>().unwrap();
    assert_ne!(schema_hash(&a), schema_hash(&b), "an extra type changes it");
    // The order of registration does not matter.
    let mut c = TypeRegistry::new();
    c.register_component::<Energy>().unwrap();
    c.register_component::<Pos>().unwrap();
    assert_eq!(schema_hash(&a), schema_hash(&c));
}

#[test]
fn a_snapshot_from_another_schema_is_refused() {
    let reg = registry();
    let mut w = World::new();
    w.spawn((Pos { x: 1.0, y: 2.0 },)).unwrap();
    let snap = Snapshot::capture(&w, &reg);
    let mut other = registry();
    other.register_component::<Extra>().unwrap();
    assert!(code(snap.restore(&other)).contains("ATL-WIRE-0009"));
    let bytes = snap.encode().unwrap();
    assert_eq!(Snapshot::decode(&bytes).unwrap().schema, snap.schema);
}

fn world_with(n: u32) -> (World, Vec<Entity>) {
    let mut w = World::new();
    let ids = (0..n)
        .map(|i| {
            w.spawn((
                Pos {
                    x: f64::from(i),
                    y: 0.0,
                },
                Energy { value: i },
            ))
            .unwrap()
        })
        .collect();
    (w, ids)
}

#[test]
fn a_delta_carries_only_what_changed_and_applies_back() {
    let reg = registry();
    let (mut w, ids) = world_with(2000);
    let before = Snapshot::capture(&w, &reg);
    w.advance_tick();
    w.get_mut::<Energy>(ids[1234]).unwrap().value = 99_999;
    let after = Snapshot::capture(&w, &reg);
    let delta = Delta::between(&before, &after).unwrap();
    assert!(
        delta.allocator.is_none(),
        "no spawn or despawn: allocator untouched"
    );
    assert_eq!(delta.changed.len(), 1);
    assert!(delta.added.is_empty() && delta.removed.is_empty());
    assert_eq!(delta.apply(&before).unwrap(), after);
    let (small, full) = (delta.encode().unwrap().len(), after.encode().unwrap().len());
    assert!(
        small * 50 < full,
        "delta {small} bytes vs snapshot {full} bytes"
    );
}

#[test]
fn an_empty_change_is_an_empty_delta_and_deltas_round_trip_through_bytes() {
    let reg = registry();
    let (w, _) = world_with(10);
    let a = Snapshot::capture(&w, &reg);
    let d = Delta::between(&a, &a).unwrap();
    assert!(d.changed.is_empty() && d.added.is_empty() && d.removed.is_empty());
    let bytes = d.encode().unwrap();
    assert_eq!(Delta::decode(&bytes).unwrap(), d);
    assert_eq!(d.apply(&a).unwrap(), a);
    for cut in 0..bytes.len() {
        assert!(Delta::decode(&bytes[..cut]).is_err(), "cut at {cut}");
    }
}

#[test]
fn deltas_refuse_the_wrong_base_or_a_different_schema() {
    let reg = registry();
    let (mut w, ids) = world_with(5);
    let a = Snapshot::capture(&w, &reg);
    w.advance_tick();
    w.get_mut::<Pos>(ids[0]).unwrap().x = 5.0;
    let b = Snapshot::capture(&w, &reg);
    w.advance_tick();
    w.get_mut::<Pos>(ids[0]).unwrap().x = 6.0;
    let c = Snapshot::capture(&w, &reg);
    let d_bc = Delta::between(&b, &c).unwrap();
    assert!(
        code(d_bc.apply(&a)).contains("ATL-WIRE-0010"),
        "wrong base tick"
    );
    let mut other = registry();
    other.register_component::<Extra>().unwrap();
    let foreign = Snapshot::capture(&w, &other);
    assert!(code(Delta::between(&a, &foreign)).contains("ATL-WIRE-0009"));
    // A delta that removes an entity the base does not have.
    let mut bad = Delta::between(&a, &b).unwrap();
    bad.removed.push((9999, 0));
    assert!(code(bad.apply(&a)).contains("ATL-WIRE-0010"));
}

#[derive(Clone, Debug)]
enum Op {
    SpawnPos(f64),
    SpawnEnergy(u32),
    Despawn(usize),
    SetEnergy(usize, u32),
    AddEnergy(usize, u32),
    RemovePos(usize),
    SetLod(usize, usize),
    Tick,
}

fn ops() -> impl Strategy<Value = Vec<Op>> {
    proptest::collection::vec(
        prop_oneof![
            (-50.0..50.0_f64).prop_map(Op::SpawnPos),
            any::<u32>().prop_map(Op::SpawnEnergy),
            (0_usize..30).prop_map(Op::Despawn),
            ((0_usize..30), any::<u32>()).prop_map(|(i, v)| Op::SetEnergy(i, v)),
            ((0_usize..30), any::<u32>()).prop_map(|(i, v)| Op::AddEnergy(i, v)),
            (0_usize..30).prop_map(Op::RemovePos),
            ((0_usize..30), (0_usize..5)).prop_map(|(i, l)| Op::SetLod(i, l)),
            Just(Op::Tick),
        ],
        0..40,
    )
}

proptest! {
    #[test]
    fn a_chain_of_deltas_reproduces_every_snapshot(batches in proptest::collection::vec(ops(), 1..5)) {
        let reg = registry();
        let mut w = World::new();
        let mut ids: Vec<Entity> = Vec::new();
        let mut current = Snapshot::capture(&w, &reg);
        for (period, batch) in (20..).zip(batches) {
            // Refused, and so unchanged, while an entity is at the level.
            let _ = w.set_lod_period(SimLod::Dormant, period);
            for op in batch {
                match op {
                    Op::SpawnPos(f) => ids.push(w.spawn((Pos { x: f, y: -f },)).unwrap()),
                    Op::SpawnEnergy(v) => ids.push(w.spawn((Energy { value: v },)).unwrap()),
                    Op::Despawn(i) => { if let Some(e) = ids.get(i % ids.len().max(1)) { w.despawn(*e); } }
                    Op::SetEnergy(i, v) => { if let Some(e) = ids.get(i % ids.len().max(1)) { if let Some(c) = w.get_mut::<Energy>(*e) { c.value = v; } } }
                    Op::AddEnergy(i, v) => { if let Some(e) = ids.get(i % ids.len().max(1)) { w.insert(*e, Energy { value: v }); } }
                    Op::RemovePos(i) => { if let Some(e) = ids.get(i % ids.len().max(1)) { w.remove::<Pos>(*e); } }
                    Op::SetLod(i, l) => { if let Some(e) = ids.get(i % ids.len().max(1)) { w.set_lod(&LevelWriter::claim(), *e, SimLod::ALL[l]); } }
                    Op::Tick => w.advance_tick(),
                }
            }
            let next = Snapshot::capture(&w, &reg);
            let delta = Delta::between(&current, &next).unwrap();
            let bytes = delta.encode().unwrap();
            let received = Delta::decode(&bytes).unwrap();
            let rebuilt = received.apply(&current).unwrap();
            prop_assert_eq!(&rebuilt, &next);
            let copy = rebuilt.restore(&reg).unwrap();
            prop_assert_eq!(hash_world(&copy, &reg), hash_world(&w, &reg));
            current = rebuilt;
        }
    }
}

#[test]
fn a_delta_carries_a_change_of_disabled_components() {
    let reg = registry();
    let mut w = World::new();
    let e = w
        .spawn((Pos { x: 1.0, y: 2.0 }, Energy { value: 3 }))
        .unwrap();
    let base = Snapshot::capture(&w, &reg);
    assert!(w.set_enabled::<Energy>(e, false));
    let off = Snapshot::capture(&w, &reg);
    let delta = Delta::between(&base, &off).unwrap();
    assert_eq!(delta.changed.len(), 1);
    assert_eq!(delta.changed[0].disabled, Some(vec!["Energy".to_owned()]));
    let decoded = Delta::decode(&delta.encode().unwrap()).unwrap();
    assert_eq!(decoded, delta);
    assert_eq!(decoded.apply(&base).unwrap(), off);
    // Enabling it again is a change back to the empty list.
    assert!(w.set_enabled::<Energy>(e, true));
    let on = Snapshot::capture(&w, &reg);
    let back = Delta::between(&off, &on).unwrap();
    assert_eq!(back.changed[0].disabled, Some(Vec::new()));
    let restored = Delta::decode(&back.encode().unwrap())
        .unwrap()
        .apply(&off)
        .unwrap();
    assert_eq!(restored, on);
    assert_eq!(
        hash_world(&restored.restore(&reg).unwrap(), &reg),
        hash_world(&w, &reg)
    );
    // No change of marks, no field.
    assert!(Delta::between(&on, &on).unwrap().changed.is_empty());
}

#[test]
fn a_delta_carries_a_new_period_and_only_then() {
    let reg = registry();
    let (mut w, _) = world_with(3);
    let base = Snapshot::capture(&w, &reg);
    w.set_lod_period(SimLod::Dormant, 7).unwrap();
    let new = Snapshot::capture(&w, &reg);
    let delta = Delta::between(&base, &new).unwrap();
    assert_eq!(delta.periods, Some([1, 4, 16, 7, 0]));
    let decoded = Delta::decode(&delta.encode().unwrap()).unwrap();
    assert_eq!(decoded, delta);
    assert_eq!(decoded.apply(&base).unwrap(), new);
    // Back to the default ones, which a snapshot does not write and a delta does.
    let back = Delta::between(&new, &base).unwrap();
    let back = Delta::decode(&back.encode().unwrap()).unwrap();
    assert_eq!(back.apply(&new).unwrap(), base);
    let same = Delta::between(&new, &new).unwrap();
    assert_eq!(same.periods, None);
    assert_eq!(same.apply(&new).unwrap(), new);
}

#[test]
fn the_schema_hash_of_an_enum_follows_its_variants() {
    use atlas_reflect::{FieldInfo, TypeInfo, VariantInfo, VariantKind};
    use VariantKind::{Struct, Tuple, Unit};
    let info = |variants: &[(&'static str, VariantKind, &'static str)]| {
        let mut info = TypeInfo::new("Mode", Vec::new());
        info.variants = variants
            .iter()
            .map(|&(name, kind, field)| VariantInfo {
                name,
                doc: None,
                kind,
                fields: if field.is_empty() {
                    Vec::new()
                } else {
                    vec![FieldInfo::new("0", field)]
                },
            })
            .collect();
        crate::schema::info_hash(&info)
    };
    let base = info(&[("Off", Unit, ""), ("On", Tuple, "f64")]);
    assert_eq!(base, info(&[("Off", Unit, ""), ("On", Tuple, "f64")]));
    for (what, other) in [
        (
            "an added variant",
            info(&[("Off", Unit, ""), ("On", Tuple, "f64"), ("Auto", Unit, "")]),
        ),
        (
            "a renamed variant",
            info(&[("Idle", Unit, ""), ("On", Tuple, "f64")]),
        ),
        (
            "another kind",
            info(&[("Off", Unit, ""), ("On", Struct, "f64")]),
        ),
        (
            "a retyped field",
            info(&[("Off", Unit, ""), ("On", Tuple, "f32")]),
        ),
        (
            "a moved field",
            info(&[("Off", Unit, "f64"), ("On", Tuple, "")]),
        ),
        ("no variants", info(&[])),
    ] {
        assert_ne!(base, other, "{what}");
    }
    // The registry hash of structs is unchanged (pinned before enums were hashed).
    assert_eq!(schema_hash(&registry()), 0x7ccf_028b_3569_ccf5);
}

// TG-4: `Delta::encode` writes the bytes straight from the delta; they must equal the bytes of
// the value tree (`to_value`, then the codec), errors included.

fn any_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::Int),
        any::<u64>().prop_map(Value::UInt),
        any::<f64>().prop_map(Value::Float),
        Just(Value::Float(f64::NAN)),
        "[a-z]{0,6}".prop_map(Value::Str),
    ];
    leaf.prop_recursive(4, 24, 4, |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 0..4).prop_map(Value::List),
            proptest::collection::vec(("[a-z]{0,4}", inner), 0..4).prop_map(Value::Struct),
        ]
    })
}

fn names() -> impl Strategy<Value = Vec<String>> {
    proptest::collection::vec("[A-Z][a-z]{0,5}", 0..3)
}

fn components() -> impl Strategy<Value = Vec<(String, Value)>> {
    proptest::collection::vec(("[A-Z][a-z]{0,5}", any_value()), 0..3)
}

fn any_entity() -> impl Strategy<Value = EntitySnapshot> {
    (
        any::<u32>(),
        any::<u32>(),
        0..SimLod::COUNT,
        components(),
        names(),
    )
        .prop_map(
            |(index, generation, lod, components, disabled)| EntitySnapshot {
                index,
                generation,
                lod: SimLod::ALL[lod],
                components,
                disabled,
            },
        )
}

fn any_change() -> impl Strategy<Value = EntityChange> {
    (
        any::<u32>(),
        any::<u32>(),
        proptest::option::of(0..SimLod::COUNT),
        components(),
        names(),
        proptest::option::of(names()),
    )
        .prop_map(
            |(index, generation, lod, set, removed, disabled)| EntityChange {
                index,
                generation,
                lod: lod.map(|l| SimLod::ALL[l]),
                set,
                removed,
                disabled,
            },
        )
}

fn any_delta() -> impl Strategy<Value = Delta> {
    let allocator = (
        proptest::collection::vec(any::<u32>(), 0..5),
        proptest::collection::vec(any::<bool>(), 0..5),
        proptest::collection::vec(any::<u32>(), 0..5),
    )
        .prop_map(|(generations, alive, free)| AllocatorState {
            generations,
            alive,
            free,
        });
    (
        (any::<u64>(), any::<u64>(), any::<u64>()),
        (
            proptest::option::of(any::<[u32; SimLod::COUNT]>()),
            proptest::option::of(allocator),
        ),
        proptest::collection::vec((any::<u32>(), any::<u32>()), 0..4),
        proptest::collection::vec(any_entity(), 0..3),
        proptest::collection::vec(any_change(), 0..4),
    )
        .prop_map(
            |((schema, base_tick, tick), (periods, allocator), removed, added, changed)| Delta {
                schema,
                base_tick,
                tick,
                periods,
                allocator,
                removed,
                added,
                changed,
            },
        )
}

/// The bytes or the error text, so two results compare whole.
fn outcome(r: atlas_core::Result<Vec<u8>>) -> std::result::Result<Vec<u8>, String> {
    r.map_err(|e| e.to_string())
}

proptest! {
    #[test]
    fn direct_delta_bytes_equal_the_value_tree_bytes(delta in any_delta()) {
        let limits = Limits::default();
        let tree = outcome(encode_with(&delta.to_value(), &limits));
        prop_assert!(tree.is_ok(), "the default limits take any generated delta");
        prop_assert_eq!(outcome(delta.encode_with(&limits)), tree.clone());
        prop_assert_eq!(outcome(delta.encode()), tree);
    }

    #[test]
    fn direct_delta_respects_the_limits(
        delta in any_delta(),
        max_depth in 0_usize..9,
        max_bytes in 0_usize..400,
    ) {
        let limits = Limits { max_depth, max_bytes, ..Limits::default() };
        prop_assert_eq!(
            outcome(delta.encode_with(&limits)),
            outcome(encode_with(&delta.to_value(), &limits))
        );
    }

    #[test]
    fn delta_round_trip_through_direct_bytes(delta in any_delta()) {
        let bytes = delta.encode_with(&Limits::default()).unwrap();
        let back = Delta::decode(&bytes).unwrap();
        // `NaN` is not equal to itself, so the round trip compares canonical bytes.
        prop_assert_eq!(back.encode().unwrap(), bytes);
        prop_assert_eq!(back.added.len(), delta.added.len());
        prop_assert_eq!(back.changed.len(), delta.changed.len());
    }
}

#[test]
fn a_delta_between_worlds_has_equal_direct_and_tree_bytes() {
    let reg = registry();
    let (mut w, ids) = world_with(40);
    let base = Snapshot::capture(&w, &reg);
    w.get_mut::<Pos>(ids[3]).unwrap().x = f64::NAN;
    w.despawn(ids[7]);
    w.spawn((Extra { flag: true },)).unwrap();
    w.set_lod(&LevelWriter::claim(), ids[9], SimLod::Dormant);
    w.advance_tick();
    let now = Snapshot::capture(&w, &reg);
    let delta = Delta::between(&base, &now).unwrap();
    assert!(delta.allocator.is_some() && !delta.changed.is_empty());
    assert_eq!(
        delta.encode().unwrap(),
        encode_with(&delta.to_value(), &Limits::default()).unwrap()
    );
}
