//! Profiling capture of a simulation.
//!
//! The capture is process-wide, so this test lives in its own test binary: any other test that
//! stepped a simulation at the same time would add zones and frames to the trace.

#![cfg(feature = "profile")]
#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_math::Seed;
use atlas_sim::{SimConfig, Simulation, System};

fn sim() -> Simulation {
    Simulation::new(SimConfig {
        seed: Seed::new(7),
        rate_hz: 64,
        threads: 2,
    })
    .unwrap()
}

#[test]
fn a_capture_shows_one_zone_per_system_run_and_one_frame_per_tick() {
    use atlas_profile::{Capture, EventKind};

    let build = || {
        let mut s = sim();
        s.add(System::new("alpha", |ctx| {
            ctx.commands.spawn((ctx.rng.next_u32(),));
            Ok(())
        }));
        s.add(System::new("beta", |_| Ok(())).every(2));
        s
    };
    let read = |s: &mut Simulation| {
        let mut values = Vec::new();
        s.world
            .for_each::<(&u32,)>(|_, (v,)| values.push(*v))
            .unwrap();
        values
    };
    let mut plain = build();
    let mut profiled = build();
    for _ in 0..4 {
        plain.step().unwrap();
    }
    let capture = Capture::start(256).unwrap();
    for _ in 0..4 {
        profiled.step().unwrap();
    }
    let trace = capture.finish();
    let zones = |name: &str| {
        trace
            .events()
            .iter()
            .filter(|e| e.name == name && matches!(e.kind, EventKind::Zone { .. }))
            .count()
    };
    assert_eq!(
        (zones("alpha"), zones("beta")),
        (4, 2),
        "beta runs every second tick"
    );
    assert_eq!(trace.frames(), 4);
    assert_eq!(
        read(&mut plain),
        read(&mut profiled),
        "profiling must not change the result"
    );
}
