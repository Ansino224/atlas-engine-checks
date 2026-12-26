//! The flock of the `schedule` bench does the work it is named after.
#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

#[path = "../benches/flock/mod.rs"]
mod flock;

use atlas_math::{Real, Vec3};
use atlas_sim::Simulation;

use flock::{advance, flock, steer, Place, Speed, SIGHT};

const HALF: Real = 15.0;

fn agents(sim: &Simulation) -> Vec<(Vec3, Vec3)> {
    let world = &sim.world;
    world
        .iter_entities()
        .map(|e| {
            (
                world.get::<Place>(e).unwrap().0,
                world.get::<Speed>(e).unwrap().0,
            )
        })
        .collect()
}

#[test]
fn a_flock_tick_equals_looking_at_every_other_agent() {
    let mut sim = flock(600, HALF, 4).unwrap();
    let before = agents(&sim);
    assert_eq!(before.len(), 600);
    let dt = 1.0 / 64.0;
    sim.step().unwrap();
    let mut seen = 0;
    for (i, (place, speed)) in agents(&sim).into_iter().enumerate() {
        let (p, v) = before[i];
        let near: Vec<_> = (0..before.len())
            .filter(|&j| j != i && (before[j].0 - p).length_squared() <= SIGHT * SIGHT)
            .map(|j| before[j])
            .collect();
        seen += near.len();
        let (want_place, want_speed) = advance(p, steer(p, v, near.into_iter(), dt), HALF, dt);
        assert!((place - want_place).length() < 1e-9, "agent {i}");
        assert!((speed - want_speed).length() < 1e-9, "agent {i}");
    }
    assert!(seen > 600, "the agents must see each other: {seen}");
}

#[test]
fn a_flock_is_the_same_on_1_and_4_threads() {
    let run = |threads| {
        let mut sim = flock(5_000, 2.0 * HALF, threads).unwrap();
        for _ in 0..5 {
            sim.step().unwrap();
        }
        agents(&sim)
    };
    assert!(run(1) == run(4), "the threads changed the flock");
}
