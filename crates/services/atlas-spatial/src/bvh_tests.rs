//! Tests of `bvh`.

use crate::test_real::real;
use atlas_jobs::JobSystem;
use atlas_math::Real;
use proptest::prelude::*;

use super::{Bvh, RayHit};
use crate::BoxN;

fn items2(boxes: &[BoxN<2>]) -> Vec<(BoxN<2>, u32)> {
    boxes
        .iter()
        .enumerate()
        .map(|(i, b)| (*b, u32::try_from(i).unwrap()))
        .collect()
}

fn sorted(mut v: Vec<u32>) -> Vec<u32> {
    v.sort_unstable();
    v
}

#[test]
fn a_query_that_swallows_whole_subtrees_returns_the_same_boxes_in_tree_order() {
    let boxes: Vec<BoxN<2>> = (0..900_u32)
        .map(|i| {
            let (x, y) = (real(i % 30) * 3.0, real(i / 30) * 3.0);
            BoxN::new([x, y], [x + 2.0, y + 2.0])
        })
        .collect();
    let bvh = Bvh::build(&items2(&boxes));
    let everything = BoxN::new([-1.0; 2], [1000.0; 2]);
    let mut all = Vec::new();
    bvh.query_box(&everything, &mut all);
    assert_eq!(sorted(all.clone()), (0..900).collect::<Vec<u32>>());
    let mut visited = Vec::new();
    visited.extend(bvh.nodes[0].boxes(&bvh.items).iter().map(|(_, id)| *id));
    assert_eq!(all, visited, "the shortcut keeps the tree order");
    for query in [
        BoxN::new([-1.0, -1.0], [44.0, 1000.0]),
        BoxN::new([10.0, 10.0], [50.0, 50.0]),
        BoxN::new([2.0, 2.0], [3.0, 3.0]),
    ] {
        let mut got = Vec::new();
        bvh.query_box(&query, &mut got);
        let want: Vec<u32> = (0..900)
            .filter(|&i| boxes[i as usize].intersects(&query))
            .collect();
        assert_eq!(sorted(got), want);
    }
}

#[test]
fn an_empty_tree_answers_nothing() {
    let bvh = Bvh::<3>::build(&[]);
    assert!(bvh.is_empty());
    assert_eq!(bvh.len(), 0);
    assert_eq!(bvh.bounds(), None);
    let mut out = Vec::new();
    bvh.query_box(&BoxN::new([0.0; 3], [1.0; 3]), &mut out);
    assert!(out.is_empty());
    assert!(bvh.raycast([0.0; 3], [1.0, 0.0, 0.0], 10.0).is_none());
}

#[test]
fn a_single_box_is_found_and_hit() {
    let b = BoxN::new([1.0, 1.0], [2.0, 2.0]);
    let bvh = Bvh::build(&[(b, 7)]);
    assert_eq!((bvh.len(), bvh.bounds()), (1, Some(b)));
    let mut out = Vec::new();
    bvh.query_point([1.5, 1.5], &mut out);
    assert_eq!(out, [7]);
    let hit = bvh.raycast([0.0, 1.5], [1.0, 0.0], 10.0).unwrap();
    assert_eq!(hit.id, 7);
    assert!((hit.t - 1.0).abs() < 1e-9);
}

#[test]
fn many_identical_boxes_do_not_break_the_build() {
    let b = BoxN::new([0.0, 0.0], [1.0, 1.0]);
    let items: Vec<_> = (0..5000_u32).map(|i| (b, i)).collect();
    let bvh = Bvh::build(&items);
    let mut out = Vec::new();
    bvh.query_point([0.5, 0.5], &mut out);
    assert_eq!(out.len(), 5000);
    assert!(bvh.depth() < 40, "depth {}", bvh.depth());
}

