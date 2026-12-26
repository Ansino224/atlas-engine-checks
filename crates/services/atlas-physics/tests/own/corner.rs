//! A heavy cube on a light one of its size: their sides are flush, and one visit a substep does
//! not solve the pair, so the order in which a contact gives its points would show.

use atlas_math::{Real, Vec3};
use atlas_physics::{BodyDesc, BodyKind, PhysicsBackend};

use crate::common::{boxed, ground, place, run, tol, world, GRID};

/// Where a cube of 1 000 on one of 1 is after ten seconds, started aside by `by`.
fn rests_at(by: Vec3) -> Vec3 {
    let mut world = world();
    ground(&mut world);
    let [_, top] = [(0.5, 1.0, Vec3::ZERO), (1.5, 1000.0, by)].map(|(height, density, by)| {
        let cube = boxed(0.5, 0.5, 0.5);
        let mut desc = BodyDesc::new(BodyKind::Dynamic, cube, height * Vec3::Y + by);
        desc.can_sleep = false;
        desc.colliders[0].material.density = density;
        world.add_body(&desc).unwrap()
    });
    run(&mut world, 600);
    place(&world, top)
}

#[test]
fn a_heavy_cube_rests_in_one_place_to_either_side_of_a_hair() {
    let still = rests_at(Vec3::ZERO);
    let hair = GRID as Real;
    let mut worst: Real = 0.0;
    for steps in [1.0, 8.0, 64.0] {
        for way in [Vec3::X, -Vec3::X, Vec3::Z, -Vec3::Z] {
            let by = steps * hair * way;
            let off = (rests_at(by) - still).length();
            println!("{by:?}: {off:e} m");
            worst = worst.max(off);
        }
    }
    assert!(worst < tol(3e-5, 1e-3), "{worst:e}");
}
