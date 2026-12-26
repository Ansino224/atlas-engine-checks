//! Saved states, rollback, determinism, the fixed-step driver and the overflow flag.

use crate::common::tol;
use atlas_jobs::JobSystem;
use atlas_math::{Quat, Real, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, FixedStep, Limits, PhysicsBackend, PhysicsSettings, PhysicsState,
    Shape, SolverSettings,
};

use crate::common::{bits, cube, ground, pyramid, run, weightless, world};

/// The input of tick `tick`: a sideways kick to one body every 15 ticks.
fn input(world: &mut dyn PhysicsBackend, bodies: &[BodyId], tick: u64) {
    if tick % 15 == 7 {
        let body = bodies[(tick as usize / 15) % bodies.len()];
        world
            .apply_impulse_at_point(body, Vec3::new(400.0, 0.0, 150.0), Vec3::new(0.0, 0.4, 0.0))
            .unwrap();
    }
}

#[test]
fn save_restore_round_trip_same_hash() {
    let mut world = world();
    let bodies = pyramid(&mut world, 4);
    run(&mut world, 30);
    let saved = world.save_state().unwrap();
    let at_save = world.state_hash();
    let positions: Vec<_> = bodies.iter().map(|b| world.body(*b).unwrap()).collect();
    run(&mut world, 30);
    assert_ne!(world.state_hash(), at_save);
    world.restore_state(&saved).unwrap();
    assert_eq!(world.tick(), 30);
    assert_eq!(world.state_hash(), at_save);
    let restored: Vec<_> = bodies.iter().map(|b| world.body(*b).unwrap()).collect();
    assert_eq!(restored, positions);
    // A body added after the save is gone after the restore.
    let mut later = world.save_state().unwrap();
    let extra = cube(&mut world, Vec3::new(20.0, 1.0, 0.0));
    world.restore_state(&later).unwrap();
    assert!(world.body(extra).is_err());
    // Another backend's state is refused.
    later = PhysicsState::new("other", 0, Box::new(()));
    let error = world.restore_state(&later).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PHYS-0004");
}

/// The hash at tick 0 of a weightless world holding one cube made by `edit`.
fn one_cube_hash(edit: impl Fn(&mut BodyDesc)) -> u64 {
    let mut world = weightless();
    let mut desc = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Box {
            half_extents: Vec3::splat(0.5),
        },
        Vec3::ZERO,
    );
    edit(&mut desc);
    world.add_body(&desc).unwrap();
    world.state_hash()
}

#[test]
fn hash_follows_every_simulated_value() {
    let base = one_cube_hash(|_| {});
    assert_eq!(one_cube_hash(|_| {}), base);
    let changed = [
        one_cube_hash(|d| d.position.x = 1.0e-9),
        one_cube_hash(|d| d.rotation = Quat::from_rotation_y(1.0e-6)),
        one_cube_hash(|d| d.linear_velocity.y = 1.0e-9),
        one_cube_hash(|d| d.angular_velocity.z = 1.0e-9),
    ];
    for (i, hash) in changed.iter().enumerate() {
        assert_ne!(*hash, base, "change {i}");
    }
    // A step that moves nothing still changes the tick, and so the hash.
    let mut world = weightless();
    cube(&mut world, Vec3::ZERO);
    let before = world.state_hash();
    world.step().unwrap();
    assert_eq!(world.tick(), 1);
    assert_ne!(world.state_hash(), before);
}

#[test]
fn rollback_replays_to_same_hash() {
    let mut world = world();
    let bodies = pyramid(&mut world, 4);
    let mut hashes = Vec::new();
    let mut saved = None;
    for tick in 0..120 {
        if tick == 60 {
            saved = Some(world.save_state().unwrap());
        }
        input(&mut world, &bodies, tick);
        world.step().unwrap();
        hashes.push(world.state_hash());
    }
    let saved = saved.unwrap();
    // Roll back 60 ticks, replay the same inputs: every tick matches. Twice, from one state.
    for _ in 0..2 {
        world.restore_state(&saved).unwrap();
        assert_eq!(world.tick(), 60);
        for tick in 60..120 {
            input(&mut world, &bodies, tick);
            world.step().unwrap();
            assert_eq!(world.state_hash(), hashes[tick as usize], "tick {tick}");
        }
    }
}

