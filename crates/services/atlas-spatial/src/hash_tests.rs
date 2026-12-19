//! Tests of `hash`.

#![expect(clippy::float_cmp, reason = "the compared values are exact")]

use crate::test_real::real;
use atlas_math::Real;
use proptest::prelude::*;

use super::SpatialHash;
use crate::BoxN;

fn hash2(points: &[[Real; 2]], cell: Real) -> SpatialHash<2, usize> {
    let mut h = SpatialHash::new(cell).unwrap();
    for (i, p) in points.iter().enumerate() {
        h.insert(i, *p);
    }
    h
}

fn sorted(mut v: Vec<usize>) -> Vec<usize> {
    v.sort_unstable();
    v
}

#[test]
fn the_cell_size_must_be_positive_and_finite() {
    for bad in [0.0, -1.0, Real::NAN, Real::INFINITY] {
        let error = SpatialHash::<2, u32>::new(bad).err().unwrap();
        assert_eq!(error.code().to_string(), "ATL-SPATIAL-0001", "{bad}");
    }
    assert_eq!(SpatialHash::<3, u32>::new(2.5).unwrap().cell_size(), 2.5);
}

#[test]
fn insert_len_and_clear() {
    let mut h = hash2(&[[0.0, 0.0], [1.0, 1.0]], 1.0);
    assert_eq!(h.len(), 2);
    assert!(!h.is_empty());
    h.clear();
    assert!(h.is_empty());
    let mut out = Vec::new();
    h.query_radius([0.0, 0.0], 10.0, &mut out);
    assert!(out.is_empty());
    h.insert(7, [3.0, 3.0]);
    h.query_radius([3.0, 3.0], 0.5, &mut out);
    assert_eq!(out, [7]);
}

#[test]
fn radius_queries_include_the_boundary_and_handle_negative_coordinates() {
    let h = hash2(
        &[
            [0.0, 0.0],
            [3.0, 4.0],
            [-3.0, -4.0],
            [3.1, 4.0],
            [-1.0, 0.0],
        ],
        2.0,
    );
    let mut out = Vec::new();
    h.query_radius([0.0, 0.0], 5.0, &mut out);
    assert_eq!(
        sorted(out),
        [0, 1, 2, 4],
        "(3,4) is exactly 5 away; (3.1,4) is not"
    );
}

#[test]
fn points_exactly_on_cell_edges_are_found_from_either_side() {
    let h = hash2(&[[2.0, 2.0], [-2.0, -2.0], [0.0, 0.0]], 2.0);
    let mut out = Vec::new();
    h.query_radius([1.999, 1.999], 0.01, &mut out);
    assert_eq!(out, [0]);
    out.clear();
    h.query_radius([-2.001, -2.001], 0.01, &mut out);
    assert_eq!(out, [1]);
}

#[test]
fn box_queries_return_the_points_inside() {
    let h = hash2(&[[0.0, 0.0], [5.0, 5.0], [2.0, 3.0], [-4.0, 1.0]], 3.0);
    let mut out = Vec::new();
    h.query_box(&BoxN::new([-1.0, -1.0], [5.0, 3.0]), &mut out);
    assert_eq!(sorted(out), [0, 2]);
}

#[test]
fn a_radius_much_larger_than_the_cells_still_works() {
    let h = hash2(&[[0.0, 0.0], [1000.0, 0.0], [0.0, -1000.0]], 0.5);
    let mut out = Vec::new();
    h.query_radius([0.0, 0.0], 2000.0, &mut out);
    assert_eq!(sorted(out), [0, 1, 2]);
}

