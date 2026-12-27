//! Rapier's `parallel` feature (PH-9): a step run on 1, 2, 4 or 8 threads gives the hash of
//! the serial build. Without `rapier-parallel` the same tests pin the serial hashes, so the
//! two builds are compared through one golden per scene. Each world steps in a pool of its own
//! (PH-9b, L-physics-33): several worlds stepped at once in one engine pool never hang.

use std::sync::mpsc;
use std::time::Duration;

use atlas_jobs::JobSystem;
use atlas_math::{Real, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{BodyDesc, BodyId, BodyKind, PhysicsBackend, PhysicsSettings, Shape};

use crate::common::{ground, pyramid, world};

/// The thread counts of the engine pool a step runs in and of the world's own pool.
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
    pile_of(world, 1000)
}

/// The first `count` cubes of [`pile`] (whole layers of 100), on the ground.
fn pile_of(world: &mut dyn PhysicsBackend, count: u16) -> Vec<BodyId> {
    ground(world);
    let cube = Shape::Box {
        half_extents: Vec3::splat(0.5),
    };
    (0..count)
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
/// of `threads` and with a world pool of `threads`; returns the final state hash.
fn hash_on(threads: usize, build: fn(&mut dyn PhysicsBackend) -> Vec<BodyId>, ticks: u64) -> u64 {
    let jobs = JobSystem::new(threads).unwrap();
    let mut world = RapierBackend::with_threads(PhysicsSettings::default(), threads).unwrap();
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

/// Guards a test that hung before PH-9b: it fails after `HANG` instead of never ending. Only a
/// hang guard (the work takes seconds), so it is long enough for a loaded machine.
const HANG: Duration = Duration::from_mins(5); // fixed: hang guard of the worker brief, at least 5 minutes

/// Runs `work` on a thread of its own and returns its result, or fails after [`HANG`]. A hung
/// thread is left behind; the test process ends with the run.
fn within_hang<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx.recv_timeout(HANG)
        .expect("the steps did not end: a hang (L-physics-33)")
}

/// A world of 200 cubes with its own pool of `threads` (enough candidates for Rapier's
/// broadcast and a deferred tree optimisation in every step).
fn small_pile(threads: usize) -> (RapierBackend, Vec<BodyId>) {
    let mut world = RapierBackend::with_threads(PhysicsSettings::default(), threads).unwrap();
    let bodies = pile_of(&mut world, 200);
    (world, bodies)
}

/// Ticks of [`eight_worlds_step_at_once_without_a_hang`].
const EIGHT_TICKS: u64 = 20; // fixed: enough steps for the kicks and the slump to start

#[test]
fn eight_worlds_step_at_once_without_a_hang() {
    let hashes = within_hang(|| {
        let reference = {
            let (mut world, bodies) = small_pile(1);
            for tick in 0..EIGHT_TICKS {
                input(&mut world, &bodies, tick);
                world.step().unwrap();
            }
            world.state_hash()
        };
        let mut out = Vec::new();
        for threads in THREADS {
            let jobs = JobSystem::new(threads).unwrap();
            let mut worlds: Vec<_> = (0..8).map(|_| small_pile(threads)).collect();
            for tick in 0..EIGHT_TICKS {
                jobs.parallel_for_each_mut(&mut worlds, |(world, bodies)| {
                    input(world, bodies, tick);
                    world.step().unwrap();
                });
            }
            out.push((
                threads,
                worlds
                    .iter()
                    .map(|(w, _)| w.state_hash())
                    .collect::<Vec<_>>(),
            ));
        }
        // Whole runs at once, each in one job (where PH-9 hung): a worker waiting inside one
        // step may take another world's job on top of it.
        let pyramid_hash = hash_on(1, pyramid_of_six, 240);
        for threads in THREADS {
            let jobs = JobSystem::new(threads).unwrap();
            let mut runs = vec![0_u64; 8];
            jobs.parallel_for_each_mut(&mut runs, |hash| {
                let mut world =
                    RapierBackend::with_threads(PhysicsSettings::default(), threads).unwrap();
                let bodies = pyramid_of_six(&mut world);
                for tick in 0..240 {
                    input(&mut world, &bodies, tick);
                    world.step().unwrap();
                }
                *hash = world.state_hash();
            });
            // A run with the pyramid's hash maps to `reference`: one check below covers both.
            out.push((
                threads,
                runs.iter().map(|h| h ^ pyramid_hash ^ reference).collect(),
            ));
        }
        (reference, out)
    });
    let (reference, out) = hashes;
    for (threads, hashes) in out {
        assert!(
            hashes.iter().all(|h| *h == reference),
            "{threads} threads: {hashes:?}"
        );
    }
}

#[test]
fn each_world_steps_in_a_pool_of_its_own_size() {
    for threads in THREADS {
        let world = RapierBackend::with_threads(PhysicsSettings::default(), threads).unwrap();
        let expected = if cfg!(feature = "rapier-parallel") {
            threads
        } else {
            1
        };
        assert_eq!(world.step_threads(), expected, "{threads}");
    }
    // A world made with `new` has a pool of one: never the caller's pool.
    assert_eq!(world().step_threads(), 1);
    assert!(RapierBackend::with_threads(PhysicsSettings::default(), 0).is_err());
}

#[test]
fn a_restored_world_keeps_its_own_pool() {
    let (mut world, bodies) = small_pile(4);
    let saved = world.save_state().unwrap();
    for tick in 0..5 {
        input(&mut world, &bodies, tick);
        world.step().unwrap();
    }
    world.restore_state(&saved).unwrap();
    let expected = if cfg!(feature = "rapier-parallel") {
        4
    } else {
        1
    };
    assert_eq!(world.step_threads(), expected);
    // Restored worlds stepped at once still end.
    within_hang(move || {
        let jobs = JobSystem::new(4).unwrap();
        let mut worlds = vec![(world, bodies)];
        worlds.extend((0..3).map(|_| small_pile(4)));
        for tick in 0..5 {
            jobs.parallel_for_each_mut(&mut worlds, |(world, bodies)| {
                input(world, bodies, tick);
                world.step().unwrap();
            });
        }
    });
}
