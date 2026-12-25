//! How much weight a contact carries.

use atlas_math::{Quat, Real, Vec3};
use atlas_physics::{
    new_backend, BodyDesc, BodyId, BodyKind, PhysicsBackend, PhysicsSettings, TeleportVelocity,
};

use crate::common::{boxed, ground, place, run, world};

/// Unit cubes with these densities, each at its place on the one before.
fn column(world: &mut dyn PhysicsBackend, densities: &[Real]) -> Vec<BodyId> {
    ground(world);
    let mut at = 0.5 * Vec3::Y;
    let mut bodies = Vec::new();
    for density in densities {
        let mut desc = BodyDesc::new(BodyKind::Dynamic, boxed(0.5, 0.5, 0.5), at);
        desc.colliders[0].material.density = *density;
        bodies.push(world.add_body(&desc).unwrap());
        at += Vec3::Y;
    }
    bodies
}

/// The sink of the top of a column after `steps`, how fast its top falls and its lean.
fn loaded(world: &mut dyn PhysicsBackend, densities: &[Real], steps: u32) -> [Real; 3] {
    let top = *column(world, densities).last().unwrap();
    run(world, steps);
    let state = world.body(top).unwrap();
    let start = densities.len() as Real - 0.5;
    let up = (state.rotation * Vec3::Y).y;
    [
        start - state.position.y,
        state.linear_velocity.length(),
        1.0 - up,
    ]
}

/// The two contacts under a load of 1000 give way 5.5 cm by the formula of the spring; a tenth more
/// is allowed. The pair rocks on its springs for half a minute before it is still.
#[test]
fn a_cube_a_thousand_times_heavier_rests_on_a_light_one() {
    let [sink, speed, lean] = loaded(&mut world(), &[1.0, 1000.0], 2400);
    assert!(sink < 0.06, "sinks {sink} m");
    assert!(speed < 1e-3, "still moves at {speed} m/s");
    assert!(lean < 1e-5, "leans: {lean}");
}

/// A column on springs buckles when each contact gives way about 2.5 cm (its length, the corners
/// and the spring say so); at 200 each gives way 1.6 cm.
#[test]
fn a_column_of_five_carries_two_hundred_times_a_cube() {
    let [sink, speed, lean] = loaded(&mut world(), &[1.0, 1.0, 1.0, 1.0, 1.0, 200.0], 1200);
    assert!(sink < 0.09, "sinks {sink} m");
    assert!(speed < 5e-3, "still moves at {speed} m/s");
    assert!(lean < 1e-4, "leans: {lean}");
}

#[test]
fn a_deep_start_separates_no_faster_than_the_stated_speed() {
    let dt = PhysicsSettings::default().dt;
    for density in [1.0, 1000.0] {
        let mut world = world();
        let bodies = column(&mut world, &[1.0, density]);
        let still = TeleportVelocity::Clear;
        let deep = Vec3::new(0.0, 1.2, 0.0);
        world
            .set_pose(bodies[1], deep, Quat::IDENTITY, still)
            .unwrap();
        let gap = |world: &dyn PhysicsBackend| {
            place(world, bodies[1]).y - place(world, bodies[0]).y - 1.0
        };
        let mut before = gap(&world);
        for step in 0..120 {
            run(&mut world, 1);
            let now = gap(&world);
            let speed = (now - before) / dt;
            // A twentieth over while the load comes to bear.
            assert!(speed < 0.5 * 1.05, "{density}, step {step}: {speed} m/s");
            before = now;
        }
        assert!(before > -0.06, "{density}: still {before} m deep");
    }
}

/// The same weights on both backends, to read: how far the top cube sinks after 20 s, how fast it
/// still moves and how much it leans (a cube that fell has sunk by its height). The start of the
/// scenes that compare the two (OWN-9, OWN-48).
/// `cargo test -p atlas-physics --test own weights_on_both -- --ignored --nocapture`.
#[test]
#[ignore = "prints a table; the figures are on the module page"]
fn weights_on_both_backends() {
    let on_two = [1.0, 10.0, 100.0, 450.0, 600.0, 1000.0].map(|ratio| vec![1.0, ratio]);
    let on_five = [200.0, 300.0].map(|ratio| vec![1.0, 1.0, 1.0, 1.0, 1.0, ratio]);
    for column in on_two.iter().chain(&on_five) {
        for name in ["own", "rapier"] {
            let mut world = new_backend(name, PhysicsSettings::default()).unwrap();
            let [sink, speed, lean] = loaded(world.as_mut(), column, 1200);
            println!("{column:?} {name}: sink {sink:.5} m, {speed:.5} m/s, lean {lean:.5}");
        }
    }
}
