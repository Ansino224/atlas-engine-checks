//! How deep a body rests, on our backend and on Rapier (T-401).

use atlas_math::{Real, Vec3};
use atlas_physics::own::OwnBackend;
use atlas_physics::{
    new_backend, BodyDesc, BodyId, BodyKind, PhysicsBackend, PhysicsSettings, SolverSettings,
};

use crate::common::{boxed, dynamic, ground, ours, place, run, tol};

/// Unit cubes of these masses, each on the one before, their faces touching, the first at `foot`.
fn column(world: &mut dyn PhysicsBackend, masses: &[Real], foot: Vec3) -> Vec<BodyId> {
    let mut at = foot + 0.5 * Vec3::Y;
    let mut cubes = Vec::new();
    for mass in masses {
        let mut desc = BodyDesc::new(BodyKind::Dynamic, boxed(0.5, 0.5, 0.5), at);
        desc.colliders[0].material.density = *mass;
        // Asleep, a column that creeps or buckles slowly would look still.
        desc.can_sleep = !ours(world);
        cubes.push(world.add_body(&desc).unwrap());
        at += Vec3::Y;
    }
    cubes
}

/// How a column ends.
#[derive(Clone, Copy, Debug)]
struct End {
    /// How far the top is under the place where it was built.
    sink: Real,
    /// The deepest any cube is in the one below it, or in the ground.
    overlap: Real,
    /// The fastest cube.
    speed: Real,
    /// One less the cosine of the angle the top leans.
    lean: Real,
}

fn rested(world: &mut dyn PhysicsBackend, masses: &[Real], steps: u32) -> End {
    ground(world);
    let cubes = column(world, masses, Vec3::ZERO);
    run(world, steps);
    let (mut below, mut overlap, mut speed): (Real, Real, Real) = (0.0, 0.0, 0.0);
    for cube in &cubes {
        let state = world.body(*cube).unwrap();
        overlap = overlap.max(below + 0.5 - state.position.y);
        speed = speed.max(state.linear_velocity.length());
        below = state.position.y + 0.5;
    }
    let top = world.body(*cubes.last().unwrap()).unwrap();
    End {
        sink: masses.len() as Real - 0.5 - top.position.y,
        overlap,
        speed,
        lean: 1.0 - (top.rotation * Vec3::Y).y,
    }
}

fn on(name: &str, masses: &[Real], steps: u32) -> End {
    let mut world = new_backend(name, PhysicsSettings::default()).unwrap();
    rested(world.as_mut(), masses, steps)
}

const UNDER_300: [Real; 6] = [1.0, 1.0, 1.0, 1.0, 1.0, 300.0];

#[test]
fn a_cube_on_a_cube_rests_no_deeper_than_on_rapier() {
    let [ours, theirs] = ["own", "rapier"].map(|name| on(name, &[1.0, 1.0], 1200));
    assert!(ours.sink <= theirs.sink, "{ours:?} {theirs:?}");
    assert!(ours.overlap <= theirs.overlap, "{ours:?} {theirs:?}");
    assert!(ours.speed < tol(1e-9, 1e-4), "{ours:?}");
}

/// Why the first load is 3 weights and how the rest sinks. Under a cube of `ratio` each point of
/// both contacts carries `1 + ratio` times the weight of the mass it feels. Up to 3 nothing gives
/// way; each contact then sinks by the weights above 3, `g / w²` for each, with `w` the rate of a
/// spring at 0.18 of the substep rate. It holds for any gravity and any number of substeps.
#[test]
fn only_the_load_above_three_weights_sinks() {
    for (gravity, substeps) in [(9.81, 10), (1.6, 10), (9.81, 6)] {
        let settings = PhysicsSettings {
            gravity: -gravity * Vec3::Y,
            solver: SolverSettings {
                substeps,
                ..SolverSettings::default()
            },
            ..PhysicsSettings::default()
        };
        let rate = 0.18 * f64::from(substeps) as Real / settings.dt;
        let one = gravity / (std::f64::consts::TAU as Real * rate).powi(2);
        for ratio in [1.0, 1.9, 4.0, 10.0, 50.0] {
            let mut world = OwnBackend::new(settings).unwrap();
            let end = rested(&mut world, &[1.0, ratio], 1200);
            let expected = 2.0 * (1.0 + ratio - 3.0).max(0.0) * one;
            let off = (end.sink - expected).abs();
            let most = 0.01 * expected + tol(1e-6, 4e-6);
            assert!(
                off < most,
                "{gravity} {substeps} {ratio}: {end:?} {expected}"
            );
        }
    }
}

