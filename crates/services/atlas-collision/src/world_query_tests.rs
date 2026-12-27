//! Tests of `world`: all-hit and swept queries, rewinding, the boundary, fixed colliders and ray batches.

#![expect(clippy::float_cmp, reason = "the compared values are exact")]

use crate::test_real::real;
use crate::test_real::tol;
use atlas_jobs::JobSystem;
use atlas_math::Real;
use proptest::prelude::*;

use super::tests::{ball, jobs, scene3, world};
use super::{CollisionWorld, QueryFilter};
use crate::{Broadphase, Collider, Rotation, Shape};

#[test]
fn raycast_all_returns_every_hit_ordered_by_distance() {
    let colliders = [
        ball(3, 10.0, 0.0, 1.0),
        ball(1, 4.0, 0.0, 1.0),
        ball(2, 7.0, 0.0, 1.0),
        ball(9, 4.0, 5.0, 1.0),
    ];
    let mut w = world(Broadphase::Bvh, &colliders);
    for fresh in [false, true] {
        if fresh {
            w.step(&jobs()).unwrap();
        }
        let mut hits = Vec::new();
        w.raycast_all(
            [0.0, 0.0],
            [1.0, 0.0],
            100.0,
            QueryFilter::default(),
            &mut hits,
        );
        let ids: Vec<u32> = hits.iter().map(|h| h.id).collect();
        assert_eq!(ids, [1, 2, 3], "fresh = {fresh}");
        assert_eq!(hits[0].t, 3.0);
        // The limit cuts off the distant ones.
        hits.clear();
        w.raycast_all(
            [0.0, 0.0],
            [1.0, 0.0],
            7.0,
            QueryFilter::default(),
            &mut hits,
        );
        assert_eq!(hits.iter().map(|h| h.id).collect::<Vec<_>>(), [1, 2]);
    }
}

#[test]
fn raycast_all_respects_the_filter_and_ties_go_by_id() {
    let colliders = [
        ball(5, 4.0, 0.0, 1.0),
        ball(2, 4.0, 0.0, 1.0),
        ball(7, 8.0, 0.0, 1.0).layers(0b10),
    ];
    let w = world(Broadphase::Bvh, &colliders);
    let mut hits = Vec::new();
    let only_first = QueryFilter {
        mask: 0b01,
        ..QueryFilter::default()
    };
    w.raycast_all([0.0, 0.0], [1.0, 0.0], 100.0, only_first, &mut hits);
    assert_eq!(hits.iter().map(|h| h.id).collect::<Vec<_>>(), [2, 5]);
}

#[test]
fn shape_cast_ball_finds_the_first_collider_with_the_swept_radius() {
    let colliders = [
        Collider::new(1, Shape::cuboid([1.0, 1.0]), [10.0, 0.0]),
        ball(2, 20.0, 0.0, 1.0),
        ball(3, 10.0, 6.0, 1.0),
    ];
    let mut w = world(Broadphase::Bvh, &colliders);
    for fresh in [false, true] {
        if fresh {
            w.step(&jobs()).unwrap();
        }
        let hit = w
            .shape_cast_ball([0.0, 0.0], [1.0, 0.0], 0.5, 100.0, QueryFilter::default())
            .unwrap();
        assert_eq!((hit.id, hit.t), (1, 8.5), "fresh = {fresh}");
        let miss = w.shape_cast_ball([0.0, 0.0], [0.0, -1.0], 0.5, 100.0, QueryFilter::default());
        assert!(miss.is_none());
    }
}

#[test]
fn rewinding_needs_history_and_a_recorded_tick() {
    let mut w = world(Broadphase::Bvh, &[ball(1, 0.0, 0.0, 1.0)]);
    w.record_history(1);
    assert!(w.rewound(1).is_none(), "history is off by default");
    w.set_history_capacity(4);
    assert!(w.rewound(1).is_none(), "nothing recorded yet");
    w.record_history(1);
    assert!(w.rewound(1).is_some());
    assert!(w.rewound(2).is_none());
    assert_eq!(w.history_ticks(), [1]);
}

