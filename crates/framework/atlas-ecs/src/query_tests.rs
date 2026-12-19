//! Tests of `query`.

use crate::{Entity, World, CHUNK_CAPACITY};

#[derive(Debug, PartialEq, Clone, Copy)]
struct Pos(f64);
#[derive(Debug, PartialEq, Clone, Copy)]
struct Vel(f64);

fn world_with_mixed_entities() -> World {
    let mut w = World::new();
    for i in 0..3 {
        w.spawn((Pos(f64::from(i)), Vel(10.0))).unwrap();
    }
    for i in 0..2 {
        w.spawn((Pos(100.0 + f64::from(i)),)).unwrap();
    }
    w
}

#[test]
fn query_visits_only_entities_with_every_requested_component() {
    let mut w = world_with_mixed_entities();
    let mut visited = 0;
    w.for_each::<(&Pos, &Vel)>(|_, _| visited += 1).unwrap();
    assert_eq!(visited, 3);
}

#[test]
fn query_spans_several_archetypes() {
    let mut w = world_with_mixed_entities();
    let mut visited = 0;
    w.for_each::<(&Pos,)>(|_, _| visited += 1).unwrap();
    assert_eq!(visited, 5);
}

#[test]
fn mutable_query_changes_components() {
    let mut w = world_with_mixed_entities();
    w.for_each::<(&mut Pos, &Vel)>(|_, (p, v)| p.0 += v.0)
        .unwrap();
    let mut seen = Vec::new();
    w.for_each::<(&Pos, &Vel)>(|_, (p, _)| seen.push(p.0))
        .unwrap();
    seen.sort_by(f64::total_cmp);
    assert_eq!(seen, vec![10.0, 11.0, 12.0]);
}

#[test]
fn for_each_reports_the_entity() {
    let mut w = World::new();
    let a = w.spawn((Pos(1.0),)).unwrap();
    let b = w.spawn((Pos(2.0),)).unwrap();
    let mut found: Vec<Entity> = Vec::new();
    w.for_each::<(&Pos,)>(|e, _| found.push(e)).unwrap();
    found.sort();
    assert_eq!(found, vec![a, b]);
}

#[test]
fn chunk_slices_have_equal_lengths_and_cover_all_entities() {
    let mut w = World::new();
    let n = CHUNK_CAPACITY * 2 + 5;
    w.spawn_batch((0..n).map(|i| (Pos(i as f64), Vel(1.0))))
        .unwrap();
    let (mut chunks, mut total) = (0, 0);
    w.for_each_chunk::<(&mut Pos, &Vel)>(|entities, (p, v)| {
        assert_eq!(entities.len(), p.len());
        assert_eq!(p.len(), v.len());
        chunks += 1;
        total += p.len();
    })
    .unwrap();
    assert_eq!(chunks, 3);
    assert_eq!(total, n);
}

#[test]
fn despawned_entities_are_not_visited() {
    let mut w = World::new();
    let ids: Vec<_> = (0..10)
        .map(|i| w.spawn((Pos(f64::from(i)),)).unwrap())
        .collect();
    w.despawn(ids[0]);
    w.despawn(ids[5]);
    let mut sum = 0.0;
    w.for_each::<(&Pos,)>(|_, (p,)| sum += p.0).unwrap();
    assert!((sum - 40.0).abs() < 1e-9);
}

#[test]
fn requesting_the_same_component_twice_is_an_error() {
    let mut w = world_with_mixed_entities();
    let error = w.for_each::<(&Pos, &mut Pos)>(|_, _| {}).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-ECS-0002");
    assert!(w.for_each_chunk::<(&Pos, &Pos)>(|_, _| {}).is_err());
}

fn run_parallel(threads: usize) -> Vec<f64> {
    let jobs = atlas_jobs::JobSystem::new(threads).unwrap();
    let mut w = World::new();
    let n = CHUNK_CAPACITY * 3 + 17;
    w.spawn_batch((0..n).map(|i| (Pos(i as f64), Vel(0.5))))
        .unwrap();
    w.par_for_each_chunk::<(&mut Pos, &Vel)>(&jobs, |_, (p, v)| {
        for (p, v) in p.iter_mut().zip(v.iter()) {
            p.0 += v.0;
        }
    })
    .unwrap();
    let mut out = Vec::new();
    w.for_each::<(&Pos,)>(|_, (p,)| out.push(p.0)).unwrap();
    out
}

