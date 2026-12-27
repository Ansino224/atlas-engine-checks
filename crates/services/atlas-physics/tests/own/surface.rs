//! Friction, restitution and moving ground against the closed formulas.

use atlas_math::{Quat, Real, Vec3};
use atlas_physics::own::OwnBackend;
use atlas_physics::{
    BodyDesc, BodyKind, ColliderDesc, CombineRule, PhysicsBackend, PhysicsSettings, Shape,
};

use crate::common::{
    add, ball, boxed, dynamic, ground, pile, place, ramp, run, tol, weightless, world, GRID,
};

#[test]
fn a_box_slides_down_a_ramp_as_friction_says() {
    let (gravity, angle): (Real, Real) = (9.81, 0.5);
    for friction in [0.0, 0.1, 0.3, 0.5] {
        let mut world = world();
        let (body, down) = ramp(&mut world, angle, friction);
        run(&mut world, 60);
        let from = world.body(body).unwrap();
        run(&mut world, 60);
        let to = world.body(body).unwrap();
        let expected = gravity * (angle.sin() - friction * angle.cos());
        let gained = (to.linear_velocity - from.linear_velocity).dot(down);
        assert!(
            (gained / expected - 1.0).abs() < 0.01,
            "friction {friction}: {gained} m/s in a second, not {expected}"
        );
        let gone = (to.position - from.position).dot(down);
        let far = from.linear_velocity.dot(down) + 0.5 * expected;
        assert!((gone / far - 1.0).abs() < 0.01, "{friction}: {gone} {far}");
        assert!(to.angular_velocity.length() < tol(1e-3, 1e-2), "{to:?}");
    }
}

#[test]
fn a_box_holds_on_a_ramp_less_steep_than_its_friction() {
    let mut world = world();
    let (body, _) = ramp(&mut world, 0.5, 0.6);
    let from = place(&world, body);
    run(&mut world, 300);
    let crept = (place(&world, body) - from).length();
    assert!(crept < tol(1e-3, 3e-3), "crept {crept} in five seconds");
}

#[test]
fn a_bounce_keeps_the_restitution_it_was_given() {
    for restitution in [0.0, 0.5, 0.8, 1.0] {
        let mut world = world();
        let floor = (Vec3::new(20.0, -0.5, 0.0), Quat::IDENTITY);
        let surface = (0.0, restitution);
        let slab = boxed(50.0, 0.5, 50.0);
        add(&mut world, BodyKind::Static, slab, floor, surface);
        let at = (Vec3::new(0.0, 3.0, 0.0), Quat::IDENTITY);
        let body = add(&mut world, BodyKind::Dynamic, ball(0.5), at, surface);
        let mut before = 0.0;
        loop {
            run(&mut world, 1);
            let now = world.body(body).unwrap().linear_velocity.y;
            if now > before {
                let kept = now / -before;
                let off = (kept - restitution).abs();
                assert!(off < tol(1e-6, 1e-4), "kept {kept} of {restitution}");
                break;
            }
            before = now;
            assert!(before > -20.0, "it never landed");
        }
    }
}

#[test]
fn a_head_on_hit_between_equal_balls_swaps_their_speeds() {
    let mut world = weightless();
    let [a, b] = [Vec3::ZERO, 3.0 * Vec3::X].map(|at| {
        let at = (at, Quat::IDENTITY);
        add(&mut world, BodyKind::Dynamic, ball(0.5), at, (0.0, 1.0))
    });
    world.set_velocity(a, 4.0 * Vec3::X, Vec3::ZERO).unwrap();
    run(&mut world, 120);
    let [va, vb] = [a, b].map(|body| world.body(body).unwrap().linear_velocity);
    let close = tol(1e-9, 1e-4);
    assert!(va.length() < close, "{va}");
    assert!((vb - 4.0 * Vec3::X).length() < close, "{vb}");
}

