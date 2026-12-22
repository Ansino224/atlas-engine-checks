//! Tests of `update`: a parallel query over the changed chunks that marks only those it wrote.

use std::any::TypeId;

use atlas_jobs::{JobSystem, Perturbation};

use crate::{Entity, World, CHUNK_CAPACITY};

#[derive(Debug, Clone, Copy, PartialEq)]
struct Pos(f64);
#[derive(Debug, Clone, Copy, PartialEq)]
struct Sum(f64);

/// Two full chunks and a third with five entities, all written at tick 0; the world is at tick 5.
fn world() -> (World, Vec<Entity>) {
    let mut w = World::new();
    let count = 2 * CHUNK_CAPACITY + 5;
    let entities = w
        .spawn_batch((0..count).map(|i| (Pos(i as f64), Sum(0.0))))
        .unwrap();
    w.set_tick(5);
    (w, entities)
}

fn tick_of<T: 'static>(w: &World, entity: Entity) -> u64 {
    w.changed_tick_id(entity, TypeId::of::<T>()).unwrap()
}

#[test]
fn only_the_changed_chunks_are_given_and_only_the_written_ones_are_marked() {
    for threads in [1, 2, 4, 8] {
        let jobs = JobSystem::with_perturbation(threads, Perturbation::Reverse).unwrap();
        let (mut w, e) = world();
        w.get_mut::<Pos>(e[0]).unwrap().0 = 1.0;
        w.get_mut::<Pos>(e[CHUNK_CAPACITY]).unwrap().0 = 2.0;
        w.set_tick(6);
        // The chunk that starts with 1.0 is written, the one that starts with 2.0 only looked at.
        let firsts = w
            .par_update_chunks_changed::<(&Pos, &mut Sum), Pos, _>(&jobs, 5, |entities, (p, s)| {
                assert_eq!((entities.len(), p.len()), (CHUNK_CAPACITY, s.len()));
                let writes = p[0] == Pos(1.0);
                if writes {
                    s[3] = Sum(7.0);
                }
                (writes, p[0].0)
            })
            .unwrap();
        assert_eq!(firsts, [1.0, 2.0], "in chunk order, {threads} threads");
        assert_eq!(w.get::<Sum>(e[3]), Some(&Sum(7.0)));
        assert_eq!(tick_of::<Sum>(&w, e[0]), 6);
        assert_eq!(tick_of::<Sum>(&w, e[CHUNK_CAPACITY]), 0);
        assert_eq!(tick_of::<Sum>(&w, e[2 * CHUNK_CAPACITY]), 0);
        // What is only read is never marked.
        assert_eq!(tick_of::<Pos>(&w, e[0]), 5);
    }
}

#[test]
fn a_chunk_cut_by_disabled_rows_is_marked_when_any_of_its_runs_wrote() {
    let jobs = JobSystem::new(2).unwrap();
    let (mut w, e) = world();
    w.set_enabled::<Pos>(e[2], false);
    let runs = w
        .par_update_chunks_changed::<(&Pos, &mut Sum), Pos, _>(&jobs, 0, |entities, _| {
            (entities[0] == e[3], entities.len())
        })
        .unwrap();
    assert_eq!(runs, [2, CHUNK_CAPACITY - 3, CHUNK_CAPACITY, 5]);
    assert_eq!(tick_of::<Sum>(&w, e[0]), 5, "its second run wrote");
    assert_eq!(tick_of::<Sum>(&w, e[CHUNK_CAPACITY]), 0);
}

#[test]
fn the_same_component_twice_is_refused_and_nothing_is_marked() {
    let jobs = JobSystem::new(1).unwrap();
    let (mut w, e) = world();
    let twice =
        w.par_update_chunks_changed::<(&Pos, &mut Pos), Pos, _>(&jobs, 0, |_, _| (true, ()));
    assert!(twice.is_err());
    assert_eq!(tick_of::<Pos>(&w, e[0]), 0);
}

#[test]
fn chunk_views_are_the_chunks_with_entities_and_a_disabled_type_is_known() {
    let (mut w, e) = world();
    let sizes: Vec<usize> = w.chunk_views().map(|v| v.entities().len()).collect();
    assert_eq!(sizes, [CHUNK_CAPACITY, CHUNK_CAPACITY, 5]);
    for &entity in &e[2 * CHUNK_CAPACITY..] {
        w.despawn(entity);
    }
    assert_eq!(w.chunk_views().count(), 2);
    assert!(!w.has_disabled::<Pos>());
    w.set_enabled::<Pos>(e[0], false);
    assert!(w.has_disabled::<Pos>());
    assert!(!w.has_disabled::<Sum>());
    w.set_enabled::<Pos>(e[0], true);
    assert!(!w.has_disabled::<Pos>());
}