/// Builds the stacked-boxes scene and runs it with inputs; returns the final hash.
fn stacked_boxes_hash() -> u64 {
    let mut world = world();
    let bodies = pyramid(&mut world, 6);
    for tick in 0..240 {
        input(&mut world, &bodies, tick);
        world.step().unwrap();
    }
    world.state_hash()
}

#[test]
fn determinism_same_hash_across_runs_and_thread_counts() {
    let reference = stacked_boxes_hash();
    assert_eq!(stacked_boxes_hash(), reference);
    for threads in [1, 2, 4, 8] {
        let jobs = JobSystem::new(threads).unwrap();
        let mut hashes = vec![0_u64; 8];
        jobs.parallel_for_each_mut(&mut hashes, |hash| *hash = stacked_boxes_hash());
        assert!(
            hashes.iter().all(|h| *h == reference),
            "{threads} threads: {hashes:?}"
        );
    }
    // The scene moved: the hash is not the one of the untouched pile.
    let mut still = world();
    pyramid(&mut still, 6);
    assert_ne!(still.state_hash(), reference);
}

#[test]
fn catch_up_is_capped_and_lost_time_reported() {
    let mut world = world();
    ground(&mut world);
    cube(&mut world, Vec3::new(0.0, 1.0, 0.0));
    let mut driver = FixedStep::new(5).unwrap();
    // A normal frame: two steps of 1/60 in 1/30.
    let normal = driver.run(&mut world, 1.0 / 30.0).unwrap();
    assert_eq!(normal.advance.steps, 2);
    assert!(normal.advance.lost_time.abs() < tol(1e-12));
    assert_eq!(world.tick(), 2);
    // A one-second hitch: 60 steps due, 5 run, 55 steps of time reported lost.
    let hitch = driver.run(&mut world, 1.0).unwrap();
    assert_eq!(hitch.advance.steps, 5);
    assert!(
        (hitch.advance.lost_time - 55.0 / 60.0).abs() < tol(1e-9),
        "{hitch:?}"
    );
    assert_eq!(world.tick(), 7);
    assert!(driver.leftover() < world.settings().dt);
    assert!(!hitch.overflow);
}

#[test]
fn overflow_flag_reports_limits() {
    let mut roomy = world();
    pyramid(&mut roomy, 2);
    run(&mut roomy, 1);
    assert!(!roomy.step().unwrap().overflow);
    let mut tight = RapierBackend::new(PhysicsSettings {
        limits: Limits {
            max_bodies: 4,
            max_contact_pairs: 1_000,
        },
        ..PhysicsSettings::default()
    })
    .unwrap();
    assert_eq!(tight.settings().limits.max_bodies, 4);
    pyramid(&mut tight, 2);
    let report = tight.step().unwrap();
    assert_eq!(report.bodies, 4);
    assert!(!report.overflow, "4 bodies fit a limit of 4");
    cube(&mut tight, Vec3::new(9.0, 0.5, 0.0));
    let report = tight.step().unwrap();
    assert_eq!(report.bodies, 5);
    assert!(report.overflow);
    // The driver passes the flag on when any step of the frame overflowed.
    let frame = FixedStep::new(3).unwrap().run(&mut tight, 0.05).unwrap();
    assert_eq!(frame.advance.steps, 3);
    assert!(frame.overflow);
    let mut few_pairs = RapierBackend::new(PhysicsSettings {
        limits: Limits {
            max_bodies: 100,
            max_contact_pairs: 1,
        },
        ..PhysicsSettings::default()
    })
    .unwrap();
    pyramid(&mut few_pairs, 3);
    run(&mut few_pairs, 5);
    let report = few_pairs.step().unwrap();
    assert!(report.contact_pairs > 1, "{report:?}");
    assert!(report.overflow);
    // Exactly at the pair limit is not an overflow.
    let mut exact = RapierBackend::new(PhysicsSettings {
        limits: Limits {
            max_bodies: 100,
            max_contact_pairs: report.contact_pairs,
        },
        ..PhysicsSettings::default()
    })
    .unwrap();
    pyramid(&mut exact, 3);
    run(&mut exact, 5);
    let same = exact.step().unwrap();
    assert_eq!(same.contact_pairs, report.contact_pairs);
    assert!(!same.overflow);
}

