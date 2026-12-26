//! Tests of `world_hash` (world hash version 6, typed columns).

use std::any::TypeId;

use atlas_ecs::{Access, Entity, LevelWriter, SimLod, World, CHUNK_CAPACITY};
use atlas_jobs::JobSystem;
use atlas_math::Pcg32;
use atlas_reflect::{reflect, TypeRegistry, Value};

use super::{
    check_distinct_type_ids, check_hash_registry, hash_coverage, hash_world, hash_world_versioned,
    HashCache, HashCacheStats, HASH_VERSION,
};
use crate::hash_world_v4;

#[path = "world_hash_host_tests.rs"]
mod host;
#[path = "world_hash_level_tests.rs"]
mod level;
#[path = "world_hash_typed_tests.rs"]
mod typed;

/// Reproduced outside Rust by `reference/world_hash_v6.py` (run it to see the numbers).
const GOLDEN_V6: u64 = 0xfd6b_fc80_3c61_28d6;
const EMPTY_V6: u64 = 0x7a73_9165_9de3_093e;
const REUSED_V6: u64 = 0x7df4_c1d0_f1e7_83ae;
/// The golden world with `Hp` disabled on its first entity (L-ecs-09).
const DISABLED_V6: u64 = 0x0daa_a4d7_9310_2f9a;

#[test]
fn a_disabled_component_hashes_differently_from_the_same_world_with_it_enabled() {
    let r = registry();
    let mut w = golden_world();
    let first = w.iter_entities().next().unwrap();
    assert!(w.set_enabled::<Hp>(first, false));
    assert_eq!(hash_world(&w, &r), DISABLED_V6);
    // Disabling `Pos` instead is another state.
    let mut other = golden_world();
    assert!(other.set_enabled::<Pos>(first, false));
    assert_ne!(hash_world(&other, &r), DISABLED_V6);
    assert_ne!(hash_world(&other, &r), GOLDEN_V6);
    // Enabling again gives back the plain golden.
    assert!(w.set_enabled::<Hp>(first, true));
    assert_eq!(hash_world(&w, &r), GOLDEN_V6);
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
    assert_eq!(hash_world(&w, &registry()), GOLDEN_V6);
    assert_eq!(hash_world(&World::new(), &registry()), EMPTY_V6);
    assert_eq!(HASH_VERSION, 6);
}

