//! Where does a collision step spend its time? Run with
//! `cargo test --release -p atlas-collision --features profile --test integration profile_step -- --ignored --nocapture`.
//!
//! Each phase is reported as the **minimum over several repetitions** of the average of 20
//! steps: other programs loading the machine only ever make a measurement slower, so the
//! minimum is the number closest to what the code costs.
#![cfg(feature = "profile")]
#![expect(
    clippy::unwrap_used,
    missing_docs,
    reason = "a test may unwrap; benchmarks and test files are not public API"
)]

use std::collections::BTreeMap;

use atlas_collision::{Broadphase, Collider, CollisionWorld, Shape};
use atlas_jobs::JobSystem;
use atlas_math::Real;
use atlas_profile::Capture;

const STEPS: u64 = 20;
const REPEATS: usize = 5;

fn point(i: usize, side: Real) -> [Real; 3] {
    let h = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let f = |shift: u32| ((h >> shift) & 0xFFFF) as Real / 65_535.0 * side;
    [f(0), f(16), f(32)]
}

#[test]
#[ignore = "a measurement, not a check"]
fn phases_of_a_step_with_one_hundred_thousand_balls() {
    let n = 100_000;
    let side = (n as Real / 0.5).cbrt();
    let jobs = JobSystem::new(12).unwrap();
    for kind in [Broadphase::Grid { cell_size: None }, Broadphase::Bvh] {
        let mut world = CollisionWorld::new(kind);
        for i in 0..n {
            world
                .add(Collider::new(
                    u32::try_from(i).unwrap(),
                    Shape::ball(0.5),
                    point(i, side),
                ))
                .unwrap();
        }
        for _ in 0..3 {
            world.step(&jobs).unwrap(); // warm up
        }
        let mut best: BTreeMap<&'static str, f64> = BTreeMap::new();
        for _ in 0..REPEATS {
            let capture = Capture::start(4096).unwrap();
            for _ in 0..STEPS {
                world.step(&jobs).unwrap();
            }
            for stat in capture.finish().zone_stats() {
                let per_step = stat.total_ns as f64 / 1e6 / STEPS as f64;
                best.entry(stat.name)
                    .and_modify(|b| *b = b.min(per_step))
                    .or_insert(per_step);
            }
        }
        println!("--- {kind:?}, {} contacts", world.contacts().len());
        let mut rows: Vec<_> = best.into_iter().collect();
        rows.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (name, ms) in rows {
            println!("{name:<24} {ms:>8.3} ms per step (best of {REPEATS})");
        }
    }
}

/// The same measurement with balls that move a little on every step (about 4 % of a diameter),
/// which is what a simulation does: the pair cache has to earn its keep here.
#[test]
#[ignore = "a measurement, not a check"]
fn phases_of_a_step_when_the_balls_move_slowly() {
    let n = 100_000;
    let side = (n as Real / 0.5).cbrt();
    let jobs = JobSystem::new(12).unwrap();
    for reuse in [true, false] {
        let mut world = CollisionWorld::new(Broadphase::Grid { cell_size: None });
        world.set_pair_reuse(reuse);
        let mut positions: Vec<[Real; 3]> = (0..n).map(|i| point(i, side)).collect();
        for (i, p) in positions.iter().enumerate() {
            world
                .add(Collider::new(
                    u32::try_from(i).unwrap(),
                    Shape::ball(0.5),
                    *p,
                ))
                .unwrap();
        }
        let mut step_number = 0_u64;
        let mut advance = |world: &mut CollisionWorld<3>, positions: &mut Vec<[Real; 3]>| {
            step_number += 1;
            for (i, p) in positions.iter_mut().enumerate() {
                let h = (i as u64 ^ step_number.wrapping_mul(0xD6E8_FEB8_6659_FD93))
                    .wrapping_mul(0x9E37_79B9_7F4A_7C15);
                let d = |shift: u32| (((h >> shift) & 0xFFFF) as Real / 65_535.0 - 0.5) * 0.04;
                *p = [p[0] + d(0), p[1] + d(16), p[2] + d(32)];
                world.set_position(u32::try_from(i).unwrap(), *p);
            }
        };
        for _ in 0..12 {
            advance(&mut world, &mut positions);
            world.step(&jobs).unwrap(); // warm up and learn the speed
        }
        let rebuilds_before = world.broadphase_rebuilds();
        let mut best: BTreeMap<&'static str, f64> = BTreeMap::new();
        for _ in 0..REPEATS {
            let mut totals: BTreeMap<&'static str, f64> = BTreeMap::new();
            for _ in 0..STEPS {
                advance(&mut world, &mut positions);
                let capture = Capture::start(4096).unwrap();
                world.step(&jobs).unwrap();
                for stat in capture.finish().zone_stats() {
                    *totals.entry(stat.name).or_insert(0.0) += stat.total_ns as f64 / 1e6;
                }
            }
            for (name, total) in totals {
                let per_step = total / STEPS as f64;
                best.entry(name)
                    .and_modify(|b| *b = b.min(per_step))
                    .or_insert(per_step);
            }
        }
        let rebuilds = world.broadphase_rebuilds() - rebuilds_before;
        println!(
            "--- slow motion, pair reuse {reuse}: {rebuilds} rebuilds in {} steps",
            STEPS * REPEATS as u64
        );
        let mut rows: Vec<_> = best.into_iter().collect();
        rows.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (name, ms) in rows {
            println!("{name:<24} {ms:>8.3} ms per step (best of {REPEATS})");
        }
    }
}