#[test]
fn parallel_chunks_update_every_entity_and_match_any_thread_count() {
    let one = run_parallel(1);
    assert_eq!(one.len(), CHUNK_CAPACITY * 3 + 17);
    assert!(one
        .iter()
        .enumerate()
        .all(|(i, p)| (p - (i as f64 + 0.5)).abs() < 1e-9));
    assert_eq!(one, run_parallel(4));
}

#[test]
fn parallel_query_rejects_duplicate_components() {
    let jobs = atlas_jobs::JobSystem::new(2).unwrap();
    let mut w = world_with_mixed_entities();
    assert!(w
        .par_for_each_chunk::<(&Pos, &mut Pos)>(&jobs, |_, _| {})
        .is_err());
}

/// A float sum whose result depends on the order of the additions: values of very different
/// size, so that a different grouping gives different bits.
fn spread(i: usize) -> f64 {
    let sign = if i.is_multiple_of(3) { -1.0 } else { 1.0 };
    sign * 10_f64.powi(i32::try_from(i % 17).unwrap() - 8) * (1.0 + (i as f64) * 0.37)
}

fn chunk_sum_world() -> World {
    let mut w = World::new();
    let n = CHUNK_CAPACITY * 6 + 123;
    w.spawn_batch((0..n).map(|i| (Pos(spread(i)),))).unwrap();
    w
}

#[test]
fn chunk_outputs_come_back_in_chunk_order_whatever_the_thread_count() {
    for threads in [1, 2, 3, 8] {
        let jobs = atlas_jobs::JobSystem::new(threads).unwrap();
        let mut w = chunk_sum_world();
        let firsts = w
            .par_map_chunks::<(&Pos,), _>(&jobs, |entities, (p,)| (entities.len(), p[0].0))
            .unwrap();
        let mut sequential = Vec::new();
        w.for_each_chunk::<(&Pos,)>(|entities, (p,)| sequential.push((entities.len(), p[0].0)))
            .unwrap();
        assert_eq!(firsts, sequential, "{threads} threads");
        assert_eq!(firsts.len(), 7, "six full chunks and one partial");
    }
}

#[test]
fn a_float_reduction_over_chunks_has_the_same_bits_on_any_thread_count() {
    let reference = {
        let mut w = chunk_sum_world();
        let mut total = 0.0_f64;
        w.for_each_chunk::<(&Pos,)>(|_, (p,)| total += p.iter().map(|x| x.0).sum::<f64>())
            .unwrap();
        total
    };
    for threads in [1, 2, 3, 4, 8, 16] {
        let jobs = atlas_jobs::JobSystem::new(threads).unwrap();
        let mut w = chunk_sum_world();
        let total = w
            .par_reduce_chunks::<(&Pos,), _, _>(
                &jobs,
                0.0_f64,
                |_, (p,)| p.iter().map(|x| x.0).sum::<f64>(),
                |acc, part| acc + part,
            )
            .unwrap();
        assert_eq!(total.to_bits(), reference.to_bits(), "{threads} threads");
    }
}

#[test]
fn reducing_nothing_gives_the_identity_and_duplicate_components_are_refused() {
    let jobs = atlas_jobs::JobSystem::new(2).unwrap();
    let mut empty = World::new();
    let total = empty
        .par_reduce_chunks::<(&Pos,), _, _>(&jobs, 41_u64, |_, _| 1, |a, b| a + b)
        .unwrap();
    assert_eq!(total, 41);
    assert!(empty
        .par_map_chunks::<(&Pos, &mut Pos), _>(&jobs, |_, _| 0)
        .is_err());
    let mut w = world_with_mixed_entities();
    assert!(w
        .par_reduce_chunks::<(&Pos, &Pos), _, _>(&jobs, 0, |_, _| 0, |a, b| a + b)
        .is_err());
}

#[test]
fn the_reduction_folds_left_to_right_not_by_a_tree() {
    let jobs = atlas_jobs::JobSystem::new(4).unwrap();
    let mut w = chunk_sum_world();
    // A non-associative fold: the result only matches the sequential one if the order is
    // exactly chunk 0, 1, 2, ...
    let folded = w
        .par_reduce_chunks::<(&Pos,), _, _>(
            &jobs,
            7_u64,
            |entities, _| entities.len() as u64,
            |acc, n| acc * 31 + n,
        )
        .unwrap();
    let mut sequential = 7_u64;
    w.for_each_chunk::<(&Pos,)>(|entities, _| {
        sequential = sequential * 31 + entities.len() as u64;
    })
    .unwrap();
    assert_eq!(folded, sequential);
}

#[test]
fn empty_world_visits_nothing() {
    let mut w = World::new();
    w.for_each::<(&Pos,)>(|_, _| panic!("no entities")).unwrap();
}