#[test]
fn version_6_differs_from_version_4_and_both_are_reachable_by_number() {
    let (w, r) = (golden_world(), registry());
    assert_ne!(hash_world(&w, &r), hash_world_v4(&w, &r));
    assert_eq!(hash_world_versioned(&w, &r, 6).unwrap(), hash_world(&w, &r));
    assert_eq!(
        hash_world_versioned(&w, &r, 4).unwrap(),
        hash_world_v4(&w, &r)
    );
    for bad in [0, 3, 5, 7] {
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
        GOLDEN_V6,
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
fn measure_the_cost_of_hashing_a_world_v4_and_v6() {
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
        ("v6", hash_world),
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
    assert_eq!(hash_world(&w, &r), REUSED_V6);
}

/// Hashes with the cache and requires the value of the full hash.
fn check(cache: &mut HashCache, world: &World, registry: &TypeRegistry, what: &str) -> u64 {
    let full = hash_world(world, registry);
    assert_eq!(cache.hash(world, registry), full, "{what}");
    full
}

fn stats(rehashed: usize, reused: usize) -> HashCacheStats {
    HashCacheStats { rehashed, reused }
}

/// Two full chunks and a half one of `Pos` with `Hp`, hashed once after the tick of the spawns,
/// so every partial can be reused.
fn warm_world(registry: &TypeRegistry) -> (World, Vec<Entity>, HashCache) {
    let mut world = World::new();
    let rows = 2 * CHUNK_CAPACITY + CHUNK_CAPACITY / 2;
    let entities = world
        .spawn_batch((0..rows).map(|i| {
            (
                Pos {
                    x: i as f64,
                    y: 1.0,
                },
                Hp { value: 3 },
            )
        }))
        .unwrap();
    world.advance_tick();
    let mut cache = HashCache::new();
    check(&mut cache, &world, registry, "warm");
    assert_eq!(cache.stats(), stats(3, 0));
    (world, entities, cache)
}

/// One random edit through one of the write paths of the world.
fn random_edit(world: &mut World, registry: &TypeRegistry, rng: &mut Pcg32) {
    let mut entities: Vec<Entity> = world.iter_entities().collect();
    entities.sort_unstable();
    let value = rng.next_u32() % 100;
    let kind = rng.next_u32() % 14;
    if entities.is_empty() || kind == 0 {
        world.spawn((Hp { value },)).unwrap();
        return;
    }
    let entity = entities[rng.next_u32() as usize % entities.len()];
    let on = rng.next_u32().is_multiple_of(2);
    match kind {
        1 => {
            world
                .spawn_bulk(
                    (0..value)
                        .map(|value| (Hp { value }, Mana { value }))
                        .collect(),
                )
                .unwrap();
        }
        2 | 3 => {
            world.despawn(entity);
        }
        4 | 5 => {
            if let Some(hp) = world.get_mut::<Hp>(entity) {
                hp.value = value;
            }
        }
        6 => {
            world.insert(entity, Mana { value });
        }
        7 => {
            world.remove::<Hp>(entity);
        }
        8 => {
            world.remove::<Pos>(entity);
        }
        9 => {
            world.set_enabled::<Hp>(entity, on);
        }
        10 => {
            world.set_enabled::<Mana>(entity, on);
        }
        11 => {
            let lod = if on { SimLod::Active } else { SimLod::Dormant };
            world.set_lod(&LevelWriter::claim(), entity, lod);
        }
        12 => {
            // No component is left after the removals: the entity alone is state too.
            world.remove::<Secret>(entity);
            world.remove::<Mana>(entity);
        }
        _ => {
            let path = registry.set_component_path(
                world,
                entity,
                "Pos",
                "x",
                &Value::Float(f64::from(value)),
            );
            assert_eq!(path.is_ok(), world.contains::<Pos>(entity));
        }
    }
}

#[test]
fn property_the_cache_equals_hash_world_after_random_edits() {
    let r = registry();
    let mut reused = 0;
    for seed in 0..60_u64 {
        let mut rng = Pcg32::new(seed, 13);
        // Every tenth world spans several chunks of one archetype.
        let n = if seed % 10 == 0 {
            9000
        } else {
            1 + seed as usize * 4
        };
        let mut world = build(&random_specs(&mut rng, n), false, false);
        let mut cache = HashCache::new();
        for step in 0..60 {
            for _ in 0..rng.next_u32() % 3 {
                random_edit(&mut world, &r, &mut rng);
            }
            // Ticks are not aligned with the hashes: a tick may have several, or none.
            if rng.next_u32().is_multiple_of(2) {
                world.advance_tick();
            }
            if !rng.next_u32().is_multiple_of(4) {
                check(&mut cache, &world, &r, &format!("seed {seed}, step {step}"));
                reused += cache.stats().reused;
            }
        }
    }
    assert!(reused > 1000, "the cache was exercised: {reused}");
}

#[test]
fn the_cache_gives_the_golden_digests_of_version_6() {
    let r = registry();
    let mut cache = HashCache::new();
    assert_eq!(cache.hash(&World::new(), &r), EMPTY_V6);
    assert_eq!(cache.stats(), stats(0, 0));
    let mut w = golden_world();
    for _ in 0..3 {
        assert_eq!(cache.hash(&w, &r), GOLDEN_V6);
        w.advance_tick();
    }
    assert_eq!(cache.stats(), stats(0, 2));
    let first = w.iter_entities().next().unwrap();
    assert!(w.set_enabled::<Hp>(first, false));
    assert_eq!(cache.hash(&w, &r), DISABLED_V6);
}

#[test]
fn the_cache_rehashes_only_the_changed_chunks() {
    let r = registry();
    let (mut w, ids, mut cache) = warm_world(&r);
    check(&mut cache, &w, &r, "unchanged");
    assert_eq!(cache.stats(), stats(0, 3));
    w.get_mut::<Hp>(ids[CHUNK_CAPACITY]).unwrap().value = 99;
    w.advance_tick();
    check(&mut cache, &w, &r, "one chunk written");
    assert_eq!(cache.stats(), stats(1, 2));
    check(&mut cache, &w, &r, "settled again");
    assert_eq!(cache.stats(), stats(0, 3));
    cache.clear();
    check(&mut cache, &w, &r, "cleared");
    assert_eq!(cache.stats(), stats(3, 0));
}

#[test]
fn a_write_after_the_hash_in_the_same_tick_is_seen() {
    let r = registry();
    let (mut w, ids, mut cache) = warm_world(&r);
    let mut seen = vec![check(&mut cache, &w, &r, "before")];
    for value in 10..13 {
        w.get_mut::<Hp>(ids[0]).unwrap().value = value;
        seen.push(check(&mut cache, &w, &r, "written in the tick of the hash"));
        assert_eq!(cache.stats(), stats(1, 2));
    }
    // The last write and its hash share a tick, so the first hash of the next tick rehashes.
    w.advance_tick();
    assert_eq!(check(&mut cache, &w, &r, "next tick"), seen[3]);
    assert_eq!(cache.stats(), stats(1, 2));
    check(&mut cache, &w, &r, "settled");
    assert_eq!(cache.stats(), stats(0, 3));
    seen.dedup();
    assert_eq!(seen.len(), 4, "four different states");
}

type Edit = fn(&mut World, &[Entity], &TypeRegistry);

#[test]
fn every_write_path_of_the_world_is_seen_by_the_cache() {
    let paths: [(&str, Edit); 19] = [
        ("get_mut", |w, e, _| {
            w.get_mut::<Hp>(e[5]).unwrap().value = 8;
        }),
        ("insert over a value", |w, e, _| {
            assert!(w.insert(e[5], Hp { value: 8 }));
        }),
        ("insert a new component", |w, e, _| {
            assert!(w.insert(e[5], Mana { value: 8 }));
        }),
        ("remove a component", |w, e, _| {
            assert!(w.remove::<Hp>(e[5]));
        }),
        ("remove every component", |w, e, _| {
            assert!(w.remove::<Hp>(e[5]) && w.remove::<Pos>(e[5]));
        }),
        ("despawn", |w, e, _| {
            assert!(w.despawn(e[5]));
        }),
        ("despawn the last row", |w, e, _| {
            assert!(w.despawn(e[e.len() - 1]));
        }),
        ("despawn a whole chunk", |w, e, _| {
            for entity in &e[..CHUNK_CAPACITY] {
                assert!(w.despawn(*entity));
            }
        }),
        ("despawn and reuse the slot", |w, e, _| {
            assert!(w.despawn(e[e.len() - 1]));
            w.spawn((Pos { x: 0.0, y: 1.0 }, Hp { value: 3 })).unwrap();
        }),
        ("spawn", |w, _, _| {
            w.spawn((Pos::default(), Hp::default())).unwrap();
        }),
        ("spawn_batch", |w, _, _| {
            w.spawn_batch([(Mana { value: 1 },)]).unwrap();
        }),
        ("spawn_bulk", |w, _, _| {
            w.spawn_bulk(vec![(Hp::default(), Pos::default())]).unwrap();
        }),
        ("a mutable query", |w, _, _| {
            w.for_each::<(&mut Hp,)>(|_, (hp,)| hp.value += 1).unwrap();
        }),
        ("a mutable query over disabled rows", |w, _, _| {
            w.for_each_chunk_with_disabled::<(&mut Hp,)>(|_, (hp,)| hp[0].value += 1)
                .unwrap();
        }),
        ("a part of the world", |w, _, _| {
            let access = Access::new().writes::<Hp>();
            let mut parts = w.split([&access]).unwrap();
            parts[0]
                .for_each::<(&mut Hp,)>(|_, (hp,)| hp.value += 1)
                .unwrap();
        }),
        ("set_enabled", |w, e, _| {
            assert!(w.set_enabled::<Hp>(e[5], false));
        }),
        ("a reflected path", |w, e, r| {
            r.set_component_path(w, e[5], "Pos", "y", &Value::Float(9.0))
                .unwrap();
        }),
        ("a reflected removal", |w, e, r| {
            r.remove_component(w, e[5], "Hp").unwrap();
        }),
        ("a reflected enable mark", |w, e, r| {
            r.set_component_enabled(w, e[5], "Pos", false).unwrap();
        }),
    ];
    let r = registry();
    for (name, edit) in paths {
        let (mut w, ids, mut cache) = warm_world(&r);
        let before = check(&mut cache, &w, &r, name);
        edit(&mut w, &ids, &r);
        let after = check(&mut cache, &w, &r, name);
        assert_ne!(before, after, "{name} is a change of state");
        w.advance_tick();
        assert_eq!(check(&mut cache, &w, &r, name), after, "{name}, next tick");
    }
}

#[test]
fn an_archetype_move_keeps_the_hash_a_level_move_does_not_and_the_cache_follows_both() {
    let r = registry();
    let (mut w, ids, mut cache) = warm_world(&r);
    let before = check(&mut cache, &w, &r, "before");
    // An unregistered component moves the entity to another archetype; the hash cannot see it.
    assert!(w.insert(ids[7], Secret { n: 1 }));
    assert_eq!(check(&mut cache, &w, &r, "another archetype"), before);
    assert_eq!(cache.stats(), stats(2, 2));
    assert!(w.set_lod(&LevelWriter::claim(), ids[9], SimLod::Dormant));
    assert_ne!(check(&mut cache, &w, &r, "another level"), before);
    assert!(w.set_lod(&LevelWriter::claim(), ids[9], SimLod::Active));
    assert!(w.remove::<Secret>(ids[7]));
    assert_eq!(check(&mut cache, &w, &r, "and back"), before);
}

#[test]
fn an_enable_mark_rehashes_its_chunk_and_an_unchanged_mark_does_not() {
    let r = registry();
    let (mut w, ids, mut cache) = warm_world(&r);
    let plain = check(&mut cache, &w, &r, "plain");
    assert!(w.set_enabled::<Hp>(ids[0], false));
    let one = check(&mut cache, &w, &r, "one mark");
    assert_eq!(cache.stats(), stats(1, 2));
    // The mark is a write of this tick, so its chunk is known again once the tick has passed.
    w.advance_tick();
    assert_eq!(check(&mut cache, &w, &r, "the next tick"), one);
    assert_eq!(cache.stats(), stats(1, 2));
    check(&mut cache, &w, &r, "the same mark");
    assert_eq!(cache.stats(), stats(0, 3));
    // As many marks as before, on another row and then on another component.
    assert!(w.set_enabled::<Hp>(ids[0], true) && w.set_enabled::<Hp>(ids[1], false));
    let other_row = check(&mut cache, &w, &r, "another row");
    assert!(w.set_enabled::<Hp>(ids[1], true) && w.set_enabled::<Pos>(ids[1], false));
    let other_type = check(&mut cache, &w, &r, "another component");
    assert!(w.set_enabled::<Pos>(ids[1], true));
    assert_eq!(check(&mut cache, &w, &r, "no mark"), plain);
    let mut states = vec![plain, one, other_row, other_type];
    states.sort_unstable();
    states.dedup();
    assert_eq!(states.len(), 4);
}

#[test]
fn entities_without_components_are_always_rehashed() {
    // Their chunk has no column, so no change tick tells a spawn or a despawn apart.
    let r = registry();
    let mut w = World::new();
    let ids: Vec<Entity> = (0..3)
        .map(|_| {
            let e = w.spawn((Secret { n: 0 },)).unwrap();
            w.remove::<Secret>(e);
            e
        })
        .collect();
    let mut cache = HashCache::new();
    w.advance_tick();
    let three = check(&mut cache, &w, &r, "three");
    w.advance_tick();
    assert!(w.despawn(ids[1]));
    w.advance_tick();
    assert_ne!(check(&mut cache, &w, &r, "two"), three);
    assert_eq!(cache.stats(), stats(1, 0));
}

#[test]
fn a_restored_or_replaced_world_clears_the_cache() {
    let r = registry();
    let (mut w, _, mut cache) = warm_world(&r);
    // The same layout, ticks and entities with other values: only the generation tells.
    let mut other = World::new();
    other
        .spawn_batch(
            (0..2 * CHUNK_CAPACITY + CHUNK_CAPACITY / 2).map(|_| (Pos::default(), Hp::default())),
        )
        .unwrap();
    other.advance_tick();
    drop(w.replace(other));
    check(&mut cache, &w, &r, "replaced");
    assert_eq!(cache.stats(), stats(3, 0));

    let mut source = World::new();
    let e = source.spawn((Hp { value: 1 },)).unwrap();
    source.advance_tick();
    let mut cache = HashCache::new();
    check(&mut cache, &source, &r, "source");
    let mut restored = World::new();
    restored
        .restore_allocator(source.allocator_state())
        .unwrap();
    assert!(restored.insert(e, Hp { value: 2 }));
    restored.advance_tick();
    check(&mut cache, &restored, &r, "restored");
    assert_eq!(cache.stats().reused, 0);
}

#[test]
fn a_tick_set_back_clears_the_cache() {
    let r = registry();
    let (mut w, ids, mut cache) = warm_world(&r);
    // Back to the tick of the spawns: the write leaves the change tick as it was.
    w.set_tick(0);
    w.get_mut::<Hp>(ids[0]).unwrap().value = 77;
    check(&mut cache, &w, &r, "set back");
    assert_eq!(cache.stats(), stats(3, 0));
    // Back and forward between two hashes: the change tick itself went down.
    w.set_tick(20);
    w.get_mut::<Hp>(ids[0]).unwrap().value = 78;
    w.set_tick(30);
    check(&mut cache, &w, &r, "at 30");
    w.set_tick(5);
    w.get_mut::<Hp>(ids[0]).unwrap().value = 79;
    w.set_tick(30);
    check(&mut cache, &w, &r, "back and forward");
    assert_eq!(cache.stats(), stats(3, 0));
}

#[test]
fn another_registry_clears_the_cache() {
    /// A component type registered under the name `Hp` too.
    mod other {
        #[derive(Debug, Default, Clone)]
        pub struct Hp {
            pub value: u32,
        }
        atlas_reflect::reflect!(Hp { value: u32 });
    }
    let (w, _, mut cache) = warm_world(&registry());
    let mut small = TypeRegistry::new();
    small.register_component::<Pos>().unwrap();
    check(&mut cache, &w, &small, "fewer names");
    assert_eq!(cache.stats(), stats(3, 0));
    let mut same_name = TypeRegistry::new();
    same_name.register_component::<Pos>().unwrap();
    same_name.register_component::<other::Hp>().unwrap();
    check(&mut cache, &w, &same_name, "the world has no such `Hp`");
    assert_eq!(cache.stats(), stats(3, 0));
    let mut real = TypeRegistry::new();
    real.register_component::<Pos>().unwrap();
    real.register_component::<Hp>().unwrap();
    check(&mut cache, &w, &real, "the same name, another type");
    assert_eq!(cache.stats(), stats(3, 0));
    let mut plain = TypeRegistry::new();
    plain.register_component::<Pos>().unwrap();
    plain.register::<Hp>().unwrap();
    check(
        &mut cache,
        &w,
        &plain,
        "a registered type that is no component",
    );
    assert_eq!(cache.stats(), stats(3, 0));
}

#[test]
fn the_cache_gives_the_same_value_on_1_2_4_8_threads() {
    let r = registry();
    let run = |threads: usize| {
        let jobs = JobSystem::new(threads).unwrap();
        let (mut w, _, mut cache) = warm_world(&r);
        let mut hashes = Vec::new();
        for _ in 0..4 {
            w.par_for_each_chunk::<(&mut Pos, &Hp)>(&jobs, |_, (pos, hp)| {
                for (p, h) in pos.iter_mut().zip(hp) {
                    p.x += p.y * f64::from(h.value);
                }
            })
            .unwrap();
            w.advance_tick();
            hashes.push(check(&mut cache, &w, &r, "a parallel query"));
        }
        hashes
    };
    let one = run(1);
    for threads in [2, 4, 8] {
        assert_eq!(run(threads), one, "{threads} threads");
    }
}
