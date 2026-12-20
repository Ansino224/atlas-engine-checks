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

/// Allocated bytes of the columns and identifier lists, and how many of them hold rows.
fn row_bytes(world: &World) -> (usize, usize) {
    let report = world.memory_report();
    (
        report.column_bytes_allocated + report.entity_list_bytes_allocated,
        report.column_bytes_in_use + report.entity_list_bytes_in_use,
    )
}

#[test]
fn spawning_many_takes_the_memory_of_the_rows_and_no_more() {
    let count = u32::try_from(CHUNK_CAPACITY + 5).unwrap();
    let mut batch = World::new();
    batch.spawn_batch(bundles(count)).unwrap();
    let mut bulk = World::new();
    bulk.spawn_bulk(bundles(count)).unwrap();
    for world in [&batch, &bulk] {
        let (allocated, in_use) = row_bytes(world);
        assert_eq!(allocated, in_use, "the last chunk has 5 rows");
    }
}

#[test]
fn an_iterator_with_a_wrong_length_spawns_what_it_gives() {
    struct Claims(std::vec::IntoIter<(Pos, Tag)>, usize);
    impl Iterator for Claims {
        type Item = (Pos, Tag);
        fn next(&mut self) -> Option<(Pos, Tag)> {
            self.0.next()
        }
        fn size_hint(&self) -> (usize, Option<usize>) {
            (self.1, None)
        }
    }
    let count = u32::try_from(CHUNK_CAPACITY + 5).unwrap();
    let mut plain = World::new();
    let expected = plain.spawn_batch(bundles(count)).unwrap();
    for claim in [0, 3, 10 * CHUNK_CAPACITY] {
        let mut world = World::new();
        let claims = Claims(bundles(count).into_iter(), claim);
        assert_eq!(world.spawn_batch(claims).unwrap(), expected);
        assert_eq!(dump(&world), dump(&plain), "claimed {claim}");
        assert!(row_bytes(&world).0 <= 2 * CHUNK_CAPACITY * 32);
    }
}

#[test]
fn a_spawn_that_ends_on_a_chunk_boundary_opens_no_chunk() {
    let full = u32::try_from(CHUNK_CAPACITY).unwrap();
    for count in [0, full, 2 * full] {
        let mut batch = World::new();
        batch.spawn_batch(bundles(count)).unwrap();
        let mut bulk = World::new();
        bulk.spawn_bulk(bundles(count)).unwrap();
        for world in [&batch, &bulk] {
            assert_eq!(world.memory_report().chunks, (count / full) as usize);
        }
    }
}

#[test]
fn a_spawn_past_the_last_identifier_is_refused_and_changes_nothing() {
    #[derive(Clone, Copy)]
    struct Empty;
    let mut world = World::new();
    world.spawn((Tag(7),)).unwrap();
    // Values without size: the list of four thousand million takes no memory.
    let every: Box<[(Empty,)]> = Box::new([(Empty,); u32::MAX as usize]);
    let refused = world.spawn_bulk(every.into_vec()).unwrap_err();
    assert_eq!(refused.code().to_string(), "ATL-ECS-0007", "{refused}");
    assert_eq!((world.len(), world.archetype_count()), (1, 1));
    assert_eq!(world.next_entity(0).index(), 1);
}

#[test]
fn nth_entity_follows_the_storage_order() {
    let mut world = World::new();
    let first = world.spawn_bulk(bundles(9_000)).unwrap();
    world.spawn_bulk(vec![(Tag(1),); 10]).unwrap();
    // The first chunk is emptied and rows of the second are swapped.
    for entity in &first[..CHUNK_CAPACITY + 100] {
        assert!(world.despawn(*entity));
    }
    let order: Vec<_> = world.iter_entities().collect();
    assert_eq!(order.len(), 9_010 - CHUNK_CAPACITY - 100);
    for (nth, entity) in order.iter().enumerate() {
        assert_eq!(world.nth_entity(nth), Some(*entity), "{nth}");
    }
    assert_eq!(world.nth_entity(order.len()), None);
}