#[test]
fn a_rewound_world_shows_where_everything_was() {
    let mut w = world(Broadphase::Bvh, &[ball(1, 10.0, 0.0, 1.0)]);
    w.set_history_capacity(8);
    w.record_history(1);
    w.set_position(1, [10.0, 20.0]);
    w.record_history(2);
    w.set_position(1, [10.0, 40.0]);
    let shot = ([0.0, 0.0], [1.0, 0.0]);
    let filter = QueryFilter::default();
    let hit_at = |tick: u64| {
        w.rewound(tick)
            .unwrap()
            .raycast(shot.0, shot.1, 100.0, filter)
            .map(|h| h.id)
    };
    assert_eq!(hit_at(1), Some(1), "the target was on the line at tick 1");
    assert_eq!(hit_at(2), None, "and had left it at tick 2");
    assert_eq!(w.raycast(shot.0, shot.1, 100.0, filter), None);
    // Querying the past does not touch the current world.
    assert_eq!(w.get(1).unwrap().position, [10.0, 40.0]);
}

#[test]
fn rewinding_keeps_removed_colliders_and_hides_later_ones() {
    let mut w = world(
        Broadphase::Grid { cell_size: None },
        &[ball(1, 5.0, 0.0, 1.0)],
    );
    w.set_history_capacity(8);
    w.record_history(1);
    w.remove(1);
    w.add(ball(2, 5.0, 0.0, 1.0)).unwrap();
    w.record_history(2);
    let past = w.rewound(1).unwrap();
    assert!(past.get(1).is_some() && past.get(2).is_none());
    let now = w.rewound(2).unwrap();
    assert!(now.get(1).is_none() && now.get(2).is_some());
}

#[test]
fn history_keeps_only_the_most_recent_ticks() {
    let mut w = world(Broadphase::Bvh, &[ball(1, 0.0, 0.0, 1.0)]);
    w.set_history_capacity(3);
    for tick in 1..=5 {
        w.record_history(tick);
    }
    assert_eq!(w.history_ticks(), [3, 4, 5]);
    assert!(w.rewound(2).is_none());
    // Recording the same tick again replaces it, it does not duplicate it.
    w.set_position(1, [9.0, 9.0]);
    w.record_history(5);
    assert_eq!(w.history_ticks(), [3, 4, 5]);
    assert_eq!(w.rewound(5).unwrap().get(1).unwrap().position, [9.0, 9.0]);
    // Zero capacity turns history off and clears it.
    w.set_history_capacity(0);
    assert!(w.history_ticks().is_empty());
    w.record_history(6);
    assert!(w.rewound(6).is_none());
}

#[test]
fn non_finite_colliders_are_rejected_at_the_boundary() {
    let mut w = world(Broadphase::Bvh, &[ball(1, 0.0, 0.0, 1.0)]);
    let bad = [
        Collider::new(2, Shape::ball(1.0), [Real::NAN, 0.0]),
        Collider::new(3, Shape::ball(1.0), [0.0, Real::INFINITY]),
        Collider::new(4, Shape::ball(Real::NAN), [0.0, 0.0]),
        Collider::new(5, Shape::cuboid([1.0, Real::INFINITY]), [0.0, 0.0]),
    ];
    for collider in bad {
        let err = w.add(collider).unwrap_err().to_string();
        assert!(err.contains("ATL-COLL-0002"), "{err}");
    }
    assert_eq!(w.len(), 1, "nothing bad got in");
    assert!(!w.set_position(1, [Real::NAN, 0.0]));
    assert_eq!(
        w.get(1).unwrap().position,
        [0.0, 0.0],
        "a bad move is refused"
    );
}

