//! What a rounding does to a scene: a contact pushes by one formula across a gap of zero, where
//! every landing ends, so a cube that starts a step of the grid away ends a hair away.

use atlas_math::{Real, Vec3};
use atlas_physics::{BodyDesc, BodyId, PhysicsBackend};

use crate::common::{boxed, dynamic, ground, place, run, tol, world, GRID};
use crate::pile_scene;

/// Where the bodies are after ten seconds, when `nudged` starts a step of the grid of places away
/// on two axes.
fn ends(descs: &[BodyDesc], nudged: Option<usize>) -> Vec<Vec3> {
    let mut world = world();
    let mut descs = descs.to_vec();
    if let Some(cube) = nudged {
        descs[cube].position += GRID as Real * (Vec3::X + Vec3::Y);
    }
    let bodies: Vec<BodyId> = (descs.iter())
        .map(|desc| world.add_body(desc).unwrap())
        .collect();
    run(&mut world, 600);
    // A body that slept would keep its place, whatever the solver made of the nudge.
    let asleep = |body: &BodyId| world.body(*body).unwrap().sleeping;
    assert!(!bodies.iter().any(asleep));
    bodies.iter().map(|body| place(&world, *body)).collect()
}

/// For each of these cubes, how far the body that ends farthest from where it does without the
/// nudge is from there.
fn after_nudges(descs: &[BodyDesc], cubes: impl Iterator<Item = usize>) -> Vec<Real> {
    let still = ends(descs, None);
    let farthest = |cube| {
        let nudged = ends(descs, Some(cube));
        let apart = still.iter().zip(&nudged).map(|(a, b)| a.distance(*b));
        apart.fold(0.0, Real::max)
    };
    cubes.map(farthest).collect()
}

/// A cube of 1 000 on one of 1, on the ground of the pile.
fn pair() -> Vec<BodyDesc> {
    let mut descs = pile_scene::descs(1, 1, false);
    descs.truncate(3);
    for (desc, (height, density)) in descs[1..].iter_mut().zip([(0.5, 1.0), (1.5, 1000.0)]) {
        desc.position = height * Vec3::Y;
        desc.colliders[0].material.density = density;
    }
    descs
}

/// With a formula for each side of the gap the pair ended 18 mm away, and the pile up to 0.8 mm.
/// Many cubes of the pile are tried, since one alone may meet no jump.
#[test]
fn a_hair_of_a_move_changes_a_hair_of_the_rest() {
    let pile = pile_scene::descs(3, 3, false);
    for (name, apart, most) in [
        ("1 000 on 1", after_nudges(&pair(), 1..=2), tol(2e-6, 1e-5)),
        (
            "pile",
            after_nudges(&pile, (1..pile.len()).step_by(8)),
            tol(1e-4, 1e-3),
        ),
    ] {
        let worst = apart.iter().copied().fold(0.0, Real::max);
        println!("{name}: {worst:e} m");
        assert!(worst < most, "{name}: {apart:?}");
    }
}

/// Where a cube is after one step, by the gap it starts with: neighbours stay as close as their
/// gaps are, also where the gap goes through zero.
#[test]
fn a_landing_has_no_jump_at_a_gap_of_zero() {
    for speed in [0.0, 0.1, 1.0, 5.0] {
        let ends = (-8..=8_i8).map(|steps| {
            let mut world = world();
            ground(&mut world);
            let height = 0.5 + Real::from(steps) * GRID as Real;
            let cube = dynamic(&mut world, boxed(0.5, 0.5, 0.5), height * Vec3::Y);
            let down = -speed * Vec3::Y;
            world.set_velocity(cube, down, Vec3::ZERO).unwrap();
            run(&mut world, 1);
            place(&world, cube).y
        });
        let ends: Vec<Real> = ends.collect();
        let jumps = ends.windows(2).map(|two| (two[1] - two[0]).abs());
        let longest = jumps.fold(0.0, Real::max);
        println!("{speed} m/s: {longest:e} m");
        assert!(longest < tol(2.5 * GRID, 1e-6), "{speed} m/s: {ends:?}");
    }
}