#[test]
fn the_tree_stays_shallow_for_random_data() {
    let boxes: Vec<BoxN<2>> = (0..4096_u32)
        .map(|i| {
            let x = real(i.wrapping_mul(2_654_435_761) % 1000);
            let y = real(i.wrapping_mul(40_503) % 1000);
            BoxN::new([x, y], [x + 3.0, y + 3.0])
        })
        .collect();
    let bvh = Bvh::build(&items2(&boxes));
    assert!(bvh.depth() <= 14, "depth {}", bvh.depth());
}

#[test]
fn parallel_and_sequential_builds_produce_the_same_tree() {
    let boxes: Vec<BoxN<3>> = (0..20_000_u32)
        .map(|i| {
            let p = [
                real(i.wrapping_mul(2_654_435_761) % 997),
                real(i.wrapping_mul(40_503) % 991),
                real(i.wrapping_mul(97) % 983),
            ];
            BoxN::new(p, [p[0] + 2.0, p[1] + 2.0, p[2] + 2.0])
        })
        .collect();
    let items: Vec<_> = boxes
        .iter()
        .enumerate()
        .map(|(i, b)| (*b, u32::try_from(i).unwrap()))
        .collect();
    let sequential = Bvh::build(&items);
    for threads in [1, 2, 8] {
        let jobs = JobSystem::new(threads).unwrap();
        assert_eq!(
            Bvh::build_parallel(&jobs, &items),
            sequential,
            "{threads} threads"
        );
    }
}

#[test]
fn raycast_with_lets_the_caller_refine_or_reject_hits() {
    // Six boxes in a row; the exact test rejects the odd identifiers.
    let boxes: Vec<(BoxN<2>, u32)> = (0..6_u32)
        .map(|i| {
            (
                BoxN::new([real(i) * 4.0, -1.0], [real(i) * 4.0 + 2.0, 1.0]),
                i,
            )
        })
        .collect();
    let bvh = Bvh::build(&boxes);
    let hit = bvh
        .raycast_with([-5.0, 0.0], [1.0, 0.0], 100.0, |id, _| {
            (id % 2 == 0).then_some(real(id) * 4.0 + 5.0)
        })
        .unwrap();
    assert_eq!(hit.id, 0);
    assert!(
        (hit.t - 5.0).abs() < 1e-9,
        "the exact distance is what is reported"
    );
    let none = bvh.raycast_with([-5.0, 0.0], [1.0, 0.0], 100.0, |_, _| None);
    assert!(none.is_none());
    let mut limits = Vec::new();
    let _ = bvh.raycast_with([-5.0, 0.0], [1.0, 0.0], 100.0, |id, limit| {
        limits.push(limit);
        Some(real(id) * 4.0 + 5.0)
    });
    assert!(limits.windows(2).all(|w| w[1] <= w[0]), "{limits:?}");
}

fn moved(b: &BoxN<2>, dx: Real, dy: Real) -> BoxN<2> {
    BoxN::new(
        [b.min[0] + dx, b.min[1] + dy],
        [b.max[0] + dx, b.max[1] + dy],
    )
}

#[test]
fn refit_follows_moved_boxes_without_rebuilding() {
    let boxes: Vec<BoxN<2>> = (0..300_u32)
        .map(|i| {
            let p = [real(i % 20) * 3.0, real(i / 20) * 3.0];
            BoxN::new(p, [p[0] + 1.0, p[1] + 1.0])
        })
        .collect();
    let mut bvh = Bvh::build(&items2(&boxes));
    let depth = bvh.depth();
    let new_boxes: Vec<BoxN<2>> = boxes
        .iter()
        .enumerate()
        .map(|(i, b)| moved(b, 40.0 + i as Real * 0.01, -25.0))
        .collect();
    bvh.refit(|id| new_boxes[id as usize]);
    assert_eq!(bvh.depth(), depth, "refit keeps the topology");
    let query = BoxN::new([45.0, -30.0], [60.0, -10.0]);
    let mut got = Vec::new();
    bvh.query_box(&query, &mut got);
    let expected: Vec<u32> = (0..new_boxes.len())
        .filter(|&i| new_boxes[i].intersects(&query))
        .map(|i| u32::try_from(i).unwrap())
        .collect();
    assert!(!expected.is_empty());
    assert_eq!(sorted(got), expected);
    let mut old_place = Vec::new();
    bvh.query_box(&BoxN::new([0.0, 0.0], [10.0, 10.0]), &mut old_place);
    assert!(
        old_place.is_empty(),
        "nothing is left where the boxes used to be"
    );
    let union = new_boxes
        .iter()
        .skip(1)
        .fold(new_boxes[0], |a, b| a.union(b));
    assert_eq!(bvh.bounds(), Some(union));
}