#[test]
fn queries_with_non_finite_input_find_nothing_and_do_not_panic() {
    let mut w = world(
        Broadphase::Bvh,
        &[ball(1, 0.0, 0.0, 1.0), ball(2, 5.0, 0.0, 1.0)],
    );
    let filter = QueryFilter::default();
    for fresh in [false, true] {
        if fresh {
            w.step(&jobs()).unwrap();
        }
        assert!(w
            .raycast([Real::NAN, 0.0], [1.0, 0.0], 10.0, filter)
            .is_none());
        assert!(w
            .raycast([0.0, 0.0], [Real::NAN, 0.0], 10.0, filter)
            .is_none());
        assert!(w
            .raycast([0.0, 0.0], [1.0, 0.0], Real::NAN, filter)
            .is_none());
        let mut hits = Vec::new();
        w.raycast_all([Real::NAN; 2], [1.0, 0.0], 10.0, filter, &mut hits);
        assert!(hits.is_empty());
        assert!(w
            .shape_cast_ball([0.0, 0.0], [1.0, 0.0], Real::NAN, 10.0, filter)
            .is_none());
        let mut ids = Vec::new();
        w.overlap_ball([Real::NAN, 0.0], 1.0, filter, &mut ids);
        w.overlap_ball([0.0, 0.0], Real::NAN, filter, &mut ids);
        assert!(ids.is_empty());
    }
}

fn contact_ids(w: &CollisionWorld<2>) -> Vec<(u32, u32)> {
    w.contacts().iter().map(|c| (c.a, c.b)).collect()
}

#[test]
fn two_fixed_colliders_make_no_contact_but_a_mover_touches_both() {
    for kind in [Broadphase::Bvh, Broadphase::Grid { cell_size: None }] {
        let mut w = world(
            kind,
            &[
                ball(1, 0.0, 0.0, 1.0).fixed(),
                ball(2, 1.0, 0.0, 1.0).fixed(),
                ball(3, 0.5, 0.0, 1.0),
            ],
        );
        w.step(&jobs()).unwrap();
        assert_eq!(contact_ids(&w), [(1, 3), (2, 3)], "{kind:?}");
    }
}

#[test]
fn a_fixed_collider_that_is_moved_anyway_is_seen_at_its_new_place() {
    let mut w = world(
        Broadphase::Bvh,
        &[ball(1, 0.0, 0.0, 1.0).fixed(), ball(2, 10.0, 0.0, 1.0)],
    );
    w.step(&jobs()).unwrap();
    assert!(w.contacts().is_empty());
    assert!(w.set_position(1, [9.5, 0.0]));
    w.step(&jobs()).unwrap();
    assert_eq!(contact_ids(&w), [(1, 2)]);
    assert!(w.set_position(1, [0.0, 0.0]));
    w.step(&jobs()).unwrap();
    assert!(
        w.contacts().is_empty(),
        "the old place of the fixed collider is forgotten"
    );
}

#[test]
fn a_world_with_fixed_colliders_keeps_giving_the_exact_contacts_while_things_drift() {
    for kind in [Broadphase::Bvh, Broadphase::Grid { cell_size: None }] {
        drift_with_fixed_colliders(kind);
    }
}

fn drift_with_fixed_colliders(kind: Broadphase) {
    // The same scene with and without the mark: contacts must agree except fixed-fixed ones.
    let walls = |fixed: bool| -> Vec<Collider<2>> {
        (0..40_u32)
            .map(|i| {
                let c = ball(i, real(i % 8) * 1.5, real(i / 8) * 1.5, 1.0);
                if fixed {
                    c.fixed()
                } else {
                    c
                }
            })
            .collect()
    };
    let movers: Vec<Collider<2>> = (40..60_u32)
        .map(|i| ball(i, real(i % 7) * 1.7, real(i % 5) * 1.9, 0.7))
        .collect();
    let build = |fixed: bool| {
        let mut all = walls(fixed);
        all.extend(movers.iter().copied());
        world(kind, &all)
    };
    let (mut marked, mut plain) = (build(true), build(false));
    for step in 0..30_u32 {
        for m in 40..60_u32 {
            let drift = real(step) * 0.05;
            let p = plain.get(m).unwrap().position;
            let to = [p[0] + drift * 0.1, p[1] - drift * 0.07];
            assert!(marked.set_position(m, to) && plain.set_position(m, to));
        }
        marked.step(&jobs()).unwrap();
        plain.step(&jobs()).unwrap();
        let expected: Vec<(u32, u32)> = contact_ids(&plain)
            .into_iter()
            .filter(|&(a, b)| !(a < 40 && b < 40))
            .collect();
        assert_eq!(contact_ids(&marked), expected, "{kind:?} step {step}");
    }
}

/// The exact bits of a scalar of either precision, widened to `f64` first.
fn wide_bits(x: impl Into<f64>) -> u64 {
    let wide: f64 = x.into();
    wide.to_bits()
}