#[test]
fn the_combine_rules_of_the_materials_are_kept() {
    let mut world = world();
    ground(&mut world);
    let mut slide = |rule| {
        let mut collider = ColliderDesc::new(boxed(0.5, 0.25, 0.5));
        collider.material.friction = 0.0;
        collider.material.friction_combine = rule;
        let at = Vec3::new(0.0, 0.25, 0.0);
        let mut desc = BodyDesc::with_colliders(BodyKind::Dynamic, vec![collider], at);
        desc.linear_velocity = 3.0 * Vec3::X;
        let body = world.add_body(&desc).unwrap();
        run(&mut world, 30);
        let speed = world.body(body).unwrap().linear_velocity.x;
        world.remove_body(body).unwrap();
        speed
    };
    let slippery = slide(CombineRule::Min);
    assert!((slippery - 3.0).abs() < tol(1e-6, 1e-3), "{slippery}");
    // The mean of 0 and the ground's 0.5: half a second at 0.25 g.
    let mean = slide(CombineRule::Average);
    assert!((mean - (3.0 - 0.25 * 9.81 * 0.5)).abs() < 0.03, "{mean}");
}

#[test]
fn a_spinning_box_is_slowed_by_the_ground() {
    let mut world = world();
    ground(&mut world);
    let at = Vec3::new(0.0, 0.25, 0.0);
    let body = dynamic(&mut world, boxed(0.5, 0.25, 0.5), at);
    run(&mut world, 10);
    world.set_velocity(body, Vec3::ZERO, 2.0 * Vec3::Y).unwrap();
    run(&mut world, 60);
    let state = world.body(body).unwrap();
    assert!(state.angular_velocity.length() < 0.01, "{state:?}");
    assert!((state.position - at).length() < 2e-3, "{state:?}");
}

#[test]
fn a_moving_platform_carries_what_rests_on_it_and_is_not_pushed() {
    let mut world = world();
    let turn = Quat::IDENTITY;
    let slab = boxed(2.0, 0.25, 2.0);
    let kind = BodyKind::Kinematic;
    let platform = add(&mut world, kind, slab, (Vec3::ZERO, turn), (0.8, 0.0));
    let on = (Vec3::new(0.5, 0.75, 0.0), turn);
    let cube = boxed(0.5, 0.5, 0.5);
    let rider = add(&mut world, BodyKind::Dynamic, cube, on, (0.8, 0.0));
    let mut at = Vec3::ZERO;
    for _ in 0..120 {
        at.x += 1.0 / 60.0;
        world.set_kinematic_target(platform, at, turn).unwrap();
        run(&mut world, 1);
        let off = (place(&world, platform) - at).abs().max_element();
        assert!(off <= 0.5 * GRID as Real, "at its target, but for the grid");
    }
    let state = world.body(platform).unwrap();
    // Two places on the grid, a step apart.
    assert!((state.linear_velocity.x - 1.0).abs() < tol(60.0 * GRID, 1e-3));
    let ridden = place(&world, rider);
    assert!((ridden.x - 2.5).abs() < 0.1, "{ridden}");
    run(&mut world, 1);
    let rests = world.body(platform).unwrap();
    assert_eq!(rests.position, state.position, "no target, no motion");
    assert_eq!(rests.linear_velocity, Vec3::ZERO);
}

#[test]
fn a_turning_platform_turns_what_stands_on_it() {
    let mut world = world();
    let slab = boxed(2.0, 0.25, 2.0);
    let at = (Vec3::ZERO, Quat::IDENTITY);
    let platform = add(&mut world, BodyKind::Kinematic, slab, at, (1.0, 0.0));
    let on = (Vec3::new(0.0, 0.75, 0.0), Quat::IDENTITY);
    let cube = boxed(0.5, 0.5, 0.5);
    let rider = add(&mut world, BodyKind::Dynamic, cube, on, (1.0, 0.0));
    for tick in 1..=60_u8 {
        let turn = Quat::from_rotation_y(Real::from(tick) / 60.0);
        world
            .set_kinematic_target(platform, Vec3::ZERO, turn)
            .unwrap();
        run(&mut world, 1);
    }
    let spin = world.body(platform).unwrap().angular_velocity;
    assert!((spin - Vec3::Y).length() < tol(1e-9, 1e-3), "{spin}");
    let turned = world.body(rider).unwrap().rotation;
    let off = turned.angle_between(Quat::from_rotation_y(1.0));
    assert!(off < 0.03, "{off} behind");
}

