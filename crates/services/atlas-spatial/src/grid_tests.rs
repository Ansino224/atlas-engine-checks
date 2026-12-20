//! Tests of `grid`.

#![expect(clippy::float_cmp, reason = "the compared values are exact")]

use crate::test_real::{real, tol};
use atlas_jobs::JobSystem;
use atlas_math::Real;
use proptest::prelude::*;

use super::UniformGrid;
use crate::{BoxN, SpatialHash};

fn domain2() -> BoxN<2> {
    BoxN::new([-50.0, -50.0], [50.0, 50.0])
}

fn grid2(points: &[[Real; 2]], cell: Real) -> UniformGrid<2, usize> {
    let items: Vec<_> = points.iter().copied().enumerate().collect();
    UniformGrid::build(domain2(), cell, &items).unwrap()
}

fn sorted(mut v: Vec<usize>) -> Vec<usize> {
    v.sort_unstable();
    v
}

#[test]
fn invalid_cell_sizes_and_oversized_grids_are_rejected() {
    let none: [(u32, [Real; 2]); 0] = [];
    for bad in [0.0, -1.0, Real::NAN, Real::INFINITY] {
        let error = UniformGrid::build(domain2(), bad, &none).err().unwrap();
        assert_eq!(error.code().to_string(), "ATL-SPATIAL-0001", "{bad}");
    }
    let error = UniformGrid::build(BoxN::new([0.0, 0.0], [1e9, 1e9]), 1.0, &none)
        .err()
        .unwrap();
    assert_eq!(error.code().to_string(), "ATL-SPATIAL-0002");
}

#[test]
fn the_dimensions_cover_the_domain() {
    let g = grid2(&[], 10.0);
    assert_eq!(g.dims(), [10, 10]);
    assert_eq!(g.cell_size(), 10.0);
    assert!(g.is_empty());
    let g = UniformGrid::<1, u8>::build(BoxN::new([0.0], [0.0]), 1.0, &[]).unwrap();
    assert_eq!(g.dims(), [1], "a flat domain still has one cell");
}