/// Rapier's own solver defaults (4 substeps, contacts at 30 Hz and 60 Hz against fixed
/// bodies, depenetration at 3 m/s, every contact point pushed), the solver of the worlds
/// before PF-1 (2026-11-30).
fn rapier_defaults() -> RapierBackend {
    RapierBackend::new(PhysicsSettings {
        solver: SolverSettings {
            substeps: 4,
            contact_hertz: 30.0,
            depenetration_speed: 3.0,
            deep_contact: None,
        },
        ..PhysicsSettings::default()
    })
    .unwrap()
}

/// A pile whose cubes all report contact impulses, run with inputs for 180 ticks: the final
/// state hash and a digest of every impulse event, in order.
fn impulse_pile_digest(mut world: RapierBackend) -> (u64, u64, usize) {
    ground(&mut world);
    let mut bodies = Vec::new();
    for i in 0..12_u8 {
        let mut desc = BodyDesc::new(
            BodyKind::Dynamic,
            Shape::Box {
                half_extents: Vec3::splat(0.5),
            },
            Vec3::new(
                atlas_math::Real::from(i % 4) * 1.02,
                0.6 + atlas_math::Real::from(i / 4) * 1.4,
                atlas_math::Real::from(i % 3) * 0.1,
            ),
        );
        desc.impulse_events = Some(0.5);
        bodies.push(world.add_body(&desc).unwrap());
    }
    let mut digest = 0xcbf2_9ce4_8422_2325_u64;
    let mut events = 0;
    let mut mix = |value: u64| {
        for byte in value.to_le_bytes() {
            digest = (digest ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    for tick in 0..180 {
        input(&mut world, &bodies, tick);
        let report = world.step().unwrap();
        mix(report.contact_pairs as u64);
        for event in world.contact_impulses() {
            events += 1;
            mix(event.body_a.raw());
            mix(event.body_b.raw());
            mix(bits(event.impulse));
            for axis in event.direction.to_array() {
                mix(bits(axis));
            }
        }
    }
    (world.state_hash(), digest, events)
}

#[test]
fn physics_hash_is_unchanged_by_event_handling() {
    let (hash, digest, events) = impulse_pile_digest(rapier_defaults());
    assert!(events > 100, "the pile reports impulses: {events}");
    assert_eq!(
        impulse_pile_digest(rapier_defaults()),
        (hash, digest, events)
    );
    // The values of the channel collector before the backend kept its own event buffer
    // (2026-11-28): the same simulation and the same events, in the same order. Run with
    // Rapier's own solver defaults, it also pins how `SolverSettings` reach Rapier.
    #[cfg(not(feature = "rapier-f32"))]
    assert_eq!(
        (hash, digest, events),
        (10_052_948_047_175_427_672, 17_098_330_275_164_539_026, 2123),
        "golden of the channel collector"
    );
    // The default solver (PF-1) is another simulation with its own events.
    let stiff = impulse_pile_digest(world());
    assert_ne!(stiff.0, hash);
    assert!(stiff.2 > 100, "{stiff:?}");
}

#[test]
fn solver_settings_are_checked_and_the_stiffness_capped() {
    let settings = PhysicsSettings::default();
    assert_eq!(settings.solver.substeps, 10);
    // Exactly a quarter of the substep rate (10 x 60 / 4) is used as given.
    assert!((settings.contact_hertz() - 150.0).abs() < tol(1e-9));
    let soft = |substeps, contact_hertz| PhysicsSettings {
        solver: SolverSettings {
            substeps,
            contact_hertz,
            ..SolverSettings::default()
        },
        ..PhysicsSettings::default()
    };
    // Above a quarter of the substep rate the stiffness is capped there.
    assert!((soft(4, 150.0).contact_hertz() - 60.0).abs() < tol(1e-9));
    assert!((soft(4, 59.0).contact_hertz() - 59.0).abs() < tol(1e-9));
    for bad in [soft(0, 150.0), soft(4, 0.0), soft(4, Real::NAN)] {
        let error = RapierBackend::new(bad).err().unwrap();
        assert_eq!(error.code().to_string(), "ATL-PHYS-0002", "{bad:?}");
    }
    assert!(RapierBackend::new(soft(1, 1.0)).is_ok());
}
