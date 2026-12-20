//! Tests of `world_hash` (world hash version 5, typed columns).

use std::any::TypeId;

use atlas_ecs::World;
use atlas_math::Pcg32;
use atlas_reflect::{reflect, TypeRegistry};

use super::{
    check_distinct_type_ids, check_hash_registry, hash_coverage, hash_world, hash_world_versioned,
    HASH_VERSION,
};
use crate::hash_world_v4;

/// Reproduced outside Rust by `reference/world_hash_v5.py` (run it to see both numbers).
const GOLDEN_V5: u64 = 0x254c_9f77_2a13_0f80;
const EMPTY_V5: u64 = 0x2e1a_cc70_d80a_1f0e;
const REUSED_V5: u64 = 0x00af_3f3c_35de_e471;
/// The golden world with `Hp` disabled on its first entity (L-ecs-09).
const DISABLED_V5: u64 = 0x684b_78ed_e8b1_5ee7;

#[test]
fn a_disabled_component_hashes_differently_from_the_same_world_with_it_enabled() {
    let r = registry();
    let mut w = golden_world();
    let first = w.iter_entities().next().unwrap();
    assert!(w.set_enabled::<Hp>(first, false));
    assert_eq!(hash_world(&w, &r), DISABLED_V5);
    // Disabling `Pos` instead is another state.
    let mut other = golden_world();
    assert!(other.set_enabled::<Pos>(first, false));
    assert_ne!(hash_world(&other, &r), DISABLED_V5);
    assert_ne!(hash_world(&other, &r), GOLDEN_V5);
    // Enabling again gives back the plain golden.
    assert!(w.set_enabled::<Hp>(first, true));
    assert_eq!(hash_world(&w, &r), GOLDEN_V5);
}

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

/// Same layout as `Hp`, other type: equal values must not hash equal.
#[derive(Debug, Default, PartialEq, Clone)]
struct Mana {
    value: u32,
}
reflect!(Mana { value: u32 });

#[derive(Debug, Default, Clone)]
struct Secret {
    n: u8,
}
reflect!(Secret { n: u8 });

#[derive(Debug, Default, Clone)]
struct Bits {
    a: u64,
    b: f64,
}
reflect!(Bits { a: u64, b: f64 });

fn registry() -> TypeRegistry {
    let mut r = TypeRegistry::new();
    r.register_component::<Pos>().unwrap();
    r.register_component::<Hp>().unwrap();
    r.register_component::<Mana>().unwrap();
    r.register_component::<Bits>().unwrap();
    r
}

fn golden_world() -> World {
    let mut w = World::new();
    w.spawn((Pos { x: 1.0, y: 2.0 }, Hp { value: 10 })).unwrap();
    w.spawn((Pos { x: 3.0, y: 4.0 },)).unwrap();
    w
}

#[test]
fn the_golden_digests_equal_the_independent_python_reference() {
    let w = golden_world();
    // The reference assumes these identities: (index 0, generation 0) and (1, 0).
    let ids: Vec<(u32, u32)> = w
        .iter_entities()
        .map(|e| (e.index(), e.generation()))
        .collect();
    assert_eq!(ids, [(0, 0), (1, 0)]);
    assert_eq!(hash_world(&w, &registry()), GOLDEN_V5);
    assert_eq!(hash_world(&World::new(), &registry()), EMPTY_V5);
    assert_eq!(HASH_VERSION, 5);
}

#[test]
fn version_5_differs_from_version_4_and_both_are_reachable_by_number() {
    let (w, r) = (golden_world(), registry());
    assert_ne!(hash_world(&w, &r), hash_world_v4(&w, &r));
    assert_eq!(hash_world_versioned(&w, &r, 5).unwrap(), hash_world(&w, &r));
    assert_eq!(
        hash_world_versioned(&w, &r, 4).unwrap(),
        hash_world_v4(&w, &r)
    );
    for bad in [0, 3, 6] {
        let error = hash_world_versioned(&w, &r, bad).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-REPLAY-0008", "{bad}");
    }
}

/// What an entity of the random worlds has.
#[derive(Clone, Copy, Debug)]
struct Spec {
    pos: Option<(f64, f64)>,
    hp: Option<u32>,
    mana: Option<u32>,
}