/// Bodies thrown together without gravity: contacts and friction give momentum from one to the
/// other and make neither momentum nor energy.
#[test]
fn collisions_keep_the_momentum_and_never_add_energy() {
    let mut world = weightless();
    let bodies = pile(&mut world);
    let mass = |world: &dyn PhysicsBackend, body| world.body(body).unwrap().mass;
    // The ground, the first body told, is taken away; everything flies to the middle.
    let mut told = Vec::new();
    world.take_moved(&mut told);
    world.remove_body(told[0]).unwrap();
    for &body in &bodies {
        let inwards = Vec3::new(1.0, 3.0, 1.0) - place(&world, body);
        world.set_velocity(body, 1.5 * inwards, Vec3::X).unwrap();
    }
    let read = |world: &dyn PhysicsBackend| {
        let mut momentum = Vec3::ZERO;
        let mut energy = 0.0;
        for &body in &bodies {
            let speed = world.body(body).unwrap().linear_velocity;
            momentum += mass(world, body) * speed;
            energy += 0.5 * mass(world, body) * speed.length_squared();
        }
        (momentum, energy)
    };
    let (momentum, first) = read(&world);
    let scale: Real = bodies.iter().map(|b| mass(&world, *b)).sum();
    let mut before = first;
    for tick in 0..120 {
        run(&mut world, 1);
        let (now, energy) = read(&world);
        let lost = (now - momentum).length() / scale;
        assert!(lost < tol(1e-10, 1e-4), "tick {tick}: {lost} m/s");
        // Spin may turn into speed, so a step may gain a little of what the spins hold.
        assert!(energy < before * 1.02, "tick {tick}: {before} to {energy}");
        before = energy;
    }
    assert!(
        before < 0.7 * first,
        "they did collide: {first} to {before}"
    );
}

#[test]
fn what_rolls_keeps_its_height() {
    let capsule = Shape::Capsule {
        half_height: 0.5,
        radius: 0.5,
    };
    let lying = Quat::from_rotation_x(std::f64::consts::FRAC_PI_2 as Real);
    // The ground first and last: what rolls is either body of the pair.
    for (shape, first) in [(ball(0.5), true), (capsule, true), (ball(0.5), false)] {
        let mut world = world();
        if first {
            ground(&mut world);
        }
        let at = (Vec3::new(0.0, 0.5, 0.0), lying);
        let body = add(&mut world, BodyKind::Dynamic, shape.clone(), at, (0.5, 0.0));
        if !first {
            ground(&mut world);
        }
        let (roll, spin) = (10.0 * Vec3::X, -20.0 * Vec3::Z);
        world.set_velocity(body, roll, spin).unwrap();
        for _ in 0..120 {
            run(&mut world, 1);
            let state = world.body(body).unwrap();
            let high = state.position.y - 0.5;
            assert!(high.abs() < tol(1e-4, 5e-4), "{shape:?}: {state:?}");
            let hop = state.linear_velocity.y;
            assert!(hop.abs() < tol(1e-3, 1e-2), "{shape:?}: {state:?}");
        }
        let speed = world.body(body).unwrap().linear_velocity.x;
        assert!((speed - 10.0).abs() < tol(1e-3, 5e-2), "{speed}");
    }
}

