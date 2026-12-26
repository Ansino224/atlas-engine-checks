//! Many worlds on one pool of threads, lent for a step.

use std::sync::mpsc;
use std::time::Duration;

use atlas_jobs::{JobSystem, Perturbation};
use atlas_math::{Real, Vec3};
use atlas_physics::own::OwnBackend;
use atlas_physics::{BodyId, BodyState, PhysicsBackend};

use crate::common::{ball, boxed, dynamic, ground, pile, run, world};

/// Guards against a hang only.
const HANG: Duration = Duration::from_mins(5);

/// A floor and four bodies that fall on each other, a little different in each world.
fn five(number: u8) -> OwnBackend {
    let mut world = world();
    ground(&mut world);
    let x = 0.01 * Real::from(number);
    for (i, shape) in (0_u8..).zip([
        boxed(0.5, 0.4, 0.5),
        ball(0.4),
        boxed(0.3, 0.3, 0.6),
        ball(0.3),
    ]) {
        let at = Vec3::new(x * Real::from(i), 0.6 + Real::from(i), 0.1);
        dynamic(&mut world, shape, at);
    }
    world
}

/// A mixed pile with a block of balls over it: 105 bodies and a floor.
fn many(number: u8) -> OwnBackend {
    let mut world = world();
    pile(&mut world);
    for i in 0..60_u8 {
        let at = Vec3::new(
            Real::from(i % 6),
            6.5 + Real::from(i / 6),
            0.01 * Real::from(number),
        );
        dynamic(&mut world, ball(0.4), at);
    }
    world
}

/// Every hash of a world that steps by itself.
fn alone(mut world: OwnBackend) -> Vec<u64> {
    (0..90)
        .map(|_| {
            world.step().unwrap();
            world.state_hash()
        })
        .collect()
}

/// Every hash of twenty worlds that step at once on the threads of one pool.
fn together(jobs: &JobSystem, make: fn(u8) -> OwnBackend) -> Vec<Vec<u64>> {
    let mut worlds: Vec<_> = (0..20).map(|number| (make(number), Vec::new())).collect();
    for _ in 0..90 {
        jobs.parallel_for_each_mut(&mut worlds, |(world, hashes)| {
            world.step_on(jobs).unwrap();
            hashes.push(world.state_hash());
        });
    }
    worlds.into_iter().map(|(_, hashes)| hashes).collect()
}

/// A world that is lent a pool has no thread of its own, small or large. One that steps without
/// a pool makes a thread only when it is too large for the thread that calls it.
#[test]
fn twenty_worlds_make_no_thread() {
    let jobs = JobSystem::new(2).unwrap();
    for (make, by_itself) in [(five as fn(u8) -> OwnBackend, 0), (many, 1)] {
        let mut worlds: Vec<_> = (0..20).map(make).collect();
        for _ in 0..3 {
            for world in &mut worlds {
                let boxed: &mut dyn PhysicsBackend = world;
                boxed.step_on(&jobs).unwrap();
            }
        }
        assert!(worlds.iter().all(|world| world.own_threads() == 0));
        worlds[0].step().unwrap();
        assert_eq!(worlds[0].own_threads(), by_itself);
    }
    let asked = OwnBackend::with_threads(world().settings(), 3).unwrap();
    assert_eq!(asked.own_threads(), 3);
}

#[test]
fn a_world_has_the_hash_it_has_alone() {
    for make in [five as fn(u8) -> OwnBackend, many] {
        let wanted: Vec<_> = (0..20).map(|number| alone(make(number))).collect();
        assert_ne!(wanted[0], wanted[1]);
        for threads in [1, 2, 4, 8] {
            for order in [Perturbation::None, Perturbation::Reverse] {
                let jobs = JobSystem::with_perturbation(threads, order).unwrap();
                assert_eq!(
                    wanted,
                    together(&jobs, make),
                    "{threads} threads, {order:?}"
                );
            }
        }
    }
}

/// The only worker of the pool is busy until the small world has made its step.
#[test]
fn a_small_world_waits_for_no_thread() {
    let jobs = JobSystem::new(1).unwrap();
    let (busy, is_busy) = mpsc::channel();
    let (stepped, has_stepped) = mpsc::channel();
    let mut world = five(0);
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            jobs.run(move || {
                busy.send(()).unwrap();
                has_stepped.recv_timeout(HANG)
            })
        });
        is_busy.recv_timeout(HANG).unwrap();
        for _ in 0..60 {
            world.step_on(&jobs).unwrap();
        }
        // The worker may have given up, and then says so below.
        let _ = stepped.send(());
        assert!(
            worker.join().unwrap().is_ok(),
            "the step waited for the pool"
        );
    });
    assert_eq!(world.state_hash(), alone(five(0))[59]);
}

/// A few bodies move the same whether the world is small enough to be searched on the calling
/// thread or not: here because of balls far below that nothing touches. It crosses the limit
/// both ways while the bodies fall.
#[test]
fn a_world_that_grows_and_shrinks_steps_as_before() {
    let states = |far: bool| -> Vec<Vec<BodyState>> {
        let mut world = world();
        let near = pile_of_few(&mut world);
        let mut balls = Vec::new();
        (0..120)
            .map(|step| {
                if far && step % 20 == 10 {
                    balls = (0..100_u8)
                        .map(|i| {
                            let at = Vec3::new(3.0 * Real::from(i), -500.0, 0.0);
                            dynamic(&mut world, ball(0.5), at)
                        })
                        .collect();
                }
                if far && step % 20 == 0 {
                    for ball in balls.drain(..) {
                        world.remove_body(ball).unwrap();
                    }
                }
                run(&mut world, 1);
                near.iter().map(|b| world.body(*b).unwrap()).collect()
            })
            .collect()
    };
    assert_eq!(states(false), states(true));
}

/// Sixteen boxes that fall on a floor and on each other.
fn pile_of_few(world: &mut OwnBackend) -> Vec<BodyId> {
    ground(world);
    (0..16_u8)
        .map(|i| {
            let at = Vec3::new(
                0.8 * Real::from(i % 3),
                0.5 + 0.9 * Real::from(i / 3),
                0.7 * Real::from(i % 2),
            );
            dynamic(world, boxed(0.4, 0.4, 0.5), at)
        })
        .collect()
}

/// Rapier keeps to its own threads, and steps all the same.
#[cfg(any(feature = "rapier", feature = "rapier-f32"))]
#[test]
fn a_backend_that_uses_no_lent_pool_steps_as_before() {
    let jobs = JobSystem::new(2).unwrap();
    let settings = atlas_physics::PhysicsSettings::default();
    let [mut lent, mut plain] =
        [0, 1].map(|_| atlas_physics::rapier::RapierBackend::new(settings).unwrap());
    pile(&mut lent);
    pile(&mut plain);
    for _ in 0..30 {
        assert_eq!(lent.step_on(&jobs).unwrap(), plain.step().unwrap());
    }
    assert_eq!(lent.state_hash(), plain.state_hash());
}
