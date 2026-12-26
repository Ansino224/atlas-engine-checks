//! Bodies that come to rest.

use atlas_math::{Quat, Real, Vec3};
use atlas_physics::{BodyId, BodyKind, PhysicsBackend, Shape};

use crate::common::{add, ball, boxed, dynamic, ground, pile, place, run, tol, world};

fn at_rest(world: &dyn PhysicsBackend, body: BodyId) {
    let state = world.body(body).unwrap();
    let still = tol(1e-3, 1e-2);
    assert!(state.linear_velocity.length() < still, "{state:?}");
    assert!(state.angular_velocity.length() < still, "{state:?}");
}

/// A stack of `count` unit boxes, every other one turned by `turn` about y.
fn stack(world: &mut dyn PhysicsBackend, count: u8, turn: Real) -> Vec<(BodyId, Vec3)> {
    ground(world);
    (0..count)
        .map(|i| {
            let at = Vec3::new(3.0, 0.5 + Real::from(i), -2.0);
            let own = Quat::from_rotation_y(turn * Real::from(i % 2));
            let kind = BodyKind::Dynamic;
            let cube = boxed(0.5, 0.5, 0.5);
            (add(world, kind, cube, (at, own), (0.5, 0.0)), at)
        })
        .collect()
}

#[test]
fn a_ball_dropped_on_a_plane_comes_to_rest_at_its_radius() {
    for (radius, height) in [(0.5, 2.0), (0.05, 0.06), (2.0, 7.0)] {
        let mut world = world();
        ground(&mut world);
        let body = dynamic(&mut world, ball(radius), Vec3::new(1.0, height, 2.0));
        run(&mut world, 300);
        let at = place(&world, body);
        assert!((at.y - radius).abs() < tol(1e-3, 1e-3), "{radius}: {at}");
        let aside = Vec3::new(at.x - 1.0, 0.0, at.z - 2.0).length();
        assert!(aside < tol(1e-6, 1e-3), "{radius}: {at}");
        at_rest(&world, body);
    }
}

#[test]
fn a_stack_of_three_boxes_settles_without_sinking() {
    for turn in [0.0, 0.4, 0.785] {
        let mut world = world();
        let bodies = stack(&mut world, 3, turn);
        run(&mut world, 600);
        for (body, built) in bodies {
            let off = place(&world, body) - built;
            assert!(off.length() < tol(1e-3, 2e-3), "turn {turn}: moved {off}");
            at_rest(&world, body);
        }
    }
}

#[test]
fn a_tall_stack_stands_for_ten_seconds() {
    let mut world = world();
    let bodies = stack(&mut world, 20, 0.0);
    run(&mut world, 600);
    for (body, built) in bodies {
        let off = place(&world, body) - built;
        assert!(off.length() < 0.02, "the box of {built} moved {off}");
    }
}

#[test]
fn a_box_dropped_tilted_ends_flat_on_a_face() {
    let mut world = world();
    ground(&mut world);
    let turn = Quat::from_rotation_z(0.5) * Quat::from_rotation_x(0.3);
    let at = (Vec3::new(4.0, 2.0, 4.0), turn);
    let cube = boxed(0.5, 0.5, 0.5);
    let body = add(&mut world, BodyKind::Dynamic, cube, at, (0.5, 0.0));
    run(&mut world, 600);
    let state = world.body(body).unwrap();
    assert!((state.position.y - 0.5).abs() < 2e-3, "{state:?}");
    let up = [Vec3::X, Vec3::Y, Vec3::Z]
        .map(|axis| (state.rotation * axis).y.abs())
        .into_iter()
        .fold(0.0, Real::max);
    assert!(up > 0.9999, "no face looks up: {up}");
    at_rest(&world, body);
}