#[test]
fn a_contact_that_holds_does_not_slide_when_the_step_ends() {
    let mut settings = PhysicsSettings::default();
    settings.solver.substeps = 1;
    let mut world = OwnBackend::new(settings).unwrap();
    ground(&mut world);
    // Long and turned, so a push one way also turns it another way.
    let at = (0.5 * Vec3::Y, Quat::from_rotation_y(0.5));
    let long = boxed(1.0, 0.5, 0.2);
    let body = add(&mut world, BodyKind::Dynamic, long, at, (10.0, 0.0));
    let slide = Vec3::new(0.5, 0.0, 0.2);
    world.set_velocity(body, slide, Vec3::ZERO).unwrap();
    run(&mut world, 1);
    let state = world.body(body).unwrap();
    let foot = state.linear_velocity + state.angular_velocity.cross(-0.5 * Vec3::Y);
    let slip = foot.x.hypot(foot.z);
    assert!(slip < tol(1e-9, 1e-5), "{slip}: {state:?}");
}

#[test]
fn nothing_slows_a_box_that_spins_without_friction() {
    let mut world = world();
    let ice = (0.0, 0.0);
    let floor = (-0.5 * Vec3::Y, Quat::IDENTITY);
    let slab = boxed(5.0, 0.5, 5.0);
    add(&mut world, BodyKind::Static, slab, floor, ice);
    let at = (0.5 * Vec3::Y, Quat::IDENTITY);
    let cube = boxed(0.5, 0.5, 0.5);
    let body = add(&mut world, BodyKind::Dynamic, cube, at, ice);
    world.set_velocity(body, Vec3::ZERO, 2.0 * Vec3::Y).unwrap();
    run(&mut world, 60);
    let spin = world.body(body).unwrap().angular_velocity.y;
    assert!((spin - 2.0).abs() < tol(1e-6, 1e-3), "{spin}");
}

#[test]
fn only_what_closes_at_one_metre_a_second_or_more_bounces() {
    for (speed, back) in [(0.9, 0.0), (1.0, 1.0), (1.1, 1.1)] {
        let mut world = weightless();
        let sticky = (0.0, 1.0);
        let slab = boxed(5.0, 0.5, 5.0);
        let floor = (-0.5 * Vec3::Y, Quat::IDENTITY);
        add(&mut world, BodyKind::Static, slab, floor, sticky);
        let at = (0.6 * Vec3::Y, Quat::IDENTITY);
        let body = add(&mut world, BodyKind::Dynamic, ball(0.5), at, sticky);
        let down = -speed * Vec3::Y;
        world.set_velocity(body, down, Vec3::ZERO).unwrap();
        run(&mut world, 30);
        let now = world.body(body).unwrap().linear_velocity.y;
        assert!((now - back).abs() < tol(1e-6, 1e-3), "{speed}: {now}");
    }
}

#[test]
fn a_spinning_cube_slows_as_the_friction_at_its_corners_says() {
    let mut world = world();
    let (friction, spin, time) = (0.1, 5.0, 0.5);
    let surface = (friction, 0.0);
    let floor = (-0.5 * Vec3::Y, Quat::IDENTITY);
    let slab = boxed(5.0, 0.5, 5.0);
    add(&mut world, BodyKind::Static, slab, floor, surface);
    let at = (0.5 * Vec3::Y, Quat::IDENTITY);
    let cube = boxed(0.5, 0.5, 0.5);
    let body = add(&mut world, BodyKind::Dynamic, cube, at, surface);
    world
        .set_velocity(body, Vec3::ZERO, spin * Vec3::Y)
        .unwrap();
    run(&mut world, 30);
    // The weight pulls at the corners, 1/sqrt(2) from the middle; the inertia is a sixth of the
    // mass.
    let slowing = friction * 9.81 * 6.0 * std::f64::consts::FRAC_1_SQRT_2 as Real;
    let now = world.body(body).unwrap().angular_velocity.y;
    let off = now - (spin - slowing * time);
    assert!(off.abs() < 0.01 * slowing * time, "{now}, off by {off}");
}