fn bits(hits: &[Option<crate::RayHit>]) -> Vec<Option<(u32, u64)>> {
    hits.iter()
        .map(|h| h.map(|h| (h.id, wide_bits(h.t))))
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn raycast_batch_matches_single_rays_exactly(
        colliders in scene3(),
        rays in proptest::collection::vec(
            (proptest::array::uniform3(-25.0..(25.0 as Real)), proptest::array::uniform3(-1.0..(1.0 as Real))),
            0..40,
        ),
        max_t in prop_oneof![Just(0.0 as Real), 0.1..(80.0 as Real)],
        mask in 0_u32..8,
        sensors in any::<bool>(),
        fresh in any::<bool>(),
    ) {
        let jobs = JobSystem::new(3).unwrap();
        let mut w = CollisionWorld::new(Broadphase::Bvh);
        for c in &colliders {
            w.add(*c).unwrap();
        }
        if fresh {
            w.step(&jobs).unwrap();
        }
        let filter = QueryFilter { mask, sensors };
        let batch = w.raycast_batch(&jobs, &rays, max_t, filter);
        let single: Vec<_> = rays.iter().map(|(o, d)| w.raycast(*o, *d, max_t, filter)).collect();
        prop_assert_eq!(bits(&batch), bits(&single));
    }
}

#[test]
fn batch_rays_are_deterministic_across_thread_counts() {
    let mut w = CollisionWorld::new(Broadphase::Bvh);
    for i in 0..3000_u32 {
        let h = u64::from(i).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let f = |s: u32| ((h >> s) & 0xFFFF) as Real / 65_535.0 * 40.0;
        let shape = if i % 3 == 0 {
            Shape::cuboid([0.6, 0.4, 0.5])
        } else {
            Shape::ball(0.5)
        };
        w.add(Collider::new(i, shape, [f(0), f(16), f(32)]).layers(1 << (i % 3)))
            .unwrap();
    }
    w.step(&jobs()).unwrap();
    let rays: Vec<([Real; 3], [Real; 3])> = (0..5000_u32)
        .map(|i| {
            let h = u64::from(i + 7).wrapping_mul(0xD6E8_FEB8_6659_FD93);
            let f = |s: u32| ((h >> s) & 0xFFFF) as Real / 65_535.0;
            (
                [f(0) * 40.0, f(16) * 40.0, f(32) * 40.0],
                [f(8) - 0.5, f(24) - 0.5, 0.3],
            )
        })
        .collect();
    let filter = QueryFilter {
        mask: 0b101,
        sensors: false,
    };
    let reference = bits(&w.raycast_batch(&JobSystem::new(1).unwrap(), &rays, 25.0, filter));
    assert!(reference.iter().any(Option::is_some));
    for threads in [2, 5, 12] {
        let got = w.raycast_batch(&JobSystem::new(threads).unwrap(), &rays, 25.0, filter);
        assert_eq!(bits(&got), reference, "{threads} threads");
    }
}