#[test]
fn refit_on_an_empty_tree_is_a_no_op_and_is_idempotent() {
    let mut empty = Bvh::<2>::build(&[]);
    empty.refit(|_| BoxN::from_point([0.0, 0.0]));
    assert!(empty.is_empty());
    let boxes = [
        BoxN::new([0.0, 0.0], [1.0, 1.0]),
        BoxN::new([5.0, 5.0], [6.0, 6.0]),
    ];
    let mut bvh = Bvh::build(&items2(&boxes));
    bvh.refit(|id| boxes[id as usize]);
    assert_eq!(bvh, Bvh::build(&items2(&boxes)));
}

fn boxes_strategy<const D: usize>() -> impl Strategy<Value = Vec<BoxN<D>>> {
    proptest::collection::vec(
        (
            proptest::array::uniform::<_, D>(-50.0..(50.0 as Real)),
            proptest::array::uniform::<_, D>(0.0..(10.0 as Real)),
        )
            .prop_map(|(corner, size)| {
                let mut far = corner;
                for i in 0..D {
                    far[i] += size[i];
                }
                BoxN::new(corner, far)
            }),
        0..150,
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn box_and_point_queries_match_brute_force_in_2d(
        boxes in boxes_strategy::<2>(),
        q_corner in proptest::array::uniform2(-60.0..(60.0 as Real)),
        q_size in proptest::array::uniform2(0.0..(40.0 as Real)),
    ) {
        let bvh = Bvh::build(&items2(&boxes));
        let query = BoxN::new(q_corner, [q_corner[0] + q_size[0], q_corner[1] + q_size[1]]);
        let mut got = Vec::new();
        bvh.query_box(&query, &mut got);
        let expected: Vec<u32> = (0..boxes.len()).filter(|&i| boxes[i].intersects(&query)).map(|i| u32::try_from(i).unwrap()).collect();
        prop_assert_eq!(sorted(got), expected);
        let mut at_point = Vec::new();
        bvh.query_point(q_corner, &mut at_point);
        let expected_point: Vec<u32> = (0..boxes.len()).filter(|&i| boxes[i].contains_point(q_corner)).map(|i| u32::try_from(i).unwrap()).collect();
        prop_assert_eq!(sorted(at_point), expected_point);
    }

    #[test]
    fn refit_answers_like_a_fresh_build(
        boxes in boxes_strategy::<2>(),
        shifts in proptest::collection::vec(proptest::array::uniform2(-30.0..(30.0 as Real)), 150),
        q_corner in proptest::array::uniform2(-80.0..(80.0 as Real)),
        q_size in proptest::array::uniform2(0.0..(50.0 as Real)),
    ) {
        let mut bvh = Bvh::build(&items2(&boxes));
        let new_boxes: Vec<BoxN<2>> = boxes.iter().enumerate().map(|(i, b)| moved(b, shifts[i % shifts.len()][0], shifts[i % shifts.len()][1])).collect();
        bvh.refit(|id| new_boxes[id as usize]);
        let fresh = Bvh::build(&items2(&new_boxes));
        let query = BoxN::new(q_corner, [q_corner[0] + q_size[0], q_corner[1] + q_size[1]]);
        let (mut a, mut b) = (Vec::new(), Vec::new());
        bvh.query_box(&query, &mut a);
        fresh.query_box(&query, &mut b);
        prop_assert_eq!(sorted(a), sorted(b));
    }

    #[test]
    fn rays_match_brute_force_in_3d(
        boxes in boxes_strategy::<3>(),
        origin in proptest::array::uniform3(-60.0..(60.0 as Real)),
        dir in proptest::array::uniform3(-1.0..(1.0 as Real)),
        max_t in 1.0..(200.0 as Real),
    ) {
        let items: Vec<_> = boxes.iter().enumerate().map(|(i, b)| (*b, u32::try_from(i).unwrap())).collect();
        let bvh = Bvh::build(&items);
        let got = bvh.raycast(origin, dir, max_t);
        let expected: Option<RayHit> = items
            .iter()
            .filter_map(|(b, id)| b.ray_enter(origin, dir, max_t).map(|t| RayHit { id: *id, t }))
            .min_by(|a, b| a.t.total_cmp(&b.t).then(a.id.cmp(&b.id)));
        match (got, expected) {
            (None, None) => {}
            (Some(g), Some(e)) => {
                prop_assert_eq!(g.id, e.id);
                prop_assert!((g.t - e.t).abs() < 1e-9);
            }
            other => prop_assert!(false, "mismatch: {other:?}"),
        }
    }
}

#[test]
fn refit_in_parallel_gives_exactly_the_tree_of_the_sequential_refit() {
    let boxes: Vec<BoxN<2>> = (0..2500)
        .map(|i| {
            let (x, y) = (real(i % 50) * 3.0, real(i / 50) * 3.0);
            BoxN::new([x, y], [x + 1.0, y + 1.0])
        })
        .collect();
    let jobs = JobSystem::new(4).unwrap();
    let mut sequential = Bvh::build_parallel(&jobs, &items2(&boxes));
    let mut parallel = sequential.clone();
    // Move everything by an amount that depends on the id, so each leaf changes differently.
    let moved = |id: u32| {
        let shift = real(id % 7) * 0.3 - 0.9;
        let b = boxes[id as usize];
        BoxN::new(
            [b.min[0] + shift, b.min[1] - shift],
            [b.max[0] + shift, b.max[1] - shift],
        )
    };
    sequential.refit(moved);
    for threads in [1, 3, 8] {
        let jobs = JobSystem::new(threads).unwrap();
        let mut copy = parallel.clone();
        copy.refit_parallel(&jobs, moved);
        assert_eq!(copy, sequential, "{threads} threads");
    }
    parallel.refit_parallel(&jobs, moved);
    assert_eq!(parallel, sequential);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn raycast_batch_matches_single_rays_exactly(
        raw in proptest::collection::vec((proptest::array::uniform3(-20.0..(20.0 as Real)), proptest::array::uniform3(0.0..(4.0 as Real))), 0..80),
        rays in proptest::collection::vec(
            (proptest::array::uniform3(-25.0..(25.0 as Real)), proptest::array::uniform3(-1.0..(1.0 as Real))),
            0..40,
        ),
        max_t in prop_oneof![Just(0.0 as Real), 0.1..(80.0 as Real)],
    ) {
        let items: Vec<(BoxN<3>, u32)> = raw
            .iter()
            .enumerate()
            .map(|(i, (p, e))| (BoxN::new(*p, [p[0] + e[0], p[1] + e[1], p[2] + e[2]]), u32::try_from(i).unwrap()))
            .collect();
        let bvh = Bvh::build(&items);
        let jobs = JobSystem::new(3).unwrap();
        let batch = bvh.raycast_batch(&jobs, &rays, max_t);
        let single: Vec<_> = rays.iter().map(|(o, d)| bvh.raycast(*o, *d, max_t)).collect();
        prop_assert_eq!(batch.len(), single.len());
        for (a, b) in batch.iter().zip(&single) {
            prop_assert_eq!(a.map(|h| (h.id, h.t.to_bits())), b.map(|h| (h.id, h.t.to_bits())));
        }
    }
}

#[test]
fn batch_rays_along_an_axis_from_inside_and_with_zero_length_match_single_rays() {
    let items: Vec<(BoxN<3>, u32)> = (0..50_u32)
        .map(|i| {
            let x = real(i) * 3.0;
            (BoxN::new([x, 0.0, 0.0], [x + 2.0, 2.0, 2.0]), i)
        })
        .collect();
    let bvh = Bvh::build(&items);
    let rays = [
        ([-5.0, 1.0, 1.0], [1.0, 0.0, 0.0]),
        ([1.0, 1.0, 1.0], [1.0, 0.0, 0.0]),
        ([1.0, -5.0, 1.0], [0.0, 1.0, 0.0]),
        ([1.0, 1.0, 1.0], [0.0, 0.0, 0.0]),
        ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
    ];
    let jobs = JobSystem::new(2).unwrap();
    for max_t in [0.0, 2.0, 100.0, 1000.0] {
        let batch = bvh.raycast_batch(&jobs, &rays, max_t);
        let single: Vec<_> = rays
            .iter()
            .map(|(o, d)| bvh.raycast(*o, *d, max_t))
            .collect();
        assert_eq!(batch, single, "max_t {max_t}");
    }
    let hits = bvh.raycast_batch(&jobs, &rays, 1000.0);
    assert_eq!(hits[0], Some(RayHit { id: 0, t: 5.0 }));
    assert_eq!(hits[1], Some(RayHit { id: 0, t: 0.0 }));
    assert_eq!(hits[3], None);
}

/// Nearest box by testing every item with the exact `Ray::enter` (ties by identifier).
fn brute_force(
    items: &[(BoxN<3>, u32)],
    o: [Real; 3],
    d: [Real; 3],
    max_t: Real,
) -> Option<RayHit> {
    let ray = crate::Ray::new(o, d);
    items
        .iter()
        .filter_map(|(b, id)| ray.enter(b, max_t).map(|t| RayHit { id: *id, t }))
        .min_by(|a, b| a.t.total_cmp(&b.t).then(a.id.cmp(&b.id)))
}

/// Boxes whose corners are not representable in `f32`, so the rounded copies the traversal
/// filters with differ from the exact ones.
fn awkward_boxes(n: u32) -> Vec<(BoxN<3>, u32)> {
    (0..n)
        .map(|i| {
            let (x, y, z) = (
                real(i % 7) / 3.0 + 1e-9,
                real(i / 7 % 7) / 7.0 + 1e-10,
                real(i / 49) * 0.1 + 1e-11,
            );
            (
                BoxN::new(
                    [x, y, z],
                    [x + 0.1, y + (0.1 as Real).sqrt() / 9.0, z + 1.0 / 3.0],
                ),
                i,
            )
        })
        .collect()
}

#[test]
fn rays_grazing_box_edges_match_brute_force_when_f32_rounding_differs() {
    let items = awkward_boxes(300);
    let bvh = Bvh::build(&items);
    let mut rays = Vec::new();
    for (b, _) in items.iter().step_by(5) {
        for corner in 0..4_usize {
            let x = if corner & 1 == 0 { b.min[0] } else { b.max[0] };
            let y = if corner & 2 == 0 { b.min[1] } else { b.max[1] };
            rays.push(([x, y, -3.0], [0.0, 0.0, 1.0]));
            rays.push(([x, -3.0, b.max[2]], [0.0, 1.0, 0.0]));
            rays.push(([-3.0, y, b.min[2]], [1.0, 0.0, 0.0]));
            rays.push(([b.max[0], -1.0, b.min[2]], [0.0, 1.0, 1e-3]));
        }
    }
    let jobs = JobSystem::new(2).unwrap();
    for max_t in [0.0, 3.0, 50.0] {
        let batch = bvh.raycast_batch(&jobs, &rays, max_t);
        for ((o, d), got) in rays.iter().zip(&batch) {
            let expected = brute_force(&items, *o, *d, max_t);
            assert_eq!(
                got.map(|h| (h.id, h.t.to_bits())),
                expected.map(|h| (h.id, h.t.to_bits())),
                "ray {o:?} {d:?} max_t {max_t}"
            );
            assert_eq!(bvh.raycast(*o, *d, max_t), *got);
        }
    }
}

#[test]
fn after_a_refit_rays_match_brute_force_on_the_moved_boxes() {
    let mut items = awkward_boxes(200);
    let mut bvh = Bvh::build(&items);
    let moved = |id: u32| {
        let (b, _) = items[id as usize];
        let s = real(id % 5) * 0.37 + 0.11;
        BoxN::new(
            [b.min[0] + s, b.min[1] - s, b.min[2] + 2.0 * s],
            [b.max[0] + s, b.max[1] - s, b.max[2] + 2.0 * s],
        )
    };
    let new_boxes: Vec<BoxN<3>> = (0..200).map(moved).collect();
    bvh.refit(|id| new_boxes[id as usize]);
    for (b, id) in &mut items {
        *b = new_boxes[*id as usize];
    }
    let rays: Vec<([Real; 3], [Real; 3])> = (0..400_u32)
        .map(|i| {
            let f = real(i);
            (
                [f * 0.013 - 1.0, f * 0.007 - 1.0, -2.0],
                [0.1 + f * 0.001, 0.05, 1.0],
            )
        })
        .collect();
    let jobs = JobSystem::new(2).unwrap();
    let batch = bvh.raycast_batch(&jobs, &rays, 60.0);
    assert!(batch.iter().any(Option::is_some));
    for ((o, d), got) in rays.iter().zip(&batch) {
        assert_eq!(*got, brute_force(&items, *o, *d, 60.0), "ray {o:?}");
    }
}

#[test]
fn rays_touching_a_box_at_one_point_match_brute_force_for_exact_and_rounded_corners() {
    // Corners at integers (exact in `f32`) and next to integers (rounded by the traversal).
    for eps in [0.0, 1e-9, -1e-9] {
        let items: Vec<(BoxN<3>, u32)> = (0..40_u32)
            .map(|i| {
                let x = real(i) * 3.0;
                let b = BoxN::new([x + eps, eps, 0.0], [x + 1.0 + eps, 1.0 + eps, 1.0]);
                (b, i)
            })
            .collect();
        let bvh = Bvh::build(&items);
        let mut rays = Vec::new();
        for (b, _) in &items {
            for (cx, cy) in [
                (b.min[0], b.max[1]),
                (b.max[0], b.max[1]),
                (b.min[0], b.min[1]),
                (b.max[0], b.min[1]),
            ] {
                for (sx, sy) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
                    rays.push(([cx - sx, cy - sy, 0.5], [sx, sy, 0.0]));
                }
            }
        }
        for max_t in [1.0, 2.0, 10.0] {
            for (o, d) in &rays {
                assert_eq!(
                    bvh.raycast(*o, *d, max_t).map(|h| (h.id, h.t.to_bits())),
                    brute_force(&items, *o, *d, max_t).map(|h| (h.id, h.t.to_bits())),
                    "eps {eps} ray {o:?} {d:?} max_t {max_t}"
                );
            }
        }
        let touching = rays
            .iter()
            .filter(|(o, d)| {
                brute_force(&items, *o, *d, 1.0)
                    .is_some_and(|h| h.t.to_bits() == real(1_u8).to_bits())
            })
            .count();
        assert!(
            touching > 0,
            "eps {eps}: the test must include point touches"
        );
    }
}