/// A tower that carries itself is as quiet and as little deep, for its weight, under any gravity.
#[test]
fn a_tower_is_quiet_under_any_gravity() {
    for gravity in [1.6, 9.81, 30.0] {
        let mut world = OwnBackend::new(PhysicsSettings {
            gravity: -gravity * Vec3::Y,
            ..PhysicsSettings::default()
        })
        .unwrap();
        let end = rested(&mut world, &[1.0; 10], 1200);
        assert!(end.sink < 2e-4 * gravity, "{gravity}: {end:?}");
        assert!(end.speed < tol(1e-4, 1e-2), "{gravity}: {end:?}");
    }
}

/// Sixty seconds: a column that buckles slowly has fallen by then.
#[test]
fn a_column_of_five_holds_under_three_hundred() {
    let ours = on("own", &UNDER_300, 3600);
    assert!(ours.sink < 0.07, "{ours:?}");
    assert!(ours.speed < 0.01, "{ours:?}");
    assert!(ours.lean < 1e-4, "{ours:?}");
}

/// Rapier loses this one.
#[test]
fn a_thousand_to_one_still_holds() {
    for ratio in [10.0, 100.0, 1000.0] {
        let ours = on("own", &[1.0, ratio], 1200);
        assert!(ours.sink < 4.5e-5 * ratio, "{ratio}: {ours:?}");
        assert!(ours.speed < 1e-3, "{ratio}: {ours:?}");
        assert!(ours.lean < 1e-5, "{ratio}: {ours:?}");
    }
    let theirs = on("rapier", &[1.0, 1000.0], 1200);
    assert!(theirs.sink > 0.5, "Rapier holds it now: {theirs:?}");
}

/// Fifty columns, since a world of few contacts uses no thread.
#[test]
fn loaded_columns_have_the_same_bits_at_any_thread_count() {
    let runs = [1, 2, 4, 8, 12].map(|threads| {
        let mut world = OwnBackend::with_threads(PhysicsSettings::default(), threads).unwrap();
        ground(&mut world);
        for i in 0..50_u8 {
            let foot = Vec3::new(2.0 * Real::from(i % 10), 0.0, 2.0 * Real::from(i / 10));
            column(&mut world, &UNDER_300, foot);
        }
        run(&mut world, 120);
        (world.state_hash(), world.colours().widest > 1)
    });
    assert!(runs[0].1, "no colour is shared");
    assert!(runs.iter().all(|run| *run == runs[0]), "{runs:?}");
}

/// The table of the module page, to read:
/// `cargo test -p atlas-physics --test own rest_on_both -- --ignored --nocapture`.
#[test]
#[ignore = "prints a table; the figures are on the module page"]
fn rest_on_both_backends() {
    let on_two = [1.0, 10.0, 100.0, 1000.0].map(|ratio| vec![1.0, ratio]);
    let on_five =
        [200.0, 300.0, 400.0, 500.0, 1000.0].map(|top| [vec![1.0; 5], vec![top]].concat());
    let tall = vec![1.0; 20];
    for masses in on_two.iter().chain(&on_five).chain([&tall]) {
        for name in ["own", "rapier"] {
            println!("{masses:?} {name}: {:?}", on(name, masses, 1200));
        }
    }
}

/// The deepest a cube gets that lands flat at 2, 5 and 10 m/s (T-403), to read:
/// `cargo test -p atlas-physics --test own landings_on_both -- --ignored --nocapture`.
#[test]
#[ignore = "prints a table; the figures are on the module page"]
fn landings_on_both_backends() {
    for name in ["own", "rapier"] {
        for speed in [2.0, 5.0, 10.0] {
            let mut deepest: Real = 0.0;
            // Many heights, so the step it arrives in begins at every distance.
            for start in 0..40_u8 {
                let mut world = new_backend(name, PhysicsSettings::default()).unwrap();
                ground(world.as_mut());
                let height = 0.7 + 0.005 * Real::from(start);
                let cube = dynamic(world.as_mut(), boxed(0.5, 0.5, 0.5), height * Vec3::Y);
                let down = -speed * Vec3::Y;
                world.set_velocity(cube, down, Vec3::ZERO).unwrap();
                for _ in 0..60 {
                    run(world.as_mut(), 1);
                    deepest = deepest.max(0.5 - place(world.as_ref(), cube).y);
                }
            }
            println!("{name} at {speed} m/s: {:.2} mm deep", 1000.0 * deepest);
        }
    }
}
