//! Tests of `system`.

use std::sync::atomic::{AtomicU8, Ordering};

use super::{workers_for, JobSystem};

#[test]
fn worker_count_leaves_room_for_the_main_and_render_threads() {
    // Logical threads of the machine, and the workers it gets: two are kept for the main and
    // the render threads, at least one works, and no more than 16 until measured.
    for (logical, workers) in [
        (0, 1),
        (1, 1),
        (2, 1),
        (3, 1),
        (4, 2),
        (12, 10),
        (18, 16),
        (32, 16),
    ] {
        assert_eq!(workers_for(logical), workers, "{logical} threads");
    }
}

#[test]
fn rejects_zero_threads() {
    assert!(JobSystem::new(0).is_err());
}

#[test]
fn reports_thread_count() {
    assert_eq!(JobSystem::new(3).unwrap().threads(), 3);
}

#[test]
fn parallel_for_visits_every_index_exactly_once() {
    let jobs = JobSystem::new(4).unwrap();
    let hits: Vec<AtomicU8> = (0..1000).map(|_| AtomicU8::new(0)).collect();
    jobs.parallel_for(1000, 37, |range| {
        for i in range {
            hits[i].fetch_add(1, Ordering::Relaxed);
        }
    });
    assert!(hits.iter().all(|h| h.load(Ordering::Relaxed) == 1));
}

#[test]
fn parallel_for_each_mut_updates_every_item_once() {
    let jobs = JobSystem::new(4).unwrap();
    let mut items: Vec<u32> = (0..1000).collect();
    jobs.parallel_for_each_mut(&mut items, |x| *x += 1);
    assert!(items.iter().enumerate().all(|(i, x)| *x == i as u32 + 1));
    let mut empty: Vec<u32> = Vec::new();
    jobs.parallel_for_each_mut(&mut empty, |x| *x += 1);
    assert!(empty.is_empty());
}

fn parallel_sum(values: &[u64]) -> u64 {
    if values.len() <= 4 {
        return values.iter().sum();
    }
    let (left, right) = values.split_at(values.len() / 2);
    let (a, b) = super::join(|| parallel_sum(left), || parallel_sum(right));
    a + b
}

#[test]
fn join_runs_both_closures_and_recursion_inside_the_pool_works() {
    for threads in [1, 4] {
        let jobs = JobSystem::new(threads).unwrap();
        assert_eq!(
            jobs.join(|| 2 + 2, || "x".repeat(3)),
            (4, "xxx".to_string())
        );
        let values: Vec<u64> = (1..=10_000).collect();
        let total = jobs.run(|| parallel_sum(&values));
        assert_eq!(total, 10_000 * 10_001 / 2, "{threads} threads");
    }
}

#[test]
fn parallel_sort_by_key_sorts_like_the_standard_library() {
    let jobs = JobSystem::new(4).unwrap();
    let mut items: Vec<(u32, u32)> = (0..50_000_u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) % 1000, i))
        .collect();
    let mut expected = items.clone();
    expected.sort_unstable();
    jobs.parallel_sort_by_key(&mut items, |&(k, i)| (k, i));
    assert_eq!(items, expected);
    let mut empty: Vec<u32> = Vec::new();
    jobs.parallel_sort_by_key(&mut empty, |&x| x);
    assert!(empty.is_empty());
}

#[test]
fn parallel_for_handles_edge_sizes() {
    let jobs = JobSystem::new(2).unwrap();
    let calls = AtomicU8::new(0);
    jobs.parallel_for(0, 8, |_| {
        calls.fetch_add(1, Ordering::Relaxed);
    });
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    jobs.parallel_for(5, 0, |r| {
        assert_eq!(r.len(), 1); // grano 0 se trata como 1
        calls.fetch_add(1, Ordering::Relaxed);
    });
    assert_eq!(calls.load(Ordering::Relaxed), 5);
    jobs.parallel_for(5, 100, |r| assert_eq!(r, 0..5));
}

fn sum_with(threads: usize) -> f64 {
    let data: Vec<f64> = (0..100_000).map(|i| f64::from(i).sin() * 1e-3).collect();
    JobSystem::new(threads).unwrap().parallel_reduce(
        data.len(),
        256,
        0.0,
        |r| data[r].iter().sum::<f64>(),
        |a, b| a + b,
    )
}