fn random_specs(rng: &mut Pcg32, n: usize) -> Vec<Spec> {
    (0..n)
        .map(|_| loop {
            let spec = Spec {
                pos: (!rng.next_u32().is_multiple_of(3)).then(|| {
                    (
                        f64::from(rng.next_u32() % 50),
                        f64::from(rng.next_u32() % 7),
                    )
                }),
                hp: rng
                    .next_u32()
                    .is_multiple_of(2)
                    .then(|| rng.next_u32() % 100),
                mana: rng
                    .next_u32()
                    .is_multiple_of(4)
                    .then(|| rng.next_u32() % 100),
            };
            if spec.pos.is_some() || spec.hp.is_some() || spec.mana.is_some() {
                break spec;
            }
        })
        .collect()
}

fn add_component(w: &mut World, e: atlas_ecs::Entity, spec: &Spec, step: u8) {
    match (step, spec.pos, spec.hp, spec.mana) {
        (0, Some((x, y)), _, _) => assert!(w.insert(e, Pos { x, y })),
        (1, _, Some(value), _) => assert!(w.insert(e, Hp { value })),
        (2, _, _, Some(value)) => assert!(w.insert(e, Mana { value })),
        _ => unreachable!("only steps the spec has are taken"),
    }
}

/// Builds the world with the entities created in the same order (so with the same identities)
/// but components added in `reverse` order, which creates the archetypes in another order and
/// fills the chunks differently; `churn` moves some entities through a scratch archetype.
fn build(specs: &[Spec], reverse: bool, churn: bool) -> World {
    let mut w = World::new();
    for spec in specs {
        let mut steps: Vec<u8> = [
            spec.pos.map(|_| 0),
            spec.hp.map(|_| 1),
            spec.mana.map(|_| 2),
        ]
        .into_iter()
        .flatten()
        .collect();
        if reverse {
            steps.reverse();
        }
        let e = w.spawn((Secret { n: 0 },)).unwrap();
        for step in steps {
            add_component(&mut w, e, spec, step);
        }
        w.remove::<Secret>(e);
    }
    if churn {
        let ids: Vec<_> = w.iter_entities().collect();
        for e in ids.iter().step_by(3) {
            w.insert(*e, Bits { a: 1, b: 2.0 });
        }
        for e in ids.iter().step_by(3) {
            w.remove::<Bits>(*e);
        }
    }
    w
}

#[test]
fn property_the_same_world_hashes_the_same_whatever_the_archetype_and_chunk_order() {
    let r = registry();
    for seed in 0..40_u64 {
        let mut rng = Pcg32::new(seed, 7);
        let n = [1, 2, 9, 300, 5000][(seed % 5) as usize];
        let specs = random_specs(&mut rng, n);
        let base = hash_world(&build(&specs, false, false), &r);
        for (reverse, churn) in [(true, false), (false, true), (true, true)] {
            let other = hash_world(&build(&specs, reverse, churn), &r);
            assert_eq!(base, other, "seed {seed}, reverse {reverse}, churn {churn}");
        }
    }
}

#[test]
fn property_changing_one_component_of_one_entity_changes_the_hash() {
    let r = registry();
    for seed in 0..40_u64 {
        let mut rng = Pcg32::new(seed, 11);
        let specs = random_specs(&mut rng, 1 + (seed as usize % 7) * 40);
        let base = hash_world(&build(&specs, false, false), &r);
        let victim = rng.next_u32() as usize % specs.len();
        let mut changed = specs.clone();
        let target = &mut changed[victim];
        if let Some(v) = target.hp.as_mut() {
            *v ^= 1;
        } else if let Some(v) = target.mana.as_mut() {
            *v ^= 1;
        } else if let Some(p) = target.pos.as_mut() {
            p.0 += 1.0;
        }
        let other = hash_world(&build(&changed, false, false), &r);
        assert_ne!(base, other, "seed {seed}");
    }
}

#[test]
fn flipping_any_single_bit_of_a_column_changes_the_hash() {
    let mut r = TypeRegistry::new();
    r.register_component::<Bits>().unwrap();
    let hash = |a: u64, b: f64| {
        let mut w = World::new();
        w.spawn((Bits { a, b },)).unwrap();
        w.spawn((Bits { a: 5, b: 6.5 },)).unwrap();
        hash_world(&w, &r)
    };
    let (a0, b0) = (0x0123_4567_89ab_cdef_u64, 1234.5_f64);
    let base = hash(a0, b0);
    for bit in 0..64 {
        assert_ne!(hash(a0 ^ (1 << bit), b0), base, "u64 bit {bit}");
        assert_ne!(
            hash(a0, f64::from_bits(b0.to_bits() ^ (1 << bit))),
            base,
            "f64 bit {bit}"
        );
    }
}