#[test]
fn radius_box_and_boundary_queries() {
    let g = grid2(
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
    g.query_radius([0.0, 0.0], 5.0, &mut out);
    assert_eq!(sorted(out), [0, 1, 2, 4], "(3,4) is exactly 5 away");
    let mut in_box = Vec::new();
    g.query_box(&BoxN::new([-1.0, -1.0], [3.0, 4.0]), &mut in_box);
    assert_eq!(sorted(in_box), [0, 1, 4]);
}

#[test]
fn points_outside_the_domain_are_clamped_but_still_found() {
    let g = grid2(&[[500.0, 0.0], [-500.0, -500.0], [0.0, 0.0]], 10.0);
    let mut out = Vec::new();
    g.query_radius([500.0, 0.0], 1.0, &mut out);
    assert_eq!(out, [0]);
    out.clear();
    g.query_box(&BoxN::new([-600.0, -600.0], [-400.0, -400.0]), &mut out);
    assert_eq!(out, [1]);
    out.clear();
    g.query_radius([0.0, 0.0], 1.0, &mut out);
    assert_eq!(out, [2], "far points do not leak into the centre");
}

#[test]
fn nearest_k_breaks_ties_by_insertion_order_even_across_cells() {
    let g = grid2(&[[3.0, 0.0], [1.0, 0.0], [-1.0, 0.0], [10.0, 0.0]], 1.0);
    let near: Vec<_> = g
        .nearest_k([0.0, 0.0], 3, Real::INFINITY)
        .into_iter()
        .map(|(i, _)| i)
        .collect();
    assert_eq!(near, [1, 2, 0]);
    assert!(g.nearest_k([0.0, 0.0], 0, Real::INFINITY).is_empty());
    assert_eq!(g.nearest_k([0.0, 0.0], 9, 3.5).len(), 3);
    assert!(grid2(&[], 1.0)
        .nearest_k([0.0, 0.0], 3, Real::INFINITY)
        .is_empty());
}

#[test]
fn batches_equal_single_queries_for_any_thread_count() {
    let points: Vec<[Real; 2]> = (0..400_u32)
        .map(|i| [real(i % 20) * 2.0 - 20.0, real(i / 20) * 2.0 - 20.0])
        .collect();
    let g = grid2(&points, 3.0);
    let centers: Vec<[Real; 2]> = (0..1000_u32)
        .map(|i| [real(i % 37) - 18.0, real(i % 31) - 15.0])
        .collect();
    for threads in [1, 2, 8] {
        let jobs = JobSystem::new(threads).unwrap();
        let radius = g.query_radius_batch(&jobs, &centers, 4.0);
        let nearest = g.nearest_k_batch(&jobs, &centers, 3, Real::INFINITY);
        for (i, c) in centers.iter().enumerate() {
            let mut single = Vec::new();
            g.query_radius(*c, 4.0, &mut single);
            assert_eq!(radius.results(i), single.as_slice());
            assert_eq!(
                nearest.results(i),
                g.nearest_k(*c, 3, Real::INFINITY).as_slice()
            );
        }
    }
}

#[test]
fn large_unordered_batches_keep_the_order_of_the_queries() {
    let points: Vec<[Real; 2]> = (0..900_u32)
        .map(|i| [real(i % 30) * 1.7 - 25.0, real(i / 30) * 1.7 - 25.0])
        .collect();
    let g = grid2(&points, 4.0);
    let centers: Vec<[Real; 2]> = (0..6000_u32)
        .map(|i| {
            let k = i.wrapping_mul(2_654_435_761);
            [real(k % 61) - 30.0, real((k >> 8) % 59) - 30.0]
        })
        .collect();
    for threads in [1, 8] {
        let jobs = JobSystem::new(threads).unwrap();
        let radius = g.query_radius_batch(&jobs, &centers, 3.5);
        let nearest = g.nearest_k_batch(&jobs, &centers, 2, Real::INFINITY);
        for (i, c) in centers.iter().enumerate() {
            let mut single = Vec::new();
            g.query_radius(*c, 3.5, &mut single);
            assert_eq!(
                radius.results(i),
                single.as_slice(),
                "query {i}, {threads} threads"
            );
            assert_eq!(
                nearest.results(i),
                g.nearest_k(*c, 2, Real::INFINITY).as_slice()
            );
        }
    }
}

#[test]
fn the_parallel_build_equals_the_sequential_one() {
    let items: Vec<(u32, [Real; 3])> = (0..30_000_u32)
        .map(|i| {
            let k = i.wrapping_mul(2_654_435_761);
            (i, [real(k % 97), real((k >> 7) % 89), real((k >> 14) % 83)])
        })
        .collect();
    let domain = BoxN::new([0.0; 3], [100.0; 3]);
    let sequential = UniformGrid::build(domain, 5.0, &items).unwrap();
    for threads in [1, 2, 8] {
        let jobs = JobSystem::new(threads).unwrap();
        assert_eq!(
            UniformGrid::build_parallel(&jobs, domain, 5.0, &items).unwrap(),
            sequential,
            "{threads} threads"
        );
    }
}

#[test]
fn querying_every_element_matches_single_queries_in_storage_order() {
    let points: Vec<[Real; 2]> = (0..700_u32)
        .map(|i| {
            let k = i.wrapping_mul(2_654_435_761);
            [real(k % 67) - 33.0, real((k >> 9) % 61) - 30.0]
        })
        .collect();
    let g = grid2(&points, 4.0);
    let stored = g.ids().to_vec();
    assert_eq!(stored.len(), points.len());
    let mut sorted_ids = stored.clone();
    sorted_ids.sort_unstable();
    assert_eq!(
        sorted_ids,
        (0..points.len()).collect::<Vec<_>>(),
        "every element appears once"
    );
    for threads in [1, 2, 8] {
        let jobs = JobSystem::new(threads).unwrap();
        let all = g.query_radius_all(&jobs, 3.0);
        assert_eq!(all.len(), points.len());
        for (position, id) in stored.iter().enumerate() {
            let mut single = Vec::new();
            g.query_radius(points[*id], 3.0, &mut single);
            assert_eq!(
                all.results(position),
                single.as_slice(),
                "element {id}, {threads} threads"
            );
            assert!(
                all.results(position).contains(id),
                "an element is within radius of itself"
            );
        }
    }
    let jobs = JobSystem::new(2).unwrap();
    assert!(grid2(&[], 4.0).query_radius_all(&jobs, 3.0).is_empty());
}

fn points_strategy<const D: usize>() -> impl Strategy<Value = Vec<[Real; D]>> {
    proptest::collection::vec(
        proptest::array::uniform::<_, D>(-70.0..(70.0 as Real)),
        0..120,
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn the_grid_matches_brute_force_and_the_hash_in_2d(
        points in points_strategy::<2>(),
        cell in 1.0..(25.0 as Real),
        center in proptest::array::uniform2(-80.0..(80.0 as Real)),
        radius in 0.0..(90.0 as Real),
        k in 0_usize..8,
    ) {
        let g = grid2(&points, cell);
        let mut h = SpatialHash::<2, usize>::new(cell).unwrap();
        for (i, p) in points.iter().enumerate() {
            h.insert(i, *p);
        }
        let (mut a, mut b) = (Vec::new(), Vec::new());
        g.query_radius(center, radius, &mut a);
        h.query_radius(center, radius, &mut b);
        let expected: Vec<usize> = (0..points.len())
            .filter(|&i| (0..2).map(|d| (points[i][d] - center[d]).powi(2)).sum::<Real>() <= radius * radius)
            .collect();
        prop_assert_eq!(sorted(a), expected.clone());
        prop_assert_eq!(sorted(b), expected);
        let near_grid = g.nearest_k(center, k, Real::INFINITY);
        let near_hash = h.nearest_k(center, k, Real::INFINITY);
        prop_assert_eq!(near_grid.len(), near_hash.len());
        for (x, y) in near_grid.iter().zip(&near_hash) {
            prop_assert_eq!(x.0, y.0);
            prop_assert!((x.1 - y.1).abs() < 1e-9);
        }
    }

    #[test]
    fn boxes_match_brute_force_in_3d(
        points in points_strategy::<3>(),
        cell in 2.0..(30.0 as Real),
        corner in proptest::array::uniform3(-80.0..(80.0 as Real)),
        size in proptest::array::uniform3(0.0..(60.0 as Real)),
    ) {
        let items: Vec<_> = points.iter().copied().enumerate().collect();
        let g = UniformGrid::build(BoxN::new([-70.0; 3], [70.0; 3]), cell, &items).unwrap();
        let q = BoxN::new(corner, [corner[0] + size[0], corner[1] + size[1], corner[2] + size[2]]);
        let mut got = Vec::new();
        g.query_box(&q, &mut got);
        let expected: Vec<usize> = (0..points.len()).filter(|&i| q.contains_point(points[i])).collect();
        prop_assert_eq!(sorted(got), expected);
    }
}

fn scatter(n: usize, seed: u64, side: Real) -> Vec<(u32, [Real; 2])> {
    (0..n)
        .map(|i| {
            let h = (i as u64 ^ seed).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let f = |shift: u32| ((h >> shift) & 0xFFFF) as Real / 65_535.0 * side;
            (u32::try_from(i).unwrap(), [f(0), f(16)])
        })
        .collect()
}

#[test]
fn rebuilding_gives_the_same_grid_as_building_from_scratch_whatever_came_before() {
    let jobs = JobSystem::new(3).unwrap();
    let domain = BoxN::new([0.0, 0.0], [100.0, 100.0]);
    let mut grid =
        UniformGrid::build_parallel(&jobs, domain, 5.0, &scatter(500, 1, 100.0)).unwrap();
    // Same size, fewer items, more items, another cell size and another domain.
    let cases: [(usize, u64, Real, Real, Real); 5] = [
        (500, 2, 5.0, 100.0, 100.0),
        (50, 3, 5.0, 100.0, 100.0),
        (2000, 4, 5.0, 100.0, 100.0),
        (800, 5, 2.5, 100.0, 100.0),
        (300, 6, 10.0, 40.0, 40.0),
    ];
    for (n, seed, cell, w, h) in cases {
        let items = scatter(n, seed, w);
        let domain = BoxN::new([0.0, 0.0], [w, h]);
        grid.rebuild_parallel(&jobs, domain, cell, &items).unwrap();
        let fresh = UniformGrid::build(domain, cell, &items).unwrap();
        assert_eq!(grid, fresh, "{n} items, cell {cell}");
    }
}

#[test]
fn rebuilding_reuses_the_buffers_instead_of_allocating_new_ones() {
    let jobs = JobSystem::new(2).unwrap();
    let domain = BoxN::new([0.0, 0.0], [100.0, 100.0]);
    let mut grid =
        UniformGrid::build_parallel(&jobs, domain, 5.0, &scatter(4000, 1, 100.0)).unwrap();
    let (pos, ids, order, starts) = (
        grid.pos.as_ptr(),
        grid.ids.as_ptr(),
        grid.order.as_ptr(),
        grid.starts.as_ptr(),
    );
    for seed in 2..6 {
        grid.rebuild_parallel(&jobs, domain, 5.0, &scatter(4000, seed, 100.0))
            .unwrap();
    }
    assert_eq!(pos, grid.pos.as_ptr());
    assert_eq!(ids, grid.ids.as_ptr());
    assert_eq!(order, grid.order.as_ptr());
    assert_eq!(starts, grid.starts.as_ptr());
}

#[test]
fn a_rejected_rebuild_leaves_the_grid_exactly_as_it_was() {
    let jobs = JobSystem::new(2).unwrap();
    let domain = BoxN::new([0.0, 0.0], [100.0, 100.0]);
    let items = scatter(300, 7, 100.0);
    let mut grid = UniformGrid::build_parallel(&jobs, domain, 5.0, &items).unwrap();
    let before = grid.clone();
    assert!(grid.rebuild_parallel(&jobs, domain, 0.0, &items).is_err());
    assert!(grid
        .rebuild_parallel(&jobs, domain, Real::NAN, &items)
        .is_err());
    let huge = BoxN::new([0.0, 0.0], [1.0e9, 1.0e9]);
    assert!(grid.rebuild_parallel(&jobs, huge, 1.0, &items).is_err());
    assert_eq!(grid, before);
}

/// Deterministic pseudo-random value in `[0, 1)`.
fn unit(seed: u64, i: u64) -> Real {
    let mut h = (seed ^ i.wrapping_mul(0x9E37_79B9_7F4A_7C15)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 31;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    ((h >> 11) as Real) / ((1_u64 << 53) as Real)
}

fn cloud3(n: usize, seed: u64, side: Real) -> Vec<(u32, [Real; 3])> {
    (0..n)
        .map(|i| {
            let k = i as u64 * 3;
            (
                u32::try_from(i).unwrap(),
                [
                    unit(seed, k) * side,
                    unit(seed, k + 1) * side,
                    unit(seed, k + 2) * side,
                ],
            )
        })
        .collect()
}

fn brute_radius(items: &[(u32, [Real; 3])], c: [Real; 3], r: Real) -> Vec<u32> {
    let mut v: Vec<u32> = items
        .iter()
        .filter(|(_, p)| (0..3).map(|i| (p[i] - c[i]) * (p[i] - c[i])).sum::<Real>() <= r * r)
        .map(|(id, _)| *id)
        .collect();
    v.sort_unstable();
    v
}

fn domain3(side: Real) -> BoxN<3> {
    BoxN::new([0.0; 3], [side; 3])
}

#[test]
fn radius_query_results_equal_a_brute_force_scan() {
    let items = cloud3(3000, 11, 100.0);
    for cell in [3.0, 8.0, 25.0] {
        let g = UniformGrid::build(domain3(100.0), cell, &items).unwrap();
        for radius in [0.0, 0.5, 4.0, 9.0, 40.0, 500.0] {
            for q in 0..60_u64 {
                // Some centres lie outside the domain on purpose.
                let c = [
                    unit(5, q * 3) * 120.0 - 10.0,
                    unit(5, q * 3 + 1) * 120.0 - 10.0,
                    unit(5, q * 3 + 2) * 120.0 - 10.0,
                ];
                let mut out = Vec::new();
                g.query_radius(c, radius, &mut out);
                out.sort_unstable();
                assert_eq!(
                    out,
                    brute_radius(&items, c, radius),
                    "cell {cell} r {radius}"
                );
            }
        }
    }
}

#[test]
fn radius_batch_equals_single_queries() {
    let items = cloud3(2000, 21, 100.0);
    let g = UniformGrid::build(domain3(100.0), 6.0, &items).unwrap();
    let centers: Vec<[Real; 3]> = cloud3(1500, 22, 100.0)
        .into_iter()
        .map(|(_, p)| p)
        .collect();
    let jobs = JobSystem::new(4).unwrap();
    let batch = g.query_radius_batch(&jobs, &centers, 5.0);
    assert_eq!(batch.len(), centers.len());
    for (i, c) in centers.iter().enumerate() {
        let mut out = Vec::new();
        g.query_radius(*c, 5.0, &mut out);
        assert_eq!(batch.results(i), out.as_slice(), "query {i}");
    }
}

#[test]
fn query_order_and_results_are_deterministic_across_thread_counts() {
    let items = cloud3(4000, 31, 100.0);
    let g = UniformGrid::build(domain3(100.0), 7.0, &items).unwrap();
    let centers: Vec<[Real; 3]> = cloud3(3000, 32, 100.0)
        .into_iter()
        .map(|(_, p)| p)
        .collect();
    let reference = g.query_radius_batch(&JobSystem::new(1).unwrap(), &centers, 6.0);
    for threads in [2, 3, 12] {
        let jobs = JobSystem::new(threads).unwrap();
        assert_eq!(
            g.query_radius_batch(&jobs, &centers, 6.0),
            reference,
            "{threads} threads"
        );
        assert_eq!(
            g.query_radius_all(&jobs, 6.0),
            g.query_radius_all(&JobSystem::new(1).unwrap(), 6.0)
        );
    }
}

#[test]
fn items_exactly_on_the_radius_and_on_cell_borders_are_found() {
    // Cells of 10: x = 10, 20 are cell borders; the centre is on a border too.
    let items: Vec<(u32, [Real; 3])> = vec![
        (0, [10.0, 10.0, 10.0]),
        (1, [20.0, 10.0, 10.0]),
        (2, [10.0, 20.0, 10.0]),
        (3, [10.0, 10.0, 20.0]),
        (4, [20.0 + tol(1e-9), 10.0, 10.0]),
        (5, [0.0, 0.0, 0.0]),
        (6, [100.0, 100.0, 100.0]),
        (7, [99.999, 100.0, 100.0]),
    ];
    let g = UniformGrid::build(domain3(100.0), 10.0, &items).unwrap();
    let mut out = Vec::new();
    g.query_radius([10.0, 10.0, 10.0], 10.0, &mut out);
    out.sort_unstable();
    assert_eq!(
        out,
        [0, 1, 2, 3],
        "distance exactly 10 is included, 10 plus a rounding step is not"
    );
    out.clear();
    g.query_radius([100.0, 100.0, 100.0], 0.0, &mut out);
    assert_eq!(
        out,
        [6],
        "radius zero finds the item at the centre, even on the far edge"
    );
    out.clear();
    g.query_radius([0.0, 0.0, 0.0], 0.0, &mut out);
    assert_eq!(out, [5]);
}

#[test]
fn an_empty_grid_answers_every_query_with_nothing() {
    let none: [(u32, [Real; 3]); 0] = [];
    let g = UniformGrid::build(domain3(100.0), 8.0, &none).unwrap();
    let mut out = Vec::new();
    g.query_radius([50.0; 3], 1000.0, &mut out);
    assert!(out.is_empty());
    let jobs = JobSystem::new(2).unwrap();
    let batch = g.query_radius_batch(&jobs, &[[1.0; 3], [2.0; 3]], 5.0);
    assert_eq!(batch.len(), 2);
    assert!(batch.items.is_empty() && batch.results(0).is_empty());
    assert!(g.query_radius_all(&jobs, 5.0).is_empty());
}

/// Reproducible pseudo-random position inside a cube of side `side`.
fn scattered(i: usize, side: Real) -> [Real; 3] {
    let h = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    [0, 16, 32].map(|shift| real(u16::try_from((h >> shift) & 0xFFFF).unwrap()) / 65_535.0 * side)
}

#[test]
fn presorted_batch_returns_the_same_results_in_query_order() {
    let items: Vec<(usize, [Real; 3])> = (0..6000).map(|i| (i, scattered(i, 30.0))).collect();
    let cell = UniformGrid::<3, usize>::cell_size_for_radius(1.5);
    let grid = UniformGrid::build(BoxN::new([0.0; 3], [30.0; 3]), cell, &items).unwrap();
    let mut centers: Vec<[Real; 3]> = (0..3000).map(|i| scattered(i * 3 + 1, 33.0)).collect();
    centers.push([Real::NAN, 1.0, 1.0]);
    centers.push([Real::INFINITY, 1.0, 1.0]);
    let mut by_cell = centers.clone();
    by_cell.sort_by_key(|c| grid.cell_index(grid.coords(*c)));
    for order in [&centers, &by_cell] {
        for radius in [0.0, 1.5, 7.0, Real::INFINITY, -1.0, Real::NAN] {
            let single: Vec<Vec<usize>> = order
                .iter()
                .take(if radius > 7.0 { 20 } else { 3002 })
                .map(|c| {
                    let mut out = Vec::new();
                    grid.query_radius(*c, radius, &mut out);
                    out
                })
                .collect();
            for threads in [1, 2, 8] {
                let jobs = JobSystem::new(threads).unwrap();
                let batch = grid.query_radius_batch(&jobs, &order[..single.len()], radius);
                assert_eq!(batch.len(), single.len());
                for (i, want) in single.iter().enumerate() {
                    assert_eq!(batch.results(i), want, "query {i} radius {radius}");
                }
            }
        }
    }
}

#[test]
fn cell_size_for_radius_is_three_radii() {
    assert_eq!(UniformGrid::<3, u32>::cell_size_for_radius(4.0), 12.0);
    assert_eq!(UniformGrid::<2, u32>::cell_size_for_radius(0.5), 1.5);
}

#[test]
fn radius_queries_keep_points_that_rounding_puts_on_the_boundary() {
    // Points a rounding step outside the radius: the distance rounds to the radius, so they count,
    // and the cell border falls between them and the box of the query.
    let jobs = JobSystem::new(2).unwrap();
    let mut on_the_edge = 0;
    for i in 1..4000_u32 {
        let (center, radius) = (real(i) * 0.37, real(i % 13 + 1) * 0.1);
        let edges = [center - radius, center + radius];
        let points = [
            edges[0].next_down(),
            edges[0],
            edges[1],
            edges[1].next_up(),
        ]
        .map(|x| [x]);
        for origin in [edges[0], edges[1].next_up()] {
            let items: Vec<(usize, [Real; 1])> = points.iter().copied().enumerate().collect();
            let domain = BoxN::new([origin - 4.0], [origin + 4.0]);
            let grid = UniformGrid::build(domain, 1.0, &items).unwrap();
            let want: Vec<usize> = (0..4)
                .filter(|&k| {
                    let d = points[k][0] - center;
                    d * d <= radius * radius
                })
                .collect();
            on_the_edge += usize::from(want.contains(&0) || want.contains(&3));
            let mut got = Vec::new();
            grid.query_radius([center], radius, &mut got);
            assert_eq!(sorted(got), want, "{center} {radius}");
            let batch = grid.query_radius_batch(&jobs, &[[center]], radius);
            assert_eq!(sorted(batch.results(0).to_vec()), want);
            let mut hash = crate::SpatialHash::new(1.0).unwrap();
            hash.extend(items);
            let mut got = Vec::new();
            hash.query_radius([center], radius, &mut got);
            assert_eq!(sorted(got), want, "hash {center} {radius}");
        }
    }
    assert!(on_the_edge > 0, "the test must include such points");
}
