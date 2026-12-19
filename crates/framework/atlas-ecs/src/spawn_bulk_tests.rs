//! Tests of `World::spawn_bulk`.

use crate::{World, CHUNK_CAPACITY};

#[derive(Debug, PartialEq, Clone, Copy)]
struct Pos(f64, f64);
#[derive(Debug, PartialEq, Clone, Copy)]
struct Tag(u32);

fn dump(world: &World) -> Vec<(u32, u32, Pos, Tag)> {
    world
        .iter_entities()
        .map(|e| {
            (
                e.index(),
                e.generation(),
                *world.get::<Pos>(e).unwrap(),
                *world.get::<Tag>(e).unwrap(),
            )
        })
        .collect()
}

fn bundles(n: u32) -> Vec<(Pos, Tag)> {
    (0..n).map(|i| (Pos(f64::from(i), 1.0), Tag(i))).collect()
}

#[test]
fn bulk_spawn_matches_spawn_batch_across_chunk_boundaries() {
    let count = u32::try_from(CHUNK_CAPACITY * 2 + 17).unwrap();
    let mut one = World::new();
    let expected = one.spawn_batch(bundles(count)).unwrap();
    let mut bulk = World::new();
    let ids = bulk.spawn_bulk(bundles(count)).unwrap();
    assert_eq!(ids, expected);
    assert_eq!(dump(&bulk), dump(&one));
    assert_eq!(bulk.archetype_count(), 1);
}

#[test]
fn bulk_spawn_reuses_freed_slots_in_the_same_order() {
    let setup = || {
        let mut w = World::new();
        let ids = w.spawn_batch(bundles(10)).unwrap();
        for i in [2, 7, 3] {
            assert!(w.despawn(ids[i]));
        }
        w
    };
    let mut one = setup();
    let expected = one.spawn_batch(bundles(6)).unwrap();
    let mut bulk = setup();
    assert_eq!(bulk.spawn_bulk(bundles(6)).unwrap(), expected);
    assert_eq!(dump(&bulk), dump(&one));
    assert_eq!(bulk.len(), 13);
}

#[test]
fn bulk_spawn_of_nothing_and_of_a_repeated_component() {
    let mut w = World::new();
    assert!(w.spawn_bulk(Vec::<(Pos, Tag)>::new()).unwrap().is_empty());
    assert!(w.is_empty());
    let error = w
        .spawn_bulk(vec![(Pos(0.0, 0.0), Pos(1.0, 1.0))])
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-ECS-0001");
    assert!(w.is_empty());
}

#[test]
fn bulk_spawn_never_overfills_a_chunk_that_already_has_rows() {
    let mut w = World::new();
    w.spawn_bulk(bundles(10)).unwrap();
    w.spawn_bulk(bundles(u32::try_from(CHUNK_CAPACITY).unwrap()))
        .unwrap();
    let sizes: Vec<usize> = w.archetypes[0]
        .chunks
        .iter()
        .map(|c| c.entities.len())
        .collect();
    assert_eq!(sizes, vec![CHUNK_CAPACITY, 10]);
}