#[test]
fn equal_values_in_two_component_types_are_different_states() {
    let r = registry();
    let mut hp = World::new();
    hp.spawn((Hp { value: 7 },)).unwrap();
    let mut mana = World::new();
    mana.spawn((Mana { value: 7 },)).unwrap();
    assert_ne!(hash_world(&hp, &r), hash_world(&mana, &r));
}

#[test]
fn registering_a_component_nobody_has_does_not_change_the_hash() {
    let w = golden_world();
    let mut small = TypeRegistry::new();
    small.register_component::<Pos>().unwrap();
    small.register_component::<Hp>().unwrap();
    assert_eq!(hash_world(&w, &small), hash_world(&w, &registry()));
}

#[test]
fn type_ids_that_collide_are_refused_with_a_code() {
    check_hash_registry(&registry()).unwrap();
    check_distinct_type_ids(&[("A", 1), ("B", 2), ("C", 3)]).unwrap();
    let error = check_distinct_type_ids(&[("A", 1), ("B", 2), ("C", 1)]).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-REPLAY-0009");
    let text = error.to_string();
    assert!(text.contains('A') && text.contains('C'), "{text}");
}

#[test]
fn the_coverage_report_names_what_the_hash_leaves_out() {
    let r = registry();
    let mut w = golden_world();
    let report = hash_coverage(&w, &r);
    assert_eq!(report.entities, 2);
    assert!(report.is_complete());
    let covered: Vec<(&str, usize)> = report
        .covered
        .iter()
        .map(|c| (c.name, c.entities))
        .collect();
    assert_eq!(covered.len(), 2);
    assert!(
        covered.contains(&("Pos", 2)) && covered.contains(&("Hp", 1)),
        "{covered:?}"
    );

    let first = w.iter_entities().next().unwrap();
    w.insert(first, Secret { n: 9 });
    let report = hash_coverage(&w, &r);
    assert!(!report.is_complete());
    assert_eq!(report.unregistered.len(), 1);
    assert_eq!(report.unregistered[0].type_id, TypeId::of::<Secret>());
    assert_eq!(report.unregistered[0].entities, 1);
    assert_eq!(
        hash_world(&w, &r),
        GOLDEN_V5,
        "and indeed the hash did not see it"
    );
}

#[derive(Debug, Default, Clone)]
struct Body {
    x: f64,
    y: f64,
    goal_x: f64,
    goal_y: f64,
    arrivals: u64,
}
reflect!(Body {
    x: f64,
    y: f64,
    goal_x: f64,
    goal_y: f64,
    arrivals: u64
});

/// Prints the cost of hashing a world in both formats; run with `--release --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn measure_the_cost_of_hashing_a_world_v4_and_v5() {
    let mut r = TypeRegistry::new();
    r.register_component::<Body>().unwrap();
    let mut w = World::new();
    w.spawn_batch((0..100_000_u32).map(|i| {
        (Body {
            x: f64::from(i),
            y: 1.0,
            goal_x: 2.0,
            goal_y: 3.0,
            arrivals: 4,
        },)
    }))
    .unwrap();
    for (name, hash) in [
        ("v4", hash_world_v4 as fn(&World, &TypeRegistry) -> u64),
        ("v5", hash_world),
    ] {
        let mut best = std::time::Duration::MAX;
        let mut last = 0;
        for _ in 0..30 {
            let started = std::time::Instant::now();
            last = hash(&w, &r);
            best = best.min(started.elapsed());
        }
        println!("{name}: 100 000 entities of 5 fields, fastest of 30: {best:?} ({last:#x})");
    }
}

#[test]
fn a_reused_slot_with_generation_one_has_the_digest_of_the_python_reference() {
    // Pins the entity key `(index << 32) + generation` for a non-zero generation.
    let r = registry();
    let mut w = World::new();
    let gone = w.spawn((Pos { x: 0.0, y: 0.0 },)).unwrap();
    w.despawn(gone);
    w.spawn((Pos { x: 3.0, y: 4.0 },)).unwrap();
    let ids: Vec<(u32, u32)> = w
        .iter_entities()
        .map(|e| (e.index(), e.generation()))
        .collect();
    assert_eq!(ids, [(0, 1)]);
    assert_eq!(hash_world(&w, &r), REUSED_V5);
}