#[test]
fn parallel_reduce_is_bit_identical_across_thread_counts() {
    let one = sum_with(1);
    for threads in [2, 3, 8] {
        assert_eq!(one.to_bits(), sum_with(threads).to_bits());
    }
}

#[test]
fn map_into_matches_a_sequential_map_for_any_thread_count_and_grain() {
    let src: Vec<u64> = (0..10_007).map(|i| i * 2_654_435_761 % 1000).collect();
    let expected: Vec<(usize, u64)> = src
        .iter()
        .enumerate()
        .map(|(i, v)| (i, v * 3 + 1))
        .collect();
    for threads in [1, 2, 5] {
        let jobs = JobSystem::new(threads).unwrap();
        for grain in [1, 7, 256, 100_000] {
            let mut out = vec![(0, 0); src.len()];
            jobs.parallel_map_into(&src, &mut out, grain, |i, v| (i, v * 3 + 1));
            assert_eq!(out, expected, "{threads} threads, grain {grain}");
        }
    }
}

#[test]
fn map_into_handles_empty_and_unequal_lengths_without_touching_the_excess() {
    let jobs = JobSystem::new(2).unwrap();
    let mut none: Vec<u8> = Vec::new();
    jobs.parallel_map_into(&[] as &[u8], &mut none, 4, |_, v| *v);
    assert!(none.is_empty());
    let src = [1_u32, 2, 3];
    let mut longer = [9_u32; 5];
    jobs.parallel_map_into(&src, &mut longer, 2, |_, v| v + 10);
    assert_eq!(
        longer,
        [11, 12, 13, 9, 9],
        "only the shared length is written"
    );
    let mut shorter = [0_u32; 2];
    jobs.parallel_map_into(&src, &mut shorter, 2, |_, v| v + 10);
    assert_eq!(shorter, [11, 12]);
}

#[test]
fn map_into_reuses_the_destination_and_overwrites_it_completely() {
    let jobs = JobSystem::new(3).unwrap();
    let mut out = vec![u32::MAX; 1000];
    let src: Vec<u32> = (0..1000).collect();
    jobs.parallel_map_into(&src, &mut out, 64, |_, v| *v);
    assert!(out.iter().zip(&src).all(|(a, b)| a == b));
    let capacity = out.capacity();
    jobs.parallel_map_into(&src, &mut out, 64, |i, v| *v + u32::try_from(i).unwrap());
    assert!(out
        .iter()
        .enumerate()
        .all(|(i, v)| *v == 2 * u32::try_from(i).unwrap()));
    assert_eq!(out.capacity(), capacity);
}

#[test]
fn parallel_reduce_of_empty_returns_identity() {
    let jobs = JobSystem::new(2).unwrap();
    assert_eq!(jobs.parallel_reduce(0, 4, 42_u32, |_| 1, |a, b| a + b), 42);
}

#[test]
fn run_returns_the_closure_result() {
    assert_eq!(JobSystem::new(2).unwrap().run(|| 7), 7);
}

#[test]
fn parallel_map_returns_every_result_in_order() {
    let src: Vec<u32> = (0..10_007).collect();
    let want: Vec<(usize, u32)> = src.iter().map(|x| (*x as usize, x * 3)).collect();
    for threads in [1, 2, 7] {
        for perturbation in [
            crate::Perturbation::None,
            crate::Perturbation::Reverse,
            crate::Perturbation::Delays(5),
        ] {
            let jobs = JobSystem::with_perturbation(threads, perturbation).unwrap();
            for grain in [0, 1000, 20_000] {
                if grain == 0 && perturbation == crate::Perturbation::Delays(5) {
                    continue;
                }
                let got = jobs.parallel_map(&src, grain, |i, x| (i, x * 3));
                assert_eq!(
                    got, want,
                    "{threads} threads, {perturbation:?}, grain {grain}"
                );
            }
            assert!(jobs.parallel_map(&[] as &[u32], 8, |_, x| *x).is_empty());
        }
    }
}
