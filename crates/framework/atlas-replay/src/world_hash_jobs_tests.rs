//! Tests of the world hash on the job threads: when the threads are used, and that the value and the
//! cache are the same with them and without them.

use std::sync::Mutex;

use atlas_ecs::{Entity, World, CHUNK_CAPACITY};
use atlas_jobs::{JobSystem, Perturbation};
use atlas_reflect::{reflect, TypeRegistry};

use super::{hash_world, hash_world_on, hashed_bytes, in_parts, HashCache, JOBS_FROM_BYTES};

#[derive(Debug, Default, Clone)]
struct Wide {
    a: u64,
    b: f64,
}
reflect!(Wide { a: u64, b: f64 });

/// Present in the world and not registered.
type Unseen = [u64; 16];

fn registry() -> TypeRegistry {
    let mut registry = TypeRegistry::new();
    registry.register_component::<Wide>().unwrap();
    registry
}

/// Five chunks and a bit in two archetypes, after the tick of their spawn.
fn world() -> (World, Vec<Entity>) {
    let mut world = World::new();
    let wide = |i: usize| Wide {
        a: i as u64,
        b: -(i as f64),
    };
    let rows = 4 * CHUNK_CAPACITY + 9;
    let mut ids = world
        .spawn_bulk((0..rows).map(|i| (wide(i),)).collect())
        .unwrap();
    ids.extend(
        world
            .spawn_bulk((0..700).map(|i| (wide(i), [0; 16] as Unseen)).collect())
            .unwrap(),
    );
    world.advance_tick();
    (world, ids)
}

fn pools() -> Vec<JobSystem> {
    let mut pools = Vec::new();
    for threads in [1, 2, 4, 8] {
        pools.push(JobSystem::new(threads).unwrap());
        pools.push(JobSystem::with_perturbation(threads, Perturbation::Reverse).unwrap());
    }
    pools
}

#[test]
fn the_size_counts_identifiers_and_registered_components() {
    let (world, ids) = world();
    assert_eq!(hashed_bytes(&world, &registry()), ids.len() * (8 + 16));
    assert_eq!(hashed_bytes(&world, &TypeRegistry::new()), ids.len() * 8);
}

#[test]
fn the_threads_are_used_from_their_size_on() {
    let jobs = JobSystem::new(4).unwrap();
    let parts_of = |share, bytes| {
        let parts = Mutex::new(Vec::new());
        in_parts(
            share,
            bytes,
            (),
            |p, n| parts.lock().unwrap().push((p, n)),
            |(), ()| (),
        );
        let mut parts = parts.into_inner().unwrap();
        parts.sort_unstable();
        parts
    };
    assert_eq!(parts_of(None, usize::MAX), [(0, 1)]);
    assert_eq!(parts_of(Some((&jobs, 100)), 99), [(0, 1)]);
    let all = [(0, 4), (1, 4), (2, 4), (3, 4)];
    assert_eq!(parts_of(Some((&jobs, 100)), 100), all);
}

#[test]
fn a_kept_hash_is_the_same_on_any_number_of_threads() {
    let r = registry();
    for jobs in &pools() {
        let (mut world, ids) = world();
        let (mut alone, mut shared) = (HashCache::new(), HashCache::new());
        let mut same = |world: &World, what: &str| {
            let expected = hash_world(world, &r);
            assert_eq!(alone.hash(world, &r), expected, "{what}");
            let hash = shared.hash_from(Some((jobs, 0)), world, &r);
            assert_eq!(hash, expected, "{what}, {} threads", jobs.threads());
            assert_eq!(shared.stats(), alone.stats(), "{what}");
            shared.stats().rehashed
        };
        assert_eq!(same(&world, "first"), 6);
        assert_eq!(same(&world, "again"), 0);
        // Changed chunks in the middle, so the places of the stale ones have gaps.
        for at in [CHUNK_CAPACITY, 3 * CHUNK_CAPACITY] {
            world.get_mut::<Wide>(ids[at]).unwrap().a = 77;
        }
        world.advance_tick();
        assert_eq!(same(&world, "two written"), 2);
        assert_eq!(same(&world, "kept"), 0);
        world.set_enabled::<Wide>(ids[2 * CHUNK_CAPACITY], false);
        assert_eq!(same(&world, "one disabled"), 1);
    }
}

#[test]
fn hosts_get_the_same_value_below_and_above_the_size() {
    let r = registry();
    let jobs = JobSystem::new(4).unwrap();
    let rows = JOBS_FROM_BYTES / (8 + 16);
    for rows in [10, rows - 1, rows + CHUNK_CAPACITY] {
        let mut world = World::new();
        world
            .spawn_bulk((0..rows).map(|i| (Wide { a: 1, b: i as f64 },)).collect())
            .unwrap();
        let expected = hash_world(&world, &r);
        assert_eq!(hash_world_on(&jobs, &world, &r), expected);
        assert_eq!(HashCache::new().hash_on(&jobs, &world, &r), expected);
        let compared = HashCache::new().hash_compared_on(&jobs, &world, &r);
        assert_eq!(compared.unwrap(), expected);
    }
}
