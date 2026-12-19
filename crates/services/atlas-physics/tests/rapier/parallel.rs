//! Rapier's `parallel` feature (PH-9): a step run on 1, 2, 4 or 8 threads gives the hash of
//! the serial build. Without `rapier-parallel` the same tests pin the serial hashes, so the
//! two builds are compared through one golden per scene.

use atlas_jobs::JobSystem;
use atlas_math::{Real, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{BodyDesc, BodyId, BodyKind, PhysicsBackend, Shape};

use crate::common::{ground, pyramid, world};

/// The thread counts of the engine pool a step runs in (Rapier's `parallel` uses that pool).
const THREADS: [usize; 4] = [1, 2, 4, 8];

/// The input of tick `tick`: a sideways kick to one body every 15 ticks.
fn input(world: &mut dyn PhysicsBackend, bodies: &[BodyId], tick: u64) {
    if tick % 15 == 7 {
        let body = bodies[(tick as usize / 15) % bodies.len()];
        world
            .apply_impulse_at_point(body, Vec3::new(400.0, 0.0, 150.0), Vec3::new(0.0, 0.4, 0.0))
            .unwrap();
    }
}

/// A ground and 10 x 10 x 10 cubes in touching columns, each layer shifted a little so the
/// block slumps (the scene of `benches/pile.rs`).
fn pile(world: &mut dyn PhysicsBackend) -> Vec<BodyId> {
    ground(world);
    let cube = Shape::Box {
        half_extents: Vec3::splat(0.5),
    };
    (0..1000_u16)
        .map(|i| {
            let (x, z, layer) = (i % 10, (i / 10) % 10, i / 100);
            let shift = Real::from(layer % 3) * 0.2;
            let position = Vec3::new(
                Real::from(x) * 1.01 + shift,
                0.505 + Real::from(layer) * 1.01,
                Real::from(z) * 1.01 + shift * 0.5,
            );
            let desc = BodyDesc::new(BodyKind::Dynamic, cube.clone(), position);
            world.add_body(&desc).unwrap()
        })
        .collect()
}

/// Builds a scene with `build`, then runs `ticks` steps with inputs, every step inside a pool
/// of `threads`; returns the final state hash.
fn hash_on(threads: usize, build: fn(&mut dyn PhysicsBackend) -> Vec<BodyId>, ticks: u64) -> u64 {
    let jobs = JobSystem::new(threads).unwrap();
    let mut world: RapierBackend = world();
    let bodies = build(&mut world);
    for tick in 0..ticks {
        input(&mut world, &bodies, tick);
        jobs.run(|| world.step()).unwrap();
    }
    world.state_hash()
}

fn pyramid_of_six(world: &mut dyn PhysicsBackend) -> Vec<BodyId> {
    pyramid(world, 6)
}

/// The hashes of the serial build (`rapier`, f64, `parallel` off), 2026-12-19.
#[cfg(not(feature = "rapier-f32"))]
const SERIAL_PYRAMID: u64 = 13_650_805_705_134_387_215; // fixed: golden of the serial build
#[cfg(not(feature = "rapier-f32"))]
const SERIAL_PILE: u64 = 16_159_669_989_523_054_382; // fixed: golden of the serial build

#[test]
fn parallel_steps_give_the_same_hash_as_serial() {
    let pyramid_hash = hash_on(1, pyramid_of_six, 240);
    let pile_hash = hash_on(1, pile, 30);
    for threads in THREADS {
        assert_eq!(
            hash_on(threads, pyramid_of_six, 240),
            pyramid_hash,
            "{threads}"
        );
        assert_eq!(hash_on(threads, pile, 30), pile_hash, "{threads}");
    }
    #[cfg(not(feature = "rapier-f32"))]
    assert_eq!(
        (pyramid_hash, pile_hash),
        (SERIAL_PYRAMID, SERIAL_PILE),
        "serial golden"
    );
}

/// Only with `rapier-parallel`: the serial build is one thread whatever the pool, and its
/// repeats are `determinism_same_hash_across_runs_and_thread_counts`. Twelve ticks of the
/// awake pile keep the 40 runs short in a debug build.
#[cfg(feature = "rapier-parallel")]
#[test]
fn rapier_parallel_pile_same_hash_over_ten_runs() {
    let reference = hash_on(1, pile, 12);
    for run in 0..10 {
        for threads in THREADS {
            assert_eq!(
                hash_on(threads, pile, 12),
                reference,
                "run {run}, {threads}"
            );
        }
    }
}
