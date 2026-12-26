//! The fast paths of the world hash (typed column digests, chunks on the job threads) against
//! their oracle: the format computed one entity and one field at a time through the reflection.

use std::collections::BTreeMap;

use atlas_ecs::{LevelWriter, SimLod, World};
use atlas_jobs::{JobSystem, Perturbation};
use atlas_math::Pcg32;
use atlas_reflect::{reflect, TypeRegistry, WordDigest};

use super::{build, random_specs, registry, Hp, Pos};
use crate::hash::{finalize, MIX};
use crate::{hash_world, HashCache, StateHasher};

/// A component with every kind of value the reflection streams.
#[derive(Debug, Default, Clone)]
struct Rich {
    byte: u8,
    short: i16,
    wide: u64,
    narrow: f32,
    real: f64,
    flag: bool,
    text: String,
    maybe: Option<f64>,
    nested: Pos,
    list: Vec<Pos>,
}
reflect!(Rich {
    byte: u8,
    short: i16,
    wide: u64,
    narrow: f32,
    real: f64,
    flag: bool,
    text: String,
    maybe: Option<f64>,
    nested: Pos,
    list: Vec<Pos>
});

/// Floats with a canonical form, and ordinary ones.
fn float(rng: &mut Pcg32) -> f64 {
    match rng.next_u32() % 6 {
        0 => f64::from_bits(f64::NAN.to_bits() ^ u64::from(rng.next_u32() % 9)),
        1 => -0.0,
        2 => f64::NEG_INFINITY,
        _ => rng.next_f64() - 0.5,
    }
}

fn pos(rng: &mut Pcg32) -> Pos {
    Pos {
        x: float(rng),
        y: float(rng),
    }
}

fn rich(rng: &mut Pcg32) -> Rich {
    Rich {
        byte: rng.next_u32().to_le_bytes()[0],
        short: -i16::from(rng.next_u32().to_le_bytes()[0]),
        wide: rng.next_u64(),
        narrow: float(rng) as f32,
        real: float(rng),
        flag: rng.next_u32().is_multiple_of(2),
        text: "nineteen characters"[..rng.next_u32() as usize % 20].into(),
        maybe: rng.next_u32().is_multiple_of(2).then(|| float(rng)),
        nested: pos(rng),
        list: (0..rng.next_u32() % 4).map(|_| pos(rng)).collect(),
    }
}

fn rich_registry() -> TypeRegistry {
    let mut r = registry();
    r.register_component::<Rich>().unwrap();
    r
}

/// Several archetypes of several chunks in the large ones, with disabled components in half, every
/// level in a third and a period of its own in a quarter.
fn random_world(seed: u64) -> World {
    let mut rng = Pcg32::new(seed, 17);
    let n = [0, 1, 40, 700, 13_000][(seed % 5) as usize];
    let mut world = build(&random_specs(&mut rng, n), false, seed.is_multiple_of(3));
    if seed.is_multiple_of(4) {
        world.set_lod_period(SimLod::Statistical, 9).unwrap();
    }
    let ids: Vec<_> = world.iter_entities().collect();
    for entity in ids {
        if seed % 3 == 1 {
            let lod = SimLod::ALL[rng.next_u32() as usize % SimLod::COUNT];
            assert!(world.set_lod(&LevelWriter::claim(), entity, lod));
        }
        if rng.next_u32().is_multiple_of(3) {
            assert!(world.insert(entity, rich(&mut rng)));
        }
        if seed.is_multiple_of(2) && rng.next_u32().is_multiple_of(5) {
            world.set_enabled::<Hp>(entity, false);
            world.set_enabled::<Rich>(entity, false);
        }
    }
    world
}

/// World hash version 6 written from its definition (the documentation of `world_hash`), with
/// every field read through `dyn Reflect` and `dyn ValueSink`.
fn reflected_hash(world: &World, registry: &TypeRegistry) -> u64 {
    type Sums = (u64, u64, u64);
    let add = |sums: &mut Sums, contribution: u64| {
        sums.0 += 1;
        sums.1 = sums.1.wrapping_add(contribution);
        sums.2 = sums.2.wrapping_add(finalize(contribution ^ MIX));
    };
    let mut entities = Sums::default();
    let mut columns: BTreeMap<&str, Sums> = BTreeMap::new();
    for entity in world.iter_entities() {
        let k = finalize((u64::from(entity.index()) << 32) | u64::from(entity.generation()));
        let level = world.lod_of(entity).unwrap().index() as u64;
        let level_mark = u64::from_be_bytes(*b"simlevel") + level;
        add(
            &mut entities,
            if level == 0 {
                k
            } else {
                finalize(k ^ level_mark)
            },
        );
        registry.for_each_component(world, entity, |name, component| {
            let mut digest = WordDigest::new(atlas_math::fnv1a64(name.as_bytes()));
            component.visit(&mut digest);
            let mut z = digest.finish().wrapping_add(k);
            if !registry.is_component_enabled(world, entity, name).unwrap() {
                z ^= super::super::DISABLED;
            }
            add(columns.entry(name).or_default(), finalize(z));
        });
    }
    let mut hasher = StateHasher::new();
    hasher.write_u64(6);
    for period in world.lod_periods() {
        hasher.write_u64(u64::from(period));
    }
    for word in [entities.0, entities.1, entities.2, columns.len() as u64] {
        hasher.write_u64(word);
    }
    for (name, sums) in columns {
        for word in [atlas_math::fnv1a64(name.as_bytes()), sums.0, sums.1, sums.2] {
            hasher.write_u64(word);
        }
    }
    hasher.finish()
}

#[test]
fn typed_digest_equals_reflected_visit() {
    let r = rich_registry();
    let mut rows = 0;
    for seed in 0..30 {
        let world = random_world(seed);
        assert_eq!(
            hash_world(&world, &r),
            reflected_hash(&world, &r),
            "seed {seed}"
        );
        // Column by column: the digest of a row is that of its value, in row order.
        let mut digests = vec![1, 2, 3];
        r.for_each_chunk(&world, |entities, columns| {
            for column in columns {
                column.digests(seed, &mut digests);
                assert_eq!(digests.len(), entities.len(), "{}", column.name);
                for (row, digest) in digests.iter().enumerate() {
                    let mut one = WordDigest::new(seed);
                    column.get(row).unwrap().visit(&mut one);
                    assert_eq!(*digest, one.finish(), "seed {seed}, {} {row}", column.name);
                    rows += 1;
                }
            }
        });
    }
    assert!(rows > 100_000, "the worlds have rows: {rows}");
}

#[test]
fn parallel_hash_equals_serial_hash_on_1_2_4_8_threads() {
    let r = rich_registry();
    let pools: Vec<JobSystem> = [1, 2, 4, 8]
        .into_iter()
        .flat_map(|threads| {
            [
                JobSystem::new(threads).unwrap(),
                JobSystem::with_perturbation(threads, Perturbation::Reverse).unwrap(),
            ]
        })
        .collect();
    for seed in 0..20 {
        let world = random_world(seed);
        let serial = hash_world(&world, &r);
        assert_eq!(HashCache::new().hash(&world, &r), serial);
        for jobs in &pools {
            assert_eq!(
                super::super::hash_world_from(Some((jobs, 0)), &world, &r),
                serial,
                "seed {seed}, {} threads, {:?}",
                jobs.threads(),
                jobs.perturbation()
            );
        }
    }
}