#[test]
fn nearest_k_orders_by_distance_then_insertion_and_respects_limits() {
    let h = hash2(&[[3.0, 0.0], [1.0, 0.0], [-1.0, 0.0], [10.0, 0.0]], 1.0);
    let near: Vec<_> = h
        .nearest_k([0.0, 0.0], 3, Real::INFINITY)
        .into_iter()
        .map(|(i, _)| i)
        .collect();
    assert_eq!(near, [1, 2, 0], "ties (1 and -1) keep insertion order");
    let all = h.nearest_k([0.0, 0.0], 99, Real::INFINITY);
    assert_eq!(all.len(), 4);
    assert_eq!(all[3].0, 3);
    assert_eq!(h.nearest_k([0.0, 0.0], 0, Real::INFINITY).len(), 0);
    let limited = h.nearest_k([0.0, 0.0], 4, 3.5);
    assert_eq!(
        limited.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
        [1, 2, 0]
    );
    assert!((limited[2].1 - 3.0).abs() < 1e-9);
    assert!(hash2(&[], 1.0)
        .nearest_k([0.0, 0.0], 3, Real::INFINITY)
        .is_empty());
}

#[test]
fn results_do_not_depend_on_anything_but_the_inserted_data() {
    let points: Vec<[Real; 3]> = (0..200_u32)
        .map(|i| [real(i % 17), real(i % 13), real(i % 7)])
        .collect();
    let build = || {
        let mut h = SpatialHash::<3, u32>::new(3.0).unwrap();
        for (i, p) in points.iter().enumerate() {
            h.insert(u32::try_from(i).unwrap(), *p);
        }
        h
    };
    let (a, b) = (build(), build());
    let (mut ra, mut rb) = (Vec::new(), Vec::new());
    a.query_radius([8.0, 6.0, 3.0], 5.0, &mut ra);
    b.query_radius([8.0, 6.0, 3.0], 5.0, &mut rb);
    assert_eq!(ra, rb);
    assert!(!ra.is_empty());
}

fn grid_hash() -> SpatialHash<2, usize> {
    let points: Vec<[Real; 2]> = (0..400_u32)
        .map(|i| [real(i % 20) * 1.5, real(i / 20) * 1.5])
        .collect();
    hash2(&points, 3.0)
}

fn queries() -> Vec<[Real; 2]> {
    (0..1000_u32)
        .map(|i| [real(i % 31), real(i % 29)])
        .collect()
}

#[test]
fn radius_batches_equal_the_single_queries_for_any_thread_count() {
    let h = grid_hash();
    let centers = queries();
    let expected: Vec<Vec<usize>> = centers
        .iter()
        .map(|c| {
            let mut out = Vec::new();
            h.query_radius(*c, 4.0, &mut out);
            out
        })
        .collect();
    for threads in [1, 2, 8] {
        let jobs = atlas_jobs::JobSystem::new(threads).unwrap();
        let batch = h.query_radius_batch(&jobs, &centers, 4.0);
        assert_eq!(batch.len(), centers.len());
        for (i, want) in expected.iter().enumerate() {
            assert_eq!(
                batch.results(i),
                want.as_slice(),
                "query {i} with {threads} threads"
            );
        }
    }
}

#[test]
fn large_unordered_batches_keep_the_order_of_the_queries() {
    let h = grid_hash();
    // More queries than the per-cell sorting threshold, in a spatially chaotic order.
    let centers: Vec<[Real; 2]> = (0..6000_u32)
        .map(|i| {
            let k = i.wrapping_mul(2_654_435_761);
            [real(k % 53) - 10.0, real((k >> 8) % 47) - 10.0]
        })
        .collect();
    for threads in [1, 8] {
        let jobs = atlas_jobs::JobSystem::new(threads).unwrap();
        let radius = h.query_radius_batch(&jobs, &centers, 3.5);
        let nearest = h.nearest_k_batch(&jobs, &centers, 2, Real::INFINITY);
        assert_eq!(radius.len(), centers.len());
        for (i, c) in centers.iter().enumerate() {
            let mut single = Vec::new();
            h.query_radius(*c, 3.5, &mut single);
            assert_eq!(
                radius.results(i),
                single.as_slice(),
                "query {i}, {threads} threads"
            );
            assert_eq!(
                nearest.results(i),
                h.nearest_k(*c, 2, Real::INFINITY).as_slice()
            );
        }
    }
}

