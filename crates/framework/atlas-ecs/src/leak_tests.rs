//! A world whose entities come and go keeps the memory of the most it held, no more.

use atlas_memtrack_alloc::flat;

use crate::{Entity, LevelWriter, SimLod, World, CHUNK_CAPACITY};

struct Pos(#[expect(dead_code, reason = "only its room counts")] [f64; 3]);
struct Hot;

/// More than a chunk of entities, made and removed.
fn wave(world: &mut World) -> Vec<Entity> {
    let count = CHUNK_CAPACITY + 10;
    world
        .spawn_batch((0..count).map(|_| (Pos([1.0; 3]),)))
        .unwrap()
}

#[test]
fn waves_larger_than_a_chunk_leave_nothing() {
    let measured = flat(40, World::new, |world| {
        for entity in wave(world) {
            world.despawn(entity);
        }
        world.advance_tick();
    })
    .unwrap();
    println!("waves: {measured}");
}

#[test]
fn waves_that_change_their_components_leave_nothing() {
    let measured = flat(20, World::new, |world| {
        let all = wave(world);
        for entity in &all {
            assert!(world.insert(*entity, Hot));
        }
        for entity in all {
            world.despawn(entity);
        }
        world.advance_tick();
    })
    .unwrap();
    println!("waves of components: {measured}");
}

#[test]
fn waves_that_change_their_level_leave_nothing() {
    let setup = || {
        let mut world = World::new();
        let all = wave(&mut world);
        (world, all)
    };
    let measured = flat(20, setup, |(world, all)| {
        for lod in [SimLod::Simplified, SimLod::Active] {
            for entity in &*all {
                assert!(world.set_lod(&LevelWriter::claim(), *entity, lod));
            }
            assert_eq!(world.lod_of(all[CHUNK_CAPACITY]), Some(lod));
        }
        world.advance_tick();
    })
    .unwrap();
    println!("waves of levels: {measured}");
}

/// Reused room is as good as new: every entity is where it is looked for, and the waves use no
/// more chunks than the first two.
#[test]
fn a_chunk_used_again_holds_its_new_entities() {
    let mut world = World::new();
    for n in 0..5_u32 {
        let all: Vec<Entity> = world
            .spawn_batch((0..CHUNK_CAPACITY as u32 * 2 + 3).map(|i| (i * 10 + n,)))
            .unwrap();
        for (i, entity) in all.iter().enumerate() {
            assert_eq!(world.get::<u32>(*entity), Some(&(i as u32 * 10 + n)));
        }
        assert_eq!(world.iter_entities().count(), all.len());
        assert!(
            world.memory_report().chunks <= 4,
            "{}",
            world.memory_report().chunks
        );
        for entity in all {
            world.despawn(entity);
        }
        assert!(world.is_empty());
    }
}

/// The entities of a world that filled its chunks again, as its queries meet them on `threads`.
fn order(threads: usize) -> Vec<Entity> {
    let mut world = World::new();
    let mut kept = Vec::new();
    for n in 0..4_usize {
        let all = wave(&mut world);
        for (i, entity) in all.into_iter().enumerate() {
            if i % 1000 == n {
                world.set_lod(&LevelWriter::claim(), entity, SimLod::Simplified);
                kept.push(entity);
            } else {
                world.despawn(entity);
            }
        }
    }
    kept.extend(wave(&mut world));
    let jobs = atlas_jobs::JobSystem::new(threads).unwrap();
    let met: Vec<Entity> = world
        .par_map_chunks::<(&Pos,), _>(&jobs, |entities, _| entities.to_vec())
        .unwrap()
        .concat();
    let mut sorted = met.clone();
    sorted.sort_unstable();
    kept.sort_unstable();
    assert!(sorted == kept, "each one once");
    met
}

#[test]
fn chunks_used_again_are_met_in_the_same_order_on_any_threads() {
    let one = order(1);
    for threads in [1, 2, 8] {
        assert!(order(threads) == one, "{threads} threads");
    }
}