#[test]
fn a_plank_rests_on_two_capsules_that_lie_on_their_sides() {
    let mut world = world();
    ground(&mut world);
    let lying = Quat::from_rotation_x(std::f64::consts::FRAC_PI_2 as Real);
    let roller = Shape::Capsule {
        half_height: 1.0,
        radius: 0.25,
    };
    let rollers = [-0.5, 0.5].map(|x| {
        let at = (Vec3::new(x, 0.25, 0.0), lying);
        let kind = BodyKind::Dynamic;
        add(&mut world, kind, roller.clone(), at, (0.8, 0.0))
    });
    let plank = dynamic(&mut world, boxed(1.0, 0.1, 0.8), Vec3::new(0.0, 0.6, 0.0));
    run(&mut world, 300);
    for body in rollers {
        assert!((place(&world, body).y - 0.25).abs() < 2e-3);
        at_rest(&world, body);
    }
    let off = place(&world, plank) - Vec3::new(0.0, 0.6, 0.0);
    assert!(off.length() < 5e-3, "{off}");
    at_rest(&world, plank);
}

#[test]
fn a_body_spawned_in_the_floor_is_pushed_out_no_faster_than_asked() {
    let mut world = world();
    ground(&mut world);
    let from = Vec3::new(1.0, 0.2, 0.0);
    let body = dynamic(&mut world, boxed(0.5, 0.5, 0.5), from);
    let settings = world.settings();
    let most = settings.solver.depenetration_speed * settings.dt;
    let mut last = from.y;
    for _ in 0..180 {
        run(&mut world, 1);
        let now = place(&world, body).y;
        assert!(now - last < most * 1.01, "rose {} in a step", now - last);
        last = now;
    }
    let off = place(&world, body) - Vec3::new(1.0, 0.5, 0.0);
    assert!(off.length() < 5e-3, "{off}");
}

/// Where a box dropped on a slab around `origin` ends, from there.
fn landed(origin: Vec3) -> Vec3 {
    let mut world = world();
    let slab = boxed(50.0, 0.5, 50.0);
    let floor = (origin - Vec3::new(10.0, 0.5, 0.0), Quat::IDENTITY);
    add(&mut world, BodyKind::Static, slab, floor, (0.5, 0.0));
    let body = dynamic(&mut world, boxed(0.5, 0.5, 0.5), origin + Vec3::Y);
    run(&mut world, 300);
    place(&world, body) - origin
}

#[test]
fn a_box_lands_the_same_far_from_the_origin() {
    let near = landed(Vec3::ZERO);
    assert!((near - 0.5 * Vec3::Y).length() < 1e-3, "{near}");
    let way = Vec3::new(1.0, 2.0, -1.0);
    let wide = Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS;
    let far = landed(way * if wide { 1.0e6 } else { 100.0 });
    let off = (far - near).length();
    assert!(off < tol(1e-6, 5e-3), "{off} from {near}");
}

#[test]
fn a_mixed_pile_comes_to_rest_on_the_ground() {
    let mut world = world();
    let bodies = pile(&mut world);
    run(&mut world, 900);
    let mut fastest: Real = 0.0;
    for body in bodies {
        let state = world.body(body).unwrap();
        // The thinnest way any of the shapes can lie, less a millimetre.
        assert!(state.position.y > tol(0.249, 0.0), "{state:?}");
        if state.position.y < 0.5 {
            continue; // a ball may roll on for ever: nothing resists rolling
        }
        fastest = fastest.max(state.linear_velocity.length());
    }
    assert!(fastest < 0.05, "{fastest}");
    assert_eq!(world.colours().serial, 0);
    assert!(world.colours().colours > 2);
}

/// Found by the comparison with Rapier: with contacts as stiff as a quarter of the substep rate
/// this stack shook at 7 cm/s for ever.
#[test]
fn a_stack_of_boxes_off_centre_goes_quiet() {
    let mut world = world();
    ground(&mut world);
    let cubes = (0..5_u8).map(|i| {
        let at = Vec3::new(0.1 * Real::from(i % 2), 0.5 + Real::from(i), 0.0);
        dynamic(&mut world, boxed(0.5, 0.5, 0.5), at)
    });
    let cubes: Vec<BodyId> = cubes.collect();
    run(&mut world, 300);
    for body in cubes {
        let speed = world.body(body).unwrap().linear_velocity.length();
        assert!(speed < tol(1e-6, 3e-3), "{speed}");
    }
}
