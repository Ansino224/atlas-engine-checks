//! One-way colliders and surfaces that move, with rigid bodies (PH-14).

use atlas_math::{Quat, Real, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{
    Axes, BodyDesc, BodyId, BodyKind, BoxPart, ColliderDesc, ContactPhase, OneWay, OneWayQuery,
    PhysicsBackend, PhysicsSettings, QueryFilter, Shape, TeleportVelocity,
};

use crate::common::{bits, ground, per_precision, pyramid, run, tol, weightless, world};

const DT: Real = 1.0 / 60.0;

pub fn boxed(half: Vec3) -> ColliderDesc {
    ColliderDesc::new(Shape::Box { half_extents: half })
}

/// A platform 6 m wide and 0.2 m thick with its middle at `at`, held from above only.
pub fn platform(world: &mut dyn PhysicsBackend, kind: BodyKind, at: Vec3) -> BodyId {
    let collider = ColliderDesc {
        one_way: Some(OneWay::default()),
        ..boxed(Vec3::new(3.0, 0.1, 3.0))
    };
    let desc = BodyDesc::with_colliders(kind, vec![collider], at);
    world.add_body(&desc).unwrap()
}

/// A static belt 20 m long whose top is the plane y = 0 of its frame, turned by `turn`.
pub fn belt(world: &mut dyn PhysicsBackend, velocity: Vec3, turn: Quat) -> BodyId {
    let collider = ColliderDesc {
        position: Vec3::new(0.0, -0.5, 0.0),
        surface_velocity: velocity,
        ..boxed(Vec3::new(10.0, 0.5, 2.0))
    };
    let mut desc = BodyDesc::with_colliders(BodyKind::Static, vec![collider], Vec3::ZERO);
    desc.rotation = turn;
    world.add_body(&desc).unwrap()
}

fn thrown(world: &mut dyn PhysicsBackend, shape: Shape, at: Vec3, velocity: Vec3) -> BodyId {
    let mut desc = BodyDesc::new(BodyKind::Dynamic, shape, at);
    desc.linear_velocity = velocity;
    world.add_body(&desc).unwrap()
}

fn crate_of(half: Real) -> Shape {
    Shape::Box {
        half_extents: Vec3::splat(half),
    }
}

fn at(world: &dyn PhysicsBackend, body: BodyId) -> Vec3 {
    world.body(body).unwrap().position
}

fn speed(world: &dyn PhysicsBackend, body: BodyId) -> Vec3 {
    world.body(body).unwrap().linear_velocity
}

#[test]
fn a_body_passes_up_through_a_one_way_platform_and_lands() {
    let shapes = [
        (crate_of(0.25), 0.25),
        (Shape::Sphere { radius: 0.25 }, 0.25),
        (
            Shape::Capsule {
                half_height: 0.25,
                radius: 0.2,
            },
            0.45,
        ),
    ];
    // The platform is met at another moment of the step each time.
    for (shape, low) in shapes {
        for phase in 0..8u8 {
            let mut world = world();
            platform(&mut world, BodyKind::Static, Vec3::new(0.0, 2.0, 0.0));
            let start = 0.5 + 0.11 * Real::from(phase) / 8.0;
            let place = Vec3::new(0.0, start, 0.0);
            let mut desc = BodyDesc::new(BodyKind::Dynamic, shape.clone(), place);
            desc.linear_velocity = Vec3::new(0.0, 7.0, 0.0);
            desc.contact_events = true;
            let body = world.add_body(&desc).unwrap();
            let (mut top, mut started) = (start, 0);
            for _ in 0..240 {
                world.step().unwrap();
                top = top.max(at(&world, body).y);
                let events = world.contact_events().iter();
                started += events.filter(|e| e.phase == ContactPhase::Started).count();
            }
            // As high as in open air: v^2 / 2 g, to a step's rounding.
            let free = start + 49.0 / (2.0 * 9.81);
            assert!((top - free).abs() < 0.07, "{shape:?} {phase}: {top} {free}");
            let end = at(&world, body);
            let rest = 2.1 + low;
            assert!((end.y - rest).abs() < 0.01, "{shape:?} {phase}: {end:?}");
            assert_eq!(started, 1, "{shape:?} {phase}: touched on landing only");
        }
    }
}

#[test]
fn a_fast_body_passes_and_lands_too() {
    // 0.5 m a step: faster than the platform is thick and the body is wide.
    for phase in 0..8u8 {
        let mut world = world();
        platform(&mut world, BodyKind::Static, Vec3::new(0.0, 2.0, 0.0));
        let start = -4.0 + 0.5 * Real::from(phase) / 8.0;
        let body = thrown(
            &mut world,
            Shape::Sphere { radius: 0.2 },
            Vec3::new(0.0, start, 0.0),
            Vec3::new(0.0, 30.0, 0.0),
        );
        run(&mut world, 60);
        let up = at(&world, body).y;
        let free = start + 30.0 - 0.5 * 9.81;
        // Where the sweep first meets the platform, at most the rest of one step is lost.
        assert!((up - free).abs() < 0.7, "{phase}: {up} against {free}");
        run(&mut world, 400);
        let end = at(&world, body).y;
        assert!((end - 2.3).abs() < 0.01, "{phase}: {end}");
    }
}

#[test]
fn a_body_that_does_not_get_through_falls_back() {
    // Its top, its middle and nearly its bottom get above the platform.
    for up in [4.4, 5.2, 5.5] {
        let mut world = world();
        ground(&mut world);
        platform(&mut world, BodyKind::Static, Vec3::new(0.0, 1.5, 0.0));
        let start = Vec3::new(0.0, 0.25, 0.0);
        let body = thrown(&mut world, crate_of(0.25), start, Vec3::new(0.0, up, 0.0));
        let mut top: Real = 0.0;
        for _ in 0..180 {
            world.step().unwrap();
            top = top.max(at(&world, body).y);
        }
        assert!(top > 1.15 && top < 1.84, "{up}: {top}");
        let end = at(&world, body);
        assert!((end.y - 0.25).abs() < 0.01, "{up}: {end:?}");
    }
}

#[test]
fn a_body_goes_through_the_edge_of_a_one_way_platform() {
    for fast in [3.0, 25.0] {
        let mut world = weightless();
        platform(&mut world, BodyKind::Static, Vec3::ZERO);
        let start = Vec3::new(-5.0, 0.0, 0.0);
        let body = thrown(&mut world, crate_of(0.3), start, Vec3::new(fast, 0.0, 0.0));
        run(&mut world, if fast > 10.0 { 24 } else { 200 });
        let (end, v) = (at(&world, body), speed(&world, body));
        // At most the rest of a step is lost where a fast one first meets it.
        assert!((end.x - 5.0).abs() <= 1.1 * fast * DT, "{fast}: {end:?}");
        assert!((v.x - fast).abs() < tol(1e-6), "{v:?}");
        assert!(end.y.abs() + end.z.abs() < tol(1e-6), "{end:?}");
    }
}

#[test]
fn the_side_that_holds_turns_with_the_collider() {
    // The collider is turned in a body that is turned too: its up is the world's +x.
    let quarter = Quat::from_rotation_z(-std::f64::consts::FRAC_PI_4 as Real);
    let end = |from: Real, one_way: Option<OneWay>| {
        let mut world = weightless();
        let collider = ColliderDesc {
            rotation: quarter,
            one_way,
            ..boxed(Vec3::new(3.0, 0.1, 3.0))
        };
        let mut wall = BodyDesc::with_colliders(BodyKind::Static, vec![collider], Vec3::ZERO);
        wall.rotation = quarter;
        world.add_body(&wall).unwrap();
        let start = Vec3::new(from, 0.0, 0.0);
        let body = thrown(&mut world, crate_of(0.25), start, -start);
        run(&mut world, 120);
        at(&world, body).x
    };
    let sided = Some(OneWay::default());
    let through = end(-3.0, sided);
    assert!((through - 3.0).abs() < 0.02, "{through}");
    let held = end(3.0, sided);
    assert!(held > 0.34 && held < 0.6, "{held}");
    assert_eq!(bits(held), bits(end(3.0, None)), "as a solid one does");
    // Another direction in the same frame: the underside holds.
    let mut world = weightless();
    let collider = ColliderDesc {
        one_way: Some(OneWay {
            direction: Vec3::new(0.0, -2.0, 0.0),
            ..OneWay::default()
        }),
        ..boxed(Vec3::new(3.0, 0.1, 3.0))
    };
    let wall = BodyDesc::with_colliders(BodyKind::Static, vec![collider], Vec3::ZERO);
    world.add_body(&wall).unwrap();
    let low = Vec3::new(-1.0, -2.0, 0.0);
    let up = thrown(&mut world, crate_of(0.25), low, Vec3::Y);
    let down = thrown(&mut world, crate_of(0.25), -low, -Vec3::Y);
    run(&mut world, 240);
    let (up, down) = (at(&world, up).y, at(&world, down).y);
    assert!(up < -0.34 && up > -0.6, "{up}");
    assert!((down + 2.0).abs() < 0.02, "{down}");
}

#[test]
fn a_sloped_platform_holds_what_rests_on_it() {
    let lean = Quat::from_rotation_z((20.0 as Real).to_radians());
    let mut world = world();
    let middle = Vec3::new(0.0, 2.0, 0.0);
    let platform = platform(&mut world, BodyKind::Kinematic, middle);
    world
        .set_pose(platform, middle, lean, TeleportVelocity::Clear)
        .unwrap();
    let place = middle + lean * Vec3::Y * 0.36;
    let mut desc = BodyDesc::new(BodyKind::Dynamic, crate_of(0.25), place);
    desc.rotation = lean;
    let body = world.add_body(&desc).unwrap();
    run(&mut world, 120);
    let start = at(&world, body);
    run(&mut world, 240);
    let end = at(&world, body);
    assert!((end - start).length() < 0.02, "{start:?} {end:?}");
    // And one that comes from below goes through it.
    let below = Vec3::new(1.5, 1.0, 0.0);
    let up = thrown(&mut world, crate_of(0.2), below, Vec3::new(0.0, 8.0, 0.0));
    run(&mut world, 45);
    assert!(at(&world, up).y > 3.5, "{:?}", at(&world, up));
}

#[test]
fn a_body_rests_on_a_one_way_platform_that_moves() {
    for velocity in [
        Vec3::new(0.0, 2.0, 0.0),
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(1.0, 1.0, 1.0),
    ] {
        let mut world = world();
        let start = Vec3::new(0.0, 10.0, 0.0);
        let platform = platform(&mut world, BodyKind::Kinematic, start);
        let top = start + Vec3::new(0.0, 0.36, 0.0);
        let body = thrown(&mut world, crate_of(0.25), top, Vec3::ZERO);
        run(&mut world, 30);
        let before = at(&world, body) - at(&world, platform);
        for tick in 1..=180u8 {
            let target = start + velocity * DT * Real::from(tick);
            world
                .set_kinematic_target(platform, target, Quat::IDENTITY)
                .unwrap();
            world.step().unwrap();
            let on = at(&world, body) - at(&world, platform);
            assert!((on.y - 0.35).abs() < 0.04, "{velocity:?} {tick}: {on:?}");
        }
        let on = at(&world, body) - at(&world, platform);
        // It slips until friction has brought it to the platform's speed: v^2 / (2 mu g).
        assert!((on - before).length() < 0.25, "{velocity:?}: {on:?}");
        let v = speed(&world, body);
        assert!((v - velocity).length() < 0.02, "{velocity:?}: {v:?}");
    }
}

#[test]
fn a_platform_that_rises_into_a_body_takes_it_and_one_that_sinks_goes_through() {
    let mut world = world();
    let rising = platform(&mut world, BodyKind::Kinematic, Vec3::ZERO);
    let high = Vec3::new(20.0, 3.0, 0.0);
    let sinking = platform(&mut world, BodyKind::Kinematic, high);
    let under = Vec3::new(20.0, 0.0, 0.0);
    let floor = BodyDesc::new(BodyKind::Static, crate_of(1.0), under);
    world.add_body(&floor).unwrap();
    let falling = Vec3::new(0.0, 3.0, 0.0);
    let falls = thrown(&mut world, crate_of(0.25), falling, Vec3::ZERO);
    let waiting = Vec3::new(20.0, 1.26, 0.0);
    let waits = thrown(&mut world, crate_of(0.25), waiting, Vec3::ZERO);
    for tick in 1..=120u8 {
        let way = Vec3::new(0.0, Real::from(tick) * DT * 1.5, 0.0);
        for (body, target) in [(rising, way), (sinking, high - way)] {
            world
                .set_kinematic_target(body, target, Quat::IDENTITY)
                .unwrap();
        }
        world.step().unwrap();
    }
    let on = at(&world, falls).y - at(&world, rising).y;
    assert!((on - 0.35).abs() < 0.04, "{on}");
    let rest = at(&world, waits).y;
    assert!((rest - 1.25).abs() < 0.01, "not pushed down: {rest}");
}

/// Four boxes side by side: a shape whose contacts Rapier merges anew in each step.
fn planks() -> ColliderDesc {
    let part = |x: Real| BoxPart {
        center: Vec3::new(x, 0.0, 0.0),
        half_extents: Vec3::new(0.2, 0.1, 1.0),
    };
    let parts = vec![part(-0.6), part(-0.2), part(0.2), part(0.6)];
    ColliderDesc {
        one_way: Some(OneWay::default()),
        ..ColliderDesc::new(Shape::Boxes(parts))
    }
}

#[test]
fn a_platform_of_boxes_holds_a_hard_landing() {
    for phase in 0..8u8 {
        let mut world = world();
        let floor = BodyDesc::with_colliders(BodyKind::Static, vec![planks()], Vec3::ZERO);
        world.add_body(&floor).unwrap();
        // 20 cm a step, less than makes Rapier sweep it: it meets the planks from inside.
        let start = Vec3::new(0.0, 1.0 + 0.2 * Real::from(phase) / 8.0, 0.0);
        let body = thrown(&mut world, crate_of(0.5), start, Vec3::new(0.0, -12.0, 0.0));
        run(&mut world, 240);
        let end = at(&world, body).y;
        assert!((end - 0.6).abs() < 0.01, "{phase}: {end}");
        // Up beside the crate, and down again.
        let below = Vec3::new(0.0, -1.5, 0.8);
        let up = thrown(&mut world, crate_of(0.2), below, Vec3::new(0.0, 7.0, 0.0));
        run(&mut world, 40);
        assert!(at(&world, up).y > 0.5, "{phase}: {:?}", at(&world, up));
        run(&mut world, 120);
        let end = at(&world, up).y;
        assert!((end - 0.3).abs() < 0.01, "{phase}: {end}");
    }
}

#[test]
fn a_body_held_deep_stays_held_while_nothing_presses_it() {
    let mut seen: Vec<Real> = Vec::new();
    for phase in 0..8u8 {
        let mut world = world();
        platform(&mut world, BodyKind::Static, Vec3::new(0.0, -0.1, 0.0));
        let start = Vec3::new(0.0, 1.0 + 0.2 * Real::from(phase) / 8.0, 0.0);
        let body = thrown(&mut world, crate_of(0.5), start, Vec3::new(0.0, -12.0, 0.0));
        while at(&world, body).y > 0.5 {
            world.step().unwrap();
        }
        // The step that stops it, one in which it leaves faster than it is pushed out, and then
        // it is pressed down again.
        world.step().unwrap();
        world.set_velocity(body, Vec3::Y, Vec3::ZERO).unwrap();
        world.step().unwrap();
        let depth = 0.5 - at(&world, body).y;
        world
            .set_velocity(body, -Vec3::Y * 0.1, Vec3::ZERO)
            .unwrap();
        seen.push(depth);
        run(&mut world, 120);
        let end = at(&world, body).y;
        assert!((end - 0.5).abs() < 0.01, "{phase}: {end}");
    }
    // More than 1 cm and the way of a step: what would not be held if it came so.
    assert!(seen.iter().any(|depth| *depth > 0.02), "{seen:?}");
}

#[test]
fn a_body_that_leaves_slowly_is_not_touched() {
    // 5 mm a step: for two steps its bottom is inside by less than what still counts as on it.
    let mut world = weightless();
    platform(&mut world, BodyKind::Static, Vec3::ZERO);
    let mut desc = BodyDesc::new(BodyKind::Dynamic, crate_of(0.25), Vec3::new(0.0, -0.5, 0.0));
    desc.linear_velocity = Vec3::new(0.0, 0.3, 0.0);
    desc.contact_events = true;
    let body = world.add_body(&desc).unwrap();
    for tick in 0..240 {
        world.step().unwrap();
        assert!(world.contact_events().is_empty(), "{tick}");
    }
    let end = at(&world, body).y;
    assert!((end - 0.7).abs() < tol(1e-6), "{end}");
}

#[test]
fn a_heavy_pile_stays_on_a_one_way_platform() {
    let mut world = world();
    platform(&mut world, BodyKind::Static, Vec3::new(0.0, -0.1, 0.0));
    let mut pile = Vec::new();
    for layer in 0..6u8 {
        let mut part = ColliderDesc::new(crate_of(0.25));
        // The one on top weighs 20 times the others.
        part.material.density = if layer == 5 { 10_000.0 } else { 500.0 };
        let place = Vec3::new(0.0, 0.251 + 0.502 * Real::from(layer), 0.0);
        let desc = BodyDesc::with_colliders(BodyKind::Dynamic, vec![part], place);
        pile.push(world.add_body(&desc).unwrap());
    }
    run(&mut world, 600);
    for (layer, body) in (0u8..).zip(&pile) {
        let height = at(&world, *body).y;
        let wanted = 0.25 + 0.5 * Real::from(layer);
        assert!((height - wanted).abs() < 0.05, "{layer}: {height}");
    }
}

#[test]
fn no_one_way_is_bit_identical() {
    // A shelf held from above only answers what lands flat on it bit for bit as a solid one, and a
    // world without such surfaces is written as before there were any.
    let end = |one_way: Option<OneWay>| {
        let mut world = world();
        pyramid(&mut world, 5);
        let mut shelf = boxed(Vec3::new(3.0, 0.1, 3.0));
        shelf.one_way = one_way;
        let place = Vec3::new(20.0, 2.0, 0.0);
        let shelf = BodyDesc::with_colliders(BodyKind::Static, vec![shelf], place);
        world.add_body(&shelf).unwrap();
        for i in 0..4u8 {
            let x = 18.2 + 1.2 * Real::from(i);
            let drop = Vec3::new(x, 3.0 + Real::from(i), 0.1);
            thrown(&mut world, crate_of(0.3), drop, Vec3::ZERO);
        }
        run(&mut world, 200);
        let saved = world.save_state().unwrap();
        let bytes = world.encode_state(&saved).unwrap();
        (world.state_hash(), bytes[8])
    };
    let plain = end(None);
    assert_eq!(plain.1, 1, "the layout every build reads");
    assert_eq!(end(Some(OneWay::default())), (plain.0, 2));
}

#[test]
fn a_crate_on_a_conveyor_moves_at_its_speed() {
    for velocity in [
        Vec3::new(1.5, 0.0, 0.0),
        Vec3::new(-2.0, 0.0, 0.0),
        // Slower than Rapier lets a body fall asleep.
        Vec3::new(0.04, 0.0, 0.0),
        // Only the part along the belt pulls.
        Vec3::new(1.0, 5.0, 0.0),
    ] {
        let mut world = world();
        let belt = belt(&mut world, velocity, Quat::IDENTITY);
        let place = Vec3::new(0.0, 0.26, 0.0);
        let body = thrown(&mut world, crate_of(0.25), place, Vec3::ZERO);
        run(&mut world, 120);
        let start = at(&world, body);
        run(&mut world, 120);
        let end = at(&world, body);
        let moved = (end.x - start.x) / 2.0;
        let off = (moved - velocity.x).abs();
        assert!(off < per_precision(1e-3, 3e-3), "{velocity:?}: {moved} m/s");
        assert!((end.y - 0.25).abs() < 0.01 && end.z.abs() < 0.01, "{end:?}");
        assert!(!world.body(body).unwrap().sleeping);
        assert_eq!(at(&world, belt), Vec3::ZERO, "the belt itself stays");
    }
}

#[test]
fn the_part_of_a_belt_into_its_load_does_nothing() {
    let end = |velocity: Vec3| {
        let mut world = world();
        belt(&mut world, velocity, Quat::IDENTITY);
        let place = Vec3::new(0.0, 0.26, 0.0);
        let body = thrown(&mut world, crate_of(0.25), place, Vec3::ZERO);
        run(&mut world, 60);
        at(&world, body)
    };
    let flat = end(Vec3::new(1.0, 0.0, 0.0));
    for into in [50.0, -50.0] {
        let off = (end(Vec3::new(1.0, into, 0.0)) - flat).length();
        assert!(off < tol(1e-5), "{into}: {off}");
    }
}

#[test]
fn a_conveyor_carries_up_and_down_a_slope() {
    for (degrees, velocity) in [(15.0, 1.0), (15.0, -1.0), (-15.0, 1.0)] {
        let mut world = world();
        let lean = Quat::from_rotation_z((degrees as Real).to_radians());
        belt(&mut world, Vec3::new(velocity, 0.0, 0.0), lean);
        let place = lean * Vec3::Y * 0.26;
        let mut desc = BodyDesc::new(BodyKind::Dynamic, crate_of(0.25), place);
        desc.rotation = lean;
        let body = world.add_body(&desc).unwrap();
        run(&mut world, 120);
        let v = lean.inverse() * speed(&world, body);
        let off = (v - Vec3::new(velocity, 0.0, 0.0)).length();
        assert!(off < 0.02, "{degrees} {velocity}: {v:?}");
    }
}

#[test]
fn a_conveyor_turns_with_its_body() {
    // A disc that turns at 0.5 rad/s and moves its surface along its own x at 1 m/s.
    let mut world = world();
    let collider = ColliderDesc {
        position: Vec3::new(0.0, -0.5, 0.0),
        surface_velocity: Vec3::new(1.0, 0.0, 0.0),
        ..boxed(Vec3::new(10.0, 0.5, 10.0))
    };
    let desc = BodyDesc::with_colliders(BodyKind::Kinematic, vec![collider], Vec3::ZERO);
    let turner = world.add_body(&desc).unwrap();
    let place = Vec3::new(0.0, 0.26, 0.0);
    let body = thrown(&mut world, crate_of(0.25), place, Vec3::ZERO);
    for tick in 1..=180u8 {
        let turn = Quat::from_rotation_y(0.5 * DT * Real::from(tick));
        world
            .set_kinematic_target(turner, Vec3::ZERO, turn)
            .unwrap();
        world.step().unwrap();
    }
    let state = world.body(body).unwrap();
    let spin = Vec3::new(0.0, 0.5, 0.0);
    let wanted = Quat::from_rotation_y(1.5) * Vec3::X + spin.cross(state.position);
    let off = (state.linear_velocity - wanted).length();
    assert!(off < 0.05, "{:?} against {wanted:?}", state.linear_velocity);
    let miss = (state.angular_velocity - spin).length();
    assert!(miss < 0.05, "{state:?}");
}

#[test]
fn a_stack_rides_a_conveyor() {
    let mut world = world();
    belt(&mut world, Vec3::new(1.0, 0.0, 0.0), Quat::IDENTITY);
    let mut stack = Vec::new();
    for i in 0..4u8 {
        let place = Vec3::new(-4.0, 0.251 + 0.501 * Real::from(i), 0.0);
        stack.push(thrown(&mut world, crate_of(0.25), place, Vec3::ZERO));
    }
    run(&mut world, 300);
    let low = at(&world, stack[0]);
    for (i, body) in (0u8..).zip(&stack) {
        let state = world.body(*body).unwrap();
        let on = state.position - low;
        assert!((on.y - 0.5 * Real::from(i)).abs() < 0.02, "{i}: {on:?}");
        assert!(on.x.abs() < 0.2, "{i}: {on:?}");
    }
    // It rocks a little, so its speed is that of a second.
    run(&mut world, 60);
    let moved = at(&world, stack[0]).x - low.x;
    assert!((moved - 1.0).abs() < 0.02, "{moved}");
}

#[test]
fn two_surfaces_that_touch_pull_with_their_difference() {
    // A crate whose own surface moves as fast as the belt under it: it stays.
    let collider = ColliderDesc {
        surface_velocity: Vec3::new(1.0, 0.0, 0.0),
        ..boxed(Vec3::splat(0.25))
    };
    let start = Vec3::new(0.0, 0.26, 0.0);
    let desc = BodyDesc::with_colliders(BodyKind::Dynamic, vec![collider], start);
    let mut on_belt = world();
    belt(&mut on_belt, Vec3::new(1.0, 0.0, 0.0), Quat::IDENTITY);
    let still = on_belt.add_body(&desc).unwrap();
    run(&mut on_belt, 60);
    let x = at(&on_belt, still).x;
    assert!(x.abs() < 0.01, "{x}");
    // Tracks on a floor that does not move drive the other way.
    let mut on_floor = world();
    ground(&mut on_floor);
    let tracked = on_floor.add_body(&desc).unwrap();
    run(&mut on_floor, 60);
    let v = speed(&on_floor, tracked).x;
    assert!((v + 1.0).abs() < 0.01, "{v}");
}

#[test]
fn a_platform_in_a_plane_works_as_in_two_dimensions() {
    let mut world = world();
    let one = platform(&mut world, BodyKind::Static, Vec3::new(0.0, 2.0, 0.0));
    let mut desc = BodyDesc::new(BodyKind::Dynamic, crate_of(0.25), Vec3::Y);
    desc.linear_velocity = Vec3::new(0.5, 6.0, 0.0);
    desc.lock_position = Axes {
        z: true,
        ..Axes::default()
    };
    desc.lock_rotation = Axes {
        x: true,
        y: true,
        z: false,
    };
    let body = world.add_body(&desc).unwrap();
    run(&mut world, 180);
    let end = at(&world, body);
    assert!((end.y - 2.35).abs() < 0.01, "{end:?}");
    assert!(end.z.abs() < tol(1e-9), "{end:?}");
    world.remove_body(one).unwrap();
    run(&mut world, 30);
    assert!(at(&world, body).y < 1.5);
}

/// Crates on their way up through, on, and under platforms, and a stack on a belt.
fn busy(threads: usize) -> RapierBackend {
    let mut world = RapierBackend::with_threads(PhysicsSettings::default(), threads).unwrap();
    belt(&mut world, Vec3::new(1.0, 0.0, 0.3), Quat::IDENTITY);
    for i in 0..8u8 {
        let x = Real::from(i) * 2.0 - 7.0;
        let shelf = Vec3::new(x, 2.0 + 0.1 * Real::from(i), 8.0);
        platform(&mut world, BodyKind::Static, shelf);
        let up = Vec3::new(0.3, 6.0 + 0.2 * Real::from(i), 0.0);
        thrown(&mut world, crate_of(0.25), Vec3::new(x, 1.0, 8.0), up);
        let high = Vec3::new(x, 0.3 + 0.6 * Real::from(i % 3), 0.0);
        thrown(&mut world, crate_of(0.25), high, Vec3::ZERO);
    }
    world
}

#[test]
fn surfaces_hash_the_same_at_1_and_4_threads() {
    let hashes = |threads: usize| -> Vec<u64> {
        let mut world = busy(threads);
        let mut out = Vec::new();
        for _ in 0..180 {
            world.step().unwrap();
            out.push(world.state_hash());
        }
        out
    };
    assert_eq!(hashes(1), hashes(4));
}

#[test]
fn surfaces_go_on_after_a_save_in_the_middle() {
    // Ticks with crates inside the platforms on the way up, landing, and at rest.
    for half in [8, 14, 60, 150] {
        let mut world = busy(1);
        run(&mut world, half);
        let saved = world.save_state().unwrap();
        let bytes = world.encode_state(&saved).unwrap();
        run(&mut world, 120);
        let end = world.state_hash();
        world.restore_state(&saved).unwrap();
        run(&mut world, 120);
        assert_eq!(world.state_hash(), end, "{half}: restored");
        let mut fresh = RapierBackend::new(PhysicsSettings::default()).unwrap();
        let read = fresh.decode_state(&bytes).unwrap();
        fresh.restore_state(&read).unwrap();
        run(&mut fresh, 120);
        assert_eq!(fresh.state_hash(), end, "{half}: from the bytes");
    }
}

#[test]
fn a_query_sees_a_one_way_collider_as_asked() {
    let mut world = world();
    let collider = ColliderDesc {
        one_way: Some(OneWay::default()),
        surface_velocity: Vec3::new(0.0, 0.0, 2.0),
        ..boxed(Vec3::new(3.0, 0.1, 3.0))
    };
    let mut desc = BodyDesc::with_colliders(BodyKind::Static, vec![collider], Vec3::ZERO);
    desc.rotation = Quat::from_rotation_y(std::f64::consts::FRAC_PI_2 as Real);
    let shelf = world.add_body(&desc).unwrap();
    let over = Vec3::new(0.0, 4.0, 0.0);
    let roof = BodyDesc::new(BodyKind::Static, crate_of(1.0), over);
    let roof = world.add_body(&roof).unwrap();
    world.step().unwrap();
    let asked = |one_way| QueryFilter {
        one_way,
        ..QueryFilter::default()
    };
    let solid = asked(OneWayQuery::Solid);
    let sided = asked(OneWayQuery::Sided { margin: 0.05 });
    let ignored = asked(OneWayQuery::Ignored);
    let (below, above) = (Vec3::new(0.0, -1.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
    let ball = Shape::Sphere { radius: 0.2 };
    let turn = Quat::IDENTITY;
    let hits = |from: Vec3, way: Vec3, filter| {
        let ray = world.cast_ray(from, way, 10.0, filter).unwrap();
        let shape = world.cast_shape(&ball, from, turn, way, 10.0, filter);
        let (ray, shape) = (ray.map(|h| h.body), shape.unwrap().map(|h| h.body));
        assert_eq!(ray, shape, "{from:?} {way:?}");
        ray
    };
    assert_eq!(hits(below, Vec3::Y, solid), Some(shelf));
    assert_eq!(hits(below, Vec3::Y, sided), Some(roof), "to the next");
    assert_eq!(hits(below, Vec3::Y, ignored), Some(roof));
    assert_eq!(hits(above, -Vec3::Y, solid), Some(shelf));
    assert_eq!(hits(above, -Vec3::Y, sided), Some(shelf));
    assert_eq!(hits(above, -Vec3::Y, ignored), None);
    let hit = world.cast_ray(above, -Vec3::Y, 10.0, sided).unwrap();
    let moves = hit.unwrap().surface_velocity;
    let off = (moves - Vec3::new(2.0, 0.0, 0.0)).length();
    assert!(off < tol(1e-9), "turned with the body: {moves:?}");
    let inside = world.cast_ray(Vec3::ZERO, -Vec3::Y, 10.0, sided).unwrap();
    assert_eq!(inside, None, "a ray that starts inside goes through");
    // A ball in it by less than the margin is on it; deeper, it goes through.
    for (height, held) in [(0.28, true), (0.22, false), (0.0, false), (-0.28, false)] {
        let place = Vec3::new(0.0, height, 0.0);
        let found = |filter| world.overlap(&ball, place, turn, filter).unwrap();
        assert_eq!(found(sided) == [shelf], held, "{height}");
        assert_eq!(found(solid), [shelf], "{height}");
        assert_eq!(found(ignored), [], "{height}");
        let down = world.cast_shape(&ball, place, turn, -Vec3::Y, 1.0, sided);
        assert_eq!(down.unwrap().is_some(), held, "{height}");
    }
}

#[test]
fn bad_surfaces_are_coded_errors() {
    let mut world = world();
    let side = |direction: Vec3, angle: Real| ColliderDesc {
        one_way: Some(OneWay { direction, angle }),
        ..boxed(Vec3::ONE)
    };
    let moves = |velocity: Vec3| ColliderDesc {
        surface_velocity: velocity,
        ..boxed(Vec3::ONE)
    };
    let nowhere = Vec3::new(Real::NAN, 1.0, 0.0);
    for (collider, what) in [
        (side(Vec3::ZERO, 0.5), "one-way direction"),
        (side(nowhere, 0.5), "one-way direction"),
        (side(Vec3::Y, 1.6), "one-way angle"),
        (side(Vec3::Y, -0.1), "one-way angle"),
        (side(Vec3::Y, Real::NAN), "one-way angle"),
        (moves(nowhere), "surface velocity"),
    ] {
        let desc = BodyDesc::with_colliders(BodyKind::Static, vec![collider], Vec3::ZERO);
        let error = world.add_body(&desc).unwrap_err();
        assert!(error.to_string().contains(what), "{what}: {error}");
    }
    let flat = vec![side(Vec3::Y, 0.0)];
    let flat = BodyDesc::with_colliders(BodyKind::Static, flat, Vec3::ZERO);
    assert!(world.add_body(&flat).is_ok());
}
