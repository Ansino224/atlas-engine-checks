//! Temporal coherence: reusing the candidate pairs while nothing moved far must never change a
//! result. Every test compares a world that reuses pairs with the same world that does not.
#![expect(
    clippy::unwrap_used,
    reason = "a test may unwrap; benchmarks and test files are not public API"
)]

use crate::real;
use atlas_collision::{Broadphase, Collider, CollisionWorld, Shape};
use atlas_jobs::JobSystem;
use atlas_math::Real;
use proptest::prelude::*;

fn hash(i: u64, salt: u64) -> u64 {
    (i ^ salt.wrapping_mul(0xD6E8_FEB8_6659_FD93)).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

fn unit(h: u64, shift: u32) -> Real {
    ((h >> shift) & 0xFFFF) as Real / 65_535.0
}

/// A reproducible position inside a cube of side `side`.
fn point(i: usize, side: Real) -> [Real; 3] {
    let h = hash(i as u64, 0);
    [unit(h, 0) * side, unit(h, 16) * side, unit(h, 32) * side]
}

/// A reproducible displacement of at most `amount` per axis for collider `i` at step `step`.
fn nudge(i: usize, step: u64, amount: Real) -> [Real; 3] {
    let h = hash(i as u64, step + 1);
    [
        (unit(h, 0) - 0.5) * 2.0 * amount,
        (unit(h, 16) - 0.5) * 2.0 * amount,
        (unit(h, 32) - 0.5) * 2.0 * amount,
    ]
}

fn scene(n: usize, kind: Broadphase) -> (CollisionWorld<3>, CollisionWorld<3>, Vec<[Real; 3]>) {
    let side = (n as Real / 0.5).cbrt();
    let mut reusing = CollisionWorld::new(kind);
    let mut exact = CollisionWorld::new(kind);
    exact.set_pair_reuse(false);
    let positions: Vec<[Real; 3]> = (0..n).map(|i| point(i, side)).collect();
    for (i, p) in positions.iter().enumerate() {
        let id = u32::try_from(i).unwrap();
        let shape = if i % 5 == 0 {
            Shape::cuboid([0.5, 0.4, 0.6])
        } else {
            Shape::ball(0.5)
        };
        let mut collider = Collider::new(id, shape, *p);
        collider.sensor = i % 11 == 0;
        reusing.add(collider).unwrap();
        exact.add(collider).unwrap();
    }
    (reusing, exact, positions)
}

fn same_results(a: &mut CollisionWorld<3>, b: &mut CollisionWorld<3>, what: &str) {
    assert_eq!(a.contacts(), b.contacts(), "contacts: {what}");
    assert_eq!(a.take_events(), b.take_events(), "sensor events: {what}");
}

#[test]
fn a_world_that_does_not_move_builds_its_pairs_once() {
    let jobs = JobSystem::new(4).unwrap();
    for kind in [Broadphase::Grid { cell_size: None }, Broadphase::Bvh] {
        let (mut reusing, mut exact, _) = scene(3000, kind);
        for step in 0..30 {
            reusing.step(&jobs).unwrap();
            exact.step(&jobs).unwrap();
            same_results(&mut reusing, &mut exact, &format!("{kind:?} step {step}"));
        }
        assert_eq!(reusing.broadphase_rebuilds(), 1, "{kind:?}");
        assert_eq!(
            exact.broadphase_rebuilds(),
            30,
            "reuse switched off rebuilds every step"
        );
    }
}

#[test]
fn slow_motion_reuses_the_pairs_most_of_the_time_and_stays_exact() {
    let jobs = JobSystem::new(4).unwrap();
    for kind in [Broadphase::Grid { cell_size: None }, Broadphase::Bvh] {
        let (mut reusing, mut exact, mut positions) = scene(3000, kind);
        let steps = 60;
        for step in 0..steps {
            for (i, p) in positions.iter_mut().enumerate() {
                let d = nudge(i, step, 0.01);
                *p = [p[0] + d[0], p[1] + d[1], p[2] + d[2]];
                let id = u32::try_from(i).unwrap();
                assert!(reusing.set_position(id, *p) && exact.set_position(id, *p));
            }
            reusing.step(&jobs).unwrap();
            exact.step(&jobs).unwrap();
            same_results(&mut reusing, &mut exact, &format!("{kind:?} step {step}"));
        }
        let rebuilds = reusing.broadphase_rebuilds();
        assert!(rebuilds >= 2, "it has to learn the speed first: {rebuilds}");
        assert!(
            rebuilds <= steps / 3,
            "{kind:?}: {rebuilds} rebuilds in {steps} steps"
        );
    }
}

#[test]
fn motion_faster_than_any_margin_rebuilds_every_step_and_stays_exact() {
    let jobs = JobSystem::new(3).unwrap();
    let (mut reusing, mut exact, mut positions) = scene(2000, Broadphase::Grid { cell_size: None });
    let steps = 20;
    for step in 0..steps {
        for (i, p) in positions.iter_mut().enumerate() {
            let d = nudge(i, step, 3.0);
            *p = [p[0] + d[0], p[1] + d[1], p[2] + d[2]];
            let id = u32::try_from(i).unwrap();
            reusing.set_position(id, *p);
            exact.set_position(id, *p);
        }
        reusing.step(&jobs).unwrap();
        exact.step(&jobs).unwrap();
        same_results(&mut reusing, &mut exact, &format!("step {step}"));
    }
    assert_eq!(reusing.broadphase_rebuilds(), steps);
}

#[test]
fn one_collider_teleporting_forces_a_rebuild_and_the_new_contacts_appear() {
    let jobs = JobSystem::new(2).unwrap();
    let (mut reusing, mut exact, positions) = scene(1500, Broadphase::Grid { cell_size: None });
    for _ in 0..5 {
        reusing.step(&jobs).unwrap();
        exact.step(&jobs).unwrap();
    }
    let before = reusing.broadphase_rebuilds();
    // Put collider 7 exactly on top of collider 8.
    let target = positions[8];
    assert!(reusing.set_position(7, target) && exact.set_position(7, target));
    reusing.step(&jobs).unwrap();
    exact.step(&jobs).unwrap();
    same_results(&mut reusing, &mut exact, "after the teleport");
    assert!(reusing.broadphase_rebuilds() > before);
    assert!(reusing
        .contacts()
        .iter()
        .any(|c| (c.a, c.b) == (7, 8) || (c.a, c.b) == (8, 7)));
}

#[test]
fn adding_or_removing_a_collider_never_leaves_stale_pairs() {
    let jobs = JobSystem::new(2).unwrap();
    let (mut reusing, mut exact, positions) = scene(1000, Broadphase::Bvh);
    for _ in 0..4 {
        reusing.step(&jobs).unwrap();
        exact.step(&jobs).unwrap();
    }
    let extra = Collider::new(5_000, Shape::ball(0.5), positions[3]);
    reusing.add(extra).unwrap();
    exact.add(extra).unwrap();
    reusing.step(&jobs).unwrap();
    exact.step(&jobs).unwrap();
    same_results(&mut reusing, &mut exact, "after add");
    assert!(reusing.remove(3) && exact.remove(3));
    reusing.step(&jobs).unwrap();
    exact.step(&jobs).unwrap();
    same_results(&mut reusing, &mut exact, "after remove");
    // An id that sorts before the others reorders the storage.
    let early = Collider::new(0, Shape::ball(0.5), positions[9]);
    assert!(reusing.remove(0) && exact.remove(0));
    reusing.add(early).unwrap();
    exact.add(early).unwrap();
    reusing.step(&jobs).unwrap();
    exact.step(&jobs).unwrap();
    same_results(&mut reusing, &mut exact, "after re-adding the first id");
}

#[test]
fn the_pair_cache_gives_the_same_results_with_any_number_of_threads() {
    let run = |threads: usize| {
        let jobs = JobSystem::new(threads).unwrap();
        let (mut world, _, mut positions) = scene(2500, Broadphase::Grid { cell_size: None });
        let mut log = Vec::new();
        for step in 0..25 {
            for (i, p) in positions.iter_mut().enumerate() {
                let d = nudge(i, step, 0.02);
                *p = [p[0] + d[0], p[1] + d[1], p[2] + d[2]];
                world.set_position(u32::try_from(i).unwrap(), *p);
            }
            world.step(&jobs).unwrap();
            log.push((
                world.contacts().to_vec(),
                world.take_events(),
                world.broadphase_rebuilds(),
            ));
        }
        log
    };
    let one = run(1);
    for threads in [2, 5] {
        assert_eq!(one, run(threads), "{threads} threads");
    }
}

#[test]
fn replacing_one_collider_by_another_between_steps_keeps_the_count_and_must_still_be_exact() {
    // The number of colliders does not change, so only an explicit invalidation can protect the
    // cached pairs: after `remove` the storage was reshuffled under them.
    let jobs = JobSystem::new(2).unwrap();
    for kind in [Broadphase::Grid { cell_size: None }, Broadphase::Bvh] {
        let (mut reusing, mut exact, positions) = scene(1200, kind);
        for _ in 0..4 {
            reusing.step(&jobs).unwrap();
            exact.step(&jobs).unwrap();
        }
        for round in 0..6_u32 {
            let victim = 100 + round * 37;
            let newcomer = Collider::new(
                10_000 + round,
                Shape::ball(0.5),
                positions[(round * 11 % 900) as usize],
            );
            assert!(reusing.remove(victim) && exact.remove(victim));
            reusing.add(newcomer).unwrap();
            exact.add(newcomer).unwrap();
            reusing.step(&jobs).unwrap();
            exact.step(&jobs).unwrap();
            same_results(&mut reusing, &mut exact, &format!("{kind:?} round {round}"));
        }
    }
}

#[test]
fn a_pair_that_closes_in_while_the_cached_pairs_are_reused_is_still_found() {
    // Two balls start with a gap of 0.4 and move towards each other by 0.03 per step each:
    // the margin learned from that speed (0.24) covers the whole approach, so their contact
    // appears in the middle of a run of steps that reuse the pairs. The pair must be in the
    // list from the rebuild, which needs the query to reach the merely-close neighbours.
    let jobs = JobSystem::new(2).unwrap();
    for kind in [Broadphase::Grid { cell_size: None }, Broadphase::Bvh] {
        let mut reusing = CollisionWorld::new(kind);
        let mut exact = CollisionWorld::new(kind);
        exact.set_pair_reuse(false);
        let mut add = |id: u32, position: [Real; 3]| {
            let c = Collider::new(id, Shape::ball(0.5), position);
            reusing.add(c).unwrap();
            exact.add(c).unwrap();
        };
        add(1, [0.0, 0.0, 0.0]);
        add(2, [1.4, 0.0, 0.0]);
        for i in 0..200_u32 {
            add(10 + i, [100.0 + real(i) * 3.0, 50.0, 0.0]); // far away background
        }
        let (mut a, mut b) = ((0.0 as Real), (1.4 as Real));
        let mut contact_seen_while_reusing = false;
        for step in 0..9 {
            if step > 0 {
                a += 0.03;
                b -= 0.03;
                for world in [&mut reusing, &mut exact] {
                    world.set_position(1, [a, 0.0, 0.0]);
                    world.set_position(2, [b, 0.0, 0.0]);
                }
            }
            let before = reusing.broadphase_rebuilds();
            reusing.step(&jobs).unwrap();
            exact.step(&jobs).unwrap();
            same_results(&mut reusing, &mut exact, &format!("{kind:?} step {step}"));
            let touching = reusing.contacts().iter().any(|c| (c.a, c.b) == (1, 2));
            if touching && reusing.broadphase_rebuilds() == before {
                contact_seen_while_reusing = true;
            }
        }
        assert!(
            contact_seen_while_reusing,
            "{kind:?}: the contact has to appear on a step that reused the pairs"
        );
    }
}

/// A fixed collider moved towards a moving one while the pairs are reused: both may come up to
/// the margin closer, so the candidates have to hold pairs two margins apart.
#[test]
fn a_fixed_collider_that_meets_a_moving_one_is_seen_while_pairs_are_reused() {
    let jobs = JobSystem::new(1).unwrap();
    for kind in [Broadphase::Grid { cell_size: None }, Broadphase::Bvh] {
        for start in 0..40_i32 {
            let mut reusing = CollisionWorld::new(kind);
            let mut exact = CollisionWorld::new(kind);
            exact.set_pair_reuse(false);
            // Closing by 0.02 a step, 0.01 each, from another distance in every round.
            let mut gap = 0.05 + real(start) * 0.004;
            let shape = Shape::cuboid([0.5; 3]);
            for world in [&mut reusing, &mut exact] {
                world.add(Collider::new(1, shape, [0.0; 3])).unwrap();
                let wall = Collider::new(2, shape, [1.0 + gap, 0.0, 0.0]).fixed();
                world.add(wall).unwrap();
            }
            let (mut near, mut far) = (0.0, 1.0 + gap);
            for step in 0..30 {
                for world in [&mut reusing, &mut exact] {
                    assert!(world.set_position(1, [near, 0.0, 0.0]));
                    assert!(world.set_position(2, [far, 0.0, 0.0]));
                    world.step(&jobs).unwrap();
                }
                same_results(
                    &mut reusing,
                    &mut exact,
                    &format!("{kind:?} start {start} step {step} gap {gap}"),
                );
                near += 0.01;
                far -= 0.01;
                gap -= 0.02;
            }
            assert!(!exact.contacts().is_empty(), "they met");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Whatever the mix of small moves, big moves, teleports and removals, every step gives
    /// exactly what the world without pair reuse gives.
    #[test]
    fn reuse_never_changes_a_result(
        n in 20_usize..160,
        seed in any::<u64>(),
        moves in proptest::collection::vec((0.0..(2.5 as Real), 0_usize..4), 1..14),
        bvh in any::<bool>(),
        threads in 1_usize..4,
    ) {
        let kind = if bvh { Broadphase::Bvh } else { Broadphase::Grid { cell_size: None } };
        let jobs = JobSystem::new(threads).unwrap();
        let (mut reusing, mut exact, mut positions) = scene(n, kind);
        let side = (n as Real / 0.5).cbrt();
        for (step, (amount, special)) in moves.iter().enumerate() {
            for (i, p) in positions.iter_mut().enumerate() {
                let d = nudge(i, seed ^ step as u64, *amount * 0.2);
                *p = [p[0] + d[0], p[1] + d[1], p[2] + d[2]];
                let id = u32::try_from(i).unwrap();
                reusing.set_position(id, *p);
                exact.set_position(id, *p);
            }
            if *special == 1 {
                // A teleport of one collider.
                let i = usize::try_from(hash(seed, step as u64) % n as u64).unwrap();
                let to = point(i + 1000 + step, side);
                positions[i] = to;
                let id = u32::try_from(i).unwrap();
                reusing.set_position(id, to);
                exact.set_position(id, to);
            }
            if *special == 2 && positions.len() > 10 {
                let id = u32::try_from(hash(seed, step as u64 + 7) % positions.len() as u64).unwrap();
                reusing.remove(id);
                exact.remove(id);
                // Keep `positions` aligned by ids: the removed collider stops being moved.
                let _ = id;
            }
            reusing.step(&jobs).unwrap();
            exact.step(&jobs).unwrap();
            prop_assert_eq!(reusing.contacts(), exact.contacts(), "step {}", step);
            prop_assert_eq!(reusing.take_events(), exact.take_events(), "step {}", step);
        }
    }
}