#[test]
fn batch_offsets_are_monotonic_and_cover_all_items() {
    let h = grid_hash();
    let jobs = atlas_jobs::JobSystem::new(3).unwrap();
    let batch = h.query_radius_batch(&jobs, &queries(), 2.0);
    assert!(batch.offsets.windows(2).all(|w| w[0] <= w[1]));
    assert_eq!(batch.offsets.len(), batch.len() + 1);
    assert_eq!(*batch.offsets.last().unwrap() as usize, batch.items.len());
}

#[test]
fn empty_batches_and_nearest_batches_work() {
    let h = grid_hash();
    let jobs = atlas_jobs::JobSystem::new(2).unwrap();
    let empty = h.query_radius_batch(&jobs, &[], 1.0);
    assert_eq!((empty.len(), empty.items.len()), (0, 0));
    let centers = queries();
    let batch = h.nearest_k_batch(&jobs, &centers, 3, Real::INFINITY);
    for (i, c) in centers.iter().enumerate() {
        assert_eq!(
            batch.results(i),
            h.nearest_k(*c, 3, Real::INFINITY).as_slice()
        );
    }
}

fn points_strategy<const D: usize>() -> impl Strategy<Value = Vec<[Real; D]>> {
    proptest::collection::vec(
        proptest::array::uniform::<_, D>(-50.0..(50.0 as Real)),
        0..120,
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn radius_matches_brute_force_in_2d(
        points in points_strategy::<2>(),
        cell in 0.5..(20.0 as Real),
        center in proptest::array::uniform2(-60.0..(60.0 as Real)),
        radius in 0.0..(80.0 as Real),
    ) {
        let h = hash2(&points, cell);
        let mut got = Vec::new();
        h.query_radius(center, radius, &mut got);
        let expected: Vec<usize> = (0..points.len())
            .filter(|&i| {
                let d: Real = (0..2).map(|k| (points[i][k] - center[k]).powi(2)).sum();
                d <= radius * radius
            })
            .collect();
        prop_assert_eq!(sorted(got), expected);
    }

    #[test]
    fn radius_and_box_match_brute_force_in_3d(
        points in points_strategy::<3>(),
        cell in 0.5..(20.0 as Real),
        center in proptest::array::uniform3(-60.0..(60.0 as Real)),
        radius in 0.0..(80.0 as Real),
    ) {
        let mut h = SpatialHash::<3, usize>::new(cell).unwrap();
        for (i, p) in points.iter().enumerate() {
            h.insert(i, *p);
        }
        let mut got = Vec::new();
        h.query_radius(center, radius, &mut got);
        let expected: Vec<usize> = (0..points.len())
            .filter(|&i| {
                let d: Real = (0..3).map(|k| (points[i][k] - center[k]).powi(2)).sum();
                d <= radius * radius
            })
            .collect();
        prop_assert_eq!(sorted(got), expected);
        let b = BoxN::from_center_half(center, [radius * 0.5; 3]);
        let mut in_box = Vec::new();
        h.query_box(&b, &mut in_box);
        let expected_box: Vec<usize> = (0..points.len()).filter(|&i| b.contains_point(points[i])).collect();
        prop_assert_eq!(sorted(in_box), expected_box);
    }

    #[test]
    fn nearest_k_matches_brute_force(
        points in points_strategy::<2>(),
        cell in 0.5..(20.0 as Real),
        center in proptest::array::uniform2(-60.0..(60.0 as Real)),
        k in 0_usize..10,
        max_dist in prop_oneof![Just(Real::INFINITY), 1.0..(100.0 as Real)],
    ) {
        let h = hash2(&points, cell);
        let got = h.nearest_k(center, k, max_dist);
        let mut all: Vec<(usize, Real)> = points.iter().enumerate()
            .map(|(i, p)| (i, (0..2).map(|a| (p[a] - center[a]).powi(2)).sum::<Real>().sqrt()))
            .filter(|(_, d)| *d <= max_dist)
            .collect();
        all.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        all.truncate(k);
        prop_assert_eq!(got.len(), all.len());
        for (g, e) in got.iter().zip(&all) {
            prop_assert_eq!(g.0, e.0);
            prop_assert!((g.1 - e.1).abs() < 1e-9);
        }
    }
}
