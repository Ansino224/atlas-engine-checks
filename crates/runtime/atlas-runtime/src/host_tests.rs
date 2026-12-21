//! Tests of `SimHost` (one engine simulation driven by any host) and of the catch-up cap of the
//! simulation thread.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]
#![expect(clippy::float_cmp, reason = "the values are whole units, exact in f64")]

use std::sync::Arc;
use std::time::{Duration, Instant};

use atlas_core::{AppBuilder, FixedTime, Profile};
use atlas_math::{Seed, Transform, Vec3};
use atlas_render::{Camera, Light};
use atlas_scene::{add_propagation, LocalTransform};
use atlas_sim::{SimConfig, System};

use crate::sim::{Pacer, MAX_CATCH_UP};
use crate::{AppLoop, Renderable, SimHost, SimModule, Simulation, SnapshotPipe, WorldExtract};

const RATE: u32 = 64;

fn extractor() -> WorldExtract {
    WorldExtract::new(
        Camera::looking_at(Vec3::new(0.0, 0.0, 9.0), Vec3::ZERO, Vec3::Y),
        Light {
            direction: Vec3::new(0.0, -1.0, 0.0),
            ambient: 0.1,
        },
        [0.0, 0.0, 0.0, 1.0],
    )
}

/// One drawable entity that a system moves one unit along x per tick; propagation is a system.
fn host() -> SimHost {
    let mut sim = atlas_sim::Simulation::new(SimConfig {
        seed: Seed::new(1),
        rate_hz: RATE,
        threads: 1,
    })
    .unwrap();
    sim.world
        .spawn((
            LocalTransform(Transform::default()),
            Renderable {
                mesh: 0,
                color: [1.0; 4],
            },
        ))
        .unwrap();
    sim.add(System::new("move", |ctx| {
        ctx.world.for_each::<(&mut LocalTransform,)>(|_, (local,)| {
            local.0.translation.x += 1.0;
        })
    }));
    add_propagation(&mut sim).unwrap();
    SimHost::new(sim, extractor())
}

fn x_of(snapshot: &crate::Snapshot) -> f64 {
    snapshot.items()[0].item.matrix.w_axis.x
}

#[test]
fn sim_host_drives_one_simulation_tick_and_reports() {
    let mut host = host();
    let before = host.extract();
    assert_eq!(
        (before.tick, before.items().len()),
        (0, 0),
        "nothing placed yet"
    );
    host.step(1.0 / f64::from(RATE)).unwrap();
    assert_eq!(host.sim().tick(), 1);
    let after = host.extract();
    assert_eq!(after.tick, 1);
    assert_eq!(
        x_of(&after),
        1.0,
        "the moved and propagated entity is in the snapshot"
    );
    let wrong = host.step(1.0 / 30.0).unwrap_err();
    assert!(wrong.to_string().contains("rate"), "{wrong}");
    assert_eq!(host.sim().tick(), 1, "a step at another rate does not run");
}

#[test]
fn an_app_drives_the_host_at_the_same_rate() {
    let pipe = Arc::new(SnapshotPipe::new());
    let app = AppBuilder::new()
        .profile(Profile::Full)
        .fixed_rate(RATE)
        .add_module(SimModule::new("sim", host(), Arc::clone(&pipe)))
        .build()
        .unwrap();
    let mut looping = AppLoop::new(app, pipe);
    let view = looping.frame(3.5 / f64::from(RATE)).unwrap();
    assert_eq!(view.ticks, 3);
    assert_eq!(
        x_of(&view.snapshot),
        2.5,
        "halfway between tick 2 and tick 3"
    );
}

#[test]
fn sim_thread_catch_up_is_capped() {
    let pace = Duration::from_millis(10);
    let start = Instant::now();
    let mut pacer = Pacer::new(start, pace);
    // On time: the next tick is due one pace later.
    assert_eq!(pacer.after_tick(start), pace);
    // A half-second stall: the thread runs at most MAX_CATCH_UP ticks back to back, then waits.
    let stalled = start + Duration::from_millis(500);
    let mut back_to_back = 0;
    while pacer.after_tick(stalled).is_zero() {
        back_to_back += 1;
        assert!(back_to_back <= 1000, "the backlog is not capped");
    }
    assert_eq!(back_to_back, MAX_CATCH_UP);
}

#[test]
fn a_resume_of_the_simulation_thread_runs_one_tick() {
    let pace = Duration::from_millis(10);
    let start = Instant::now();
    let mut pacer = Pacer::new(start, pace);
    assert_eq!(pacer.after_tick(start), pace);
    // The machine slept ten minutes: the tick that ran at the wake is the only one, and the next
    // is a pace after it.
    let woke = start + Duration::from_mins(10);
    assert_eq!(pacer.after_tick(woke), pace);
    assert_eq!(pacer.after_tick(woke + pace), pace);
}

#[test]
fn the_thread_cap_equals_the_fixed_clock_cap() {
    let mut clock = FixedTime::new(RATE).unwrap();
    assert_eq!(clock.advance(10.0), MAX_CATCH_UP);
}