#[test]
fn batch_rays_along_an_axis_from_inside_and_with_zero_length_are_exact() {
    let mut w = CollisionWorld::new(Broadphase::Bvh);
    for i in 0..40_u32 {
        let x = real(i) * 3.0;
        w.add(Collider::new(
            i,
            Shape::cuboid([1.0, 1.0, 1.0]),
            [x, 0.0, 0.0],
        ))
        .unwrap();
        w.add(Collider::new(100 + i, Shape::ball(1.0), [x, 5.0, 0.0]))
            .unwrap();
    }
    w.step(&jobs()).unwrap();
    let rays = [
        ([-10.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        ([-10.0, 5.0, 0.0], [1.0, 0.0, 0.0]),
        ([0.5, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ([30.0, -9.0, 0.0], [0.0, 1.0, 0.0]),
        ([3.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
        ([Real::NAN, 0.0, 0.0], [1.0, 0.0, 0.0]),
    ];
    for max_t in [0.0, 1.0, 7.5, 200.0] {
        let filter = QueryFilter::default();
        let batch = w.raycast_batch(&jobs(), &rays, max_t, filter);
        let single: Vec<_> = rays
            .iter()
            .map(|(o, d)| w.raycast(*o, *d, max_t, filter))
            .collect();
        assert_eq!(bits(&batch), bits(&single), "max_t {max_t}");
    }
    let hits = w.raycast_batch(&jobs(), &rays, 200.0, QueryFilter::default());
    assert_eq!(hits[0].map(|h| (h.id, h.t)), Some((0, 9.0)));
    assert_eq!(hits[2].map(|h| (h.id, h.t)), Some((0, 0.0)));
    assert_eq!(hits[5], None);
    assert_eq!(hits[6], None);
}

#[test]
fn rays_stay_exact_after_steps_that_move_colliders_and_refit_the_structure() {
    let jobs = jobs();
    let mut w = CollisionWorld::new(Broadphase::Bvh);
    for i in 0..400_u32 {
        let h = u64::from(i).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let f = |s: u32| ((h >> s) & 0xFFFF) as Real / 65_535.0 * 20.0 + tol(1e-7);
        w.add(Collider::new(i, Shape::ball(0.45), [f(0), f(16), f(32)]))
            .unwrap();
    }
    let rays: Vec<([Real; 3], [Real; 3])> = (0..300_u32)
        .map(|i| {
            let f = real(i);
            (
                [f * 0.07, f * 0.05 % 20.0, 0.0],
                [0.4, 0.3 + f * 0.001, 0.7],
            )
        })
        .collect();
    for round in 0..4_u32 {
        w.step(&jobs).unwrap();
        let batch = w.raycast_batch(&jobs, &rays, 40.0, QueryFilter::default());
        for ((o, d), got) in rays.iter().zip(&batch) {
            let expected = w
                .colliders
                .iter()
                .filter_map(|c| {
                    c.shape
                        .ray_cast(c.position, *o, *d, 40.0)
                        .map(|t| (t, c.id))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            assert_eq!(
                got.map(|h| (h.t.to_bits(), h.id)),
                expected.map(|(t, id)| (t.to_bits(), id)),
                "round {round}"
            );
        }
        for i in 0..400_u32 {
            let c = *w.get(i).unwrap();
            let s = real((i + round) % 7) * 0.05;
            w.set_position(
                i,
                [
                    c.position[0] + s,
                    c.position[1] - 0.5 * s,
                    c.position[2] + 0.3,
                ],
            );
        }
    }
}

/// Colliders in contact, coincident, turned, tiny, huge and far from the origin.
fn awkward_world(offset: Real) -> Vec<Collider<3>> {
    (0..240_u32)
        .map(|i| {
            let cell = [real(i % 6), real(i / 6 % 6), real(i / 36)];
            let mut at = cell.map(|c| c * 1.1 + offset);
            if i % 17 == 0 {
                at = [offset + 1.1; 3];
            }
            let shape = match i % 5 {
                0 | 1 => Shape::ball(0.55),
                2 => Shape::cuboid([0.55, 0.3, 0.55]),
                3 => Shape::capsule(0.3, 0.25),
                _ => Shape::ball(if i % 2 == 0 { 1e-3 } else { 3.0 }),
            };
            let collider = Collider::new(i * 3, shape, at);
            if i % 4 == 0 {
                let turn = real(i % 11) * 0.1;
                collider.rotated(Rotation::from_quaternion([turn, 0.2, -turn, 1.0]))
            } else {
                collider
            }
        })
        .collect()
}

#[test]
fn rays_answer_the_same_with_a_fresh_structure_and_without_one() {
    let mut grazing = 0;
    for offset in [0.0, 0.3, 12_345.678] {
        let colliders = awkward_world(offset);
        let mut fresh = world(Broadphase::Bvh, &colliders);
        let stale = world(Broadphase::Bvh, &colliders);
        fresh.refresh(&jobs());
        assert!(stale.is_stale() && !fresh.is_stale());
        let mut rays = Vec::new();
        for (i, c) in colliders.iter().enumerate() {
            let (bounds, center) = (c.aabb(), c.position);
            // Along an axis through the centre, on the faces of the box (a ball is touched in one
            // point), and aslant.
            for axis in 0..3 {
                let (across, third) = ((axis + 1) % 3, (axis + 2) % 3);
                for face in [center[across], bounds.min[across], bounds.max[across]] {
                    let mut from = center;
                    from[across] = face;
                    from[axis] -= 9.0;
                    let mut dir = [0.0; 3];
                    dir[axis] = 1.0;
                    rays.push((from, dir));
                    dir[third] = real(u32::try_from(i % 7).unwrap()) * 0.01;
                    rays.push((from, dir));
                }
            }
            rays.push((center, [0.0; 3]));
        }
        let batches: Vec<_> = [1, 4]
            .map(|threads| {
                let jobs = JobSystem::new(threads).unwrap();
                fresh.raycast_batch(&jobs, &rays, 20.0, QueryFilter::default())
            })
            .into();
        assert_eq!(batches[0], batches[1]);
        for ((o, d), batch) in rays.iter().zip(&batches[0]) {
            for max_t in [20.0, 8.45, Real::INFINITY] {
                let filter = QueryFilter::default();
                let want = stale.raycast(*o, *d, max_t, filter);
                let got = fresh.raycast(*o, *d, max_t, filter);
                assert_eq!(got, want, "{o:?} {d:?} max_t {max_t}");
                let (mut all, mut all_stale) = (Vec::new(), Vec::new());
                fresh.raycast_all(*o, *d, max_t, filter, &mut all);
                stale.raycast_all(*o, *d, max_t, filter, &mut all_stale);
                assert_eq!(all, all_stale, "{o:?} {d:?} max_t {max_t}");
                assert_eq!(
                    all.first().copied(),
                    want,
                    "the first of all is the closest"
                );
            }
            assert_eq!(*batch, stale.raycast(*o, *d, 20.0, QueryFilter::default()));
            grazing += usize::from(batch.is_some());
        }
    }
    assert!(grazing > 1000);
}

#[test]
fn a_batch_into_a_used_list_gives_only_its_own_hits() {
    let mut w = world(Broadphase::Bvh, &awkward_world(0.0));
    w.refresh(&jobs());
    let rays = vec![([-5.0, 0.1, 0.2], [1.0, 0.0, 0.0]); 2500];
    let mut out = vec![None; 7];
    for n in [2500, 3, 0] {
        w.raycast_batch_into(&jobs(), &rays[..n], 30.0, QueryFilter::default(), &mut out);
        assert_eq!(
            out,
            w.raycast_batch(&jobs(), &rays[..n], 30.0, QueryFilter::default())
        );
        assert_eq!(out.len(), n);
    }
}

#[test]
fn batched_rays_give_the_same_hits_after_a_refit() {
    let jobs = JobSystem::new(4).unwrap();
    let turned = |k: u32| {
        let angle = f64::from(k) * 0.37;
        Rotation::from_axis_angle([0.0, 0.6, 0.8], real(angle))
    };
    let at = |k: u32| {
        let h = u64::from(k).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        [0, 16, 32].map(|shift| real(((h >> shift) & 0xFFFF) as f64 / 65_535.0 * 12.0))
    };
    let mut w = CollisionWorld::<3>::new(Broadphase::Bvh);
    for id in 0..400 {
        let shape = match id % 5 {
            0 | 1 => Shape::ball(real(0.3 + f64::from(id % 3) * 0.2)),
            2 | 3 => Shape::cuboid([real(0.4), real(0.2), real(0.7)]),
            _ => Shape::capsule(real(0.5), real(0.25)),
        };
        let mut c = Collider::new(id, shape, at(id)).layers(1 << (id % 3));
        if id % 5 == 3 || id % 10 == 4 {
            c = c.rotated(turned(id));
        }
        if id % 7 == 0 {
            c = c.sensor();
        }
        w.add(c).unwrap();
    }
    w.refresh(&jobs);
    let rays: Vec<([Real; 3], [Real; 3])> = (0..600)
        .map(|k| (at(k + 900), at(k + 5000).map(|x| x - real(6.0))))
        .collect();
    let filters = [
        QueryFilter::default(),
        QueryFilter {
            mask: 0b101,
            sensors: true,
        },
    ];
    let (mut found, mut kinds) = (0, [0; 5]);
    for round in 0..8_u32 {
        // The first rounds move and turn a few, so the structure is refit; then some leave and
        // come, so it is built again with the tree in another order.
        for id in (round..400).step_by(9) {
            let _ = w.set_position(id, at(id * 31 + round));
            let _ = w.set_rotation(id, turned(id + round));
        }
        if round >= 5 {
            let _ = w.remove(round * 11);
            let shape = Shape::ball(real(0.6));
            w.add(Collider::new(1000 + round, shape, at(round)))
                .unwrap();
        }
        // While it is stale, every ray looks at every collider: the answer to meet.
        assert!(w.is_stale());
        let want = filters.map(|f| w.raycast_batch(&jobs, &rays, real(3.0), f));
        w.refresh(&jobs);
        assert_eq!(w.refit_count() > 0, round < 5, "round {round}");
        for (filter, want) in filters.iter().zip(&want) {
            let got = w.raycast_batch(&jobs, &rays, real(3.0), *filter);
            assert_eq!(bits(&got), bits(want), "round {round}");
            // One ray at a time, with what the batch left behind.
            let one = |(o, d): &([Real; 3], [Real; 3])| w.raycast(*o, *d, real(3.0), *filter);
            let one: Vec<_> = rays.iter().map(one).collect();
            assert_eq!(bits(&one), bits(want), "round {round}, one by one");
            for hit in want.iter().flatten() {
                found += 1;
                kinds[hit.id as usize % 5] += 1;
            }
        }
    }
    assert!(
        found > 2000 && kinds.iter().all(|k| *k > 100),
        "{found} hits, {kinds:?} of each kind"
    );
}

/// The first collider a turned box, capsule or ball meets, against asking every collider.
#[test]
fn a_shape_cast_meets_the_first_collider_with_a_structure_and_without_one() {
    let shapes = [
        Shape::cuboid([0.4, 0.1, 0.7]),
        Shape::capsule(0.5, 0.2),
        Shape::ball(0.3),
    ];
    let mut colliders = awkward_world(0.0);
    for c in colliders.iter_mut().step_by(7) {
        *c = if c.id % 2 == 0 {
            c.layers(0b10)
        } else {
            c.sensor()
        };
    }
    let mut w = CollisionWorld::new(Broadphase::Bvh);
    for c in &colliders {
        w.add(*c).unwrap();
    }
    let filters = [
        QueryFilter::default(),
        QueryFilter {
            mask: 0b10,
            sensors: true,
        },
    ];
    let mut hits = 0;
    for fresh in [false, true] {
        if fresh {
            w.step(&jobs()).unwrap();
        }
        for i in 0..300_u32 {
            let turn = Rotation::from_quaternion([real(i % 7) * 0.2, 0.3, -0.1, 0.8]);
            let shape = &shapes[i as usize % 3];
            let origin = [real(i % 13) - 3.0, real(i % 9), -4.0];
            let dir = [real(i % 5) * 0.2 - 0.4, 0.3 - real(i % 4) * 0.2, 1.0];
            let max_t = if i % 6 == 0 {
                Real::INFINITY
            } else {
                real(i % 11)
            };
            for filter in filters {
                let first = colliders
                    .iter()
                    .filter(|c| filter.allows(c))
                    .filter_map(|c| {
                        let mut offset = c.position;
                        for (o, from) in offset.iter_mut().zip(origin) {
                            *o -= from;
                        }
                        let (a, b) = ((shape, &turn), (&c.shape, &c.rotation));
                        Some((c.id, crate::sweep(a, b, offset, dir, max_t)?))
                    })
                    .min_by(|a, b| a.1.t.total_cmp(&b.1.t).then(a.0.cmp(&b.0)));
                hits += u32::from(first.is_some());
                let cast = w.shape_cast((shape, &turn), origin, dir, max_t, filter);
                assert_eq!(cast, first, "{fresh} {i}");
            }
        }
    }
    assert!(hits > 400, "{hits}");
    let turn = Rotation::identity();
    let cast = |x, t| w.shape_cast((&shapes[0], &turn), [x; 3], [1.0, 0.0, 0.0], t, filters[0]);
    assert!(cast(1.1, 5.0).is_some() && cast(1.1, Real::NAN).is_none());
    assert!(cast(Real::NAN, 5.0).is_none());
}
