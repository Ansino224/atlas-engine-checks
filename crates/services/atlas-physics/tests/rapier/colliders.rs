//! Several colliders per body: offsets, sensors and collision layers.

use crate::common::tol;
use atlas_jobs::JobSystem;
use atlas_math::{Quat, Real, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, ColliderDesc, ContactEvent, ContactPhase, Mass, MassProperties,
    PhysicsBackend, PhysicsSettings, Response, ResponseMatrix, Shape,
};

use crate::common::{angle_between, ground, real, run, weightless, world};

fn cube_shape(half: Real) -> Shape {
    Shape::Box {
        half_extents: Vec3::splat(half),
    }
}

fn at(shape: Shape, position: Vec3) -> ColliderDesc {
    ColliderDesc {
        position,
        ..ColliderDesc::new(shape)
    }
}

/// Every event of `ticks` steps, with its tick.
fn log(world: &mut dyn PhysicsBackend, ticks: u64) -> Vec<(u64, ContactEvent)> {
    let mut out = Vec::new();
    for tick in 0..ticks {
        world.step().unwrap();
        out.extend(world.contact_events().iter().map(|e| (tick, *e)));
    }
    out
}

#[test]
fn a_body_with_two_offset_colliders_rests_on_both() {
    let mut world = world();
    let floor = ground(&mut world);
    // A small box 1 m to the left and a capsule 1 m to the right, turned to lie along z: both
    // reach 0.25 m below the body origin only with the capsule's offset rotation applied.
    let capsule = ColliderDesc {
        rotation: Quat::from_rotation_x(std::f64::consts::FRAC_PI_2 as Real),
        ..at(
            Shape::Capsule {
                half_height: 0.5,
                radius: 0.25,
            },
            Vec3::new(1.0, 0.0, 0.0),
        )
    };
    let mut desc = BodyDesc::with_colliders(
        BodyKind::Dynamic,
        vec![at(cube_shape(0.25), Vec3::new(-1.0, 0.0, 0.0)), capsule],
        Vec3::new(0.0, 1.0, 0.0),
    );
    desc.contact_events = true;
    let body = world.add_body(&desc).unwrap();
    let events = log(&mut world, 240);
    let rest = world.body(body).unwrap();
    assert!((rest.position.y - 0.25).abs() < 0.02, "{rest:?}");
    assert!(rest.position.x.abs() < 0.02, "{rest:?}");
    assert!(
        angle_between(rest.rotation, Quat::IDENTITY) < 0.01,
        "{rest:?}"
    );
    // Two colliders touch the ground: the pair starts once.
    let phases: Vec<ContactPhase> = events.iter().map(|(_, e)| e.phase).collect();
    assert_eq!(phases, vec![ContactPhase::Started], "{events:?}");
    assert_eq!(
        (events[0].1.body_a, events[0].1.body_b),
        (floor.min(body), floor.max(body))
    );
}

#[test]
fn a_collider_offset_moves_the_centre_of_mass() {
    let mut world = weightless();
    // One unit cube 1 m along x: 1000 kg, centre of mass at (1, 0, 0), I = m (1 + 1) / 12.
    let offset = world
        .add_body(&BodyDesc::with_colliders(
            BodyKind::Dynamic,
            vec![at(cube_shape(0.5), Vec3::new(1.0, 0.0, 0.0))],
            Vec3::ZERO,
        ))
        .unwrap();
    world
        .apply_impulse_at_point(offset, Vec3::new(0.0, 1000.0, 0.0), Vec3::ZERO)
        .unwrap();
    let state = world.body(offset).unwrap();
    assert!((state.linear_velocity - Vec3::new(0.0, 1.0, 0.0)).length() < tol(1e-9));
    // w = I^-1 (r x J) with r = (-1, 0, 0): (0, 0, -1000) / (1000 / 6).
    let spin = state.angular_velocity - Vec3::new(0.0, 0.0, -6.0);
    assert!(spin.length() < tol(1e-9), "{state:?}");
    // At the centre of mass: no spin.
    world.set_velocity(offset, Vec3::ZERO, Vec3::ZERO).unwrap();
    world
        .apply_impulse_at_point(offset, Vec3::new(0.0, 1000.0, 0.0), Vec3::X)
        .unwrap();
    assert!(world.body(offset).unwrap().angular_velocity.length() < tol(1e-9));
    // A second cube on the other side brings it back to the origin; a sensor adds no mass.
    let sensor = ColliderDesc {
        sensor: true,
        ..at(cube_shape(2.0), Vec3::new(5.0, 0.0, 0.0))
    };
    let balanced = world
        .add_body(&BodyDesc::with_colliders(
            BodyKind::Dynamic,
            vec![
                at(cube_shape(0.5), Vec3::new(1.0, 0.0, 0.0)),
                at(cube_shape(0.5), Vec3::new(-1.0, 0.0, 0.0)),
                sensor,
            ],
            Vec3::new(0.0, 10.0, 0.0),
        ))
        .unwrap();
    world
        .apply_impulse_at_point(
            balanced,
            Vec3::new(0.0, 2000.0, 0.0),
            Vec3::new(0.0, 10.0, 0.0),
        )
        .unwrap();
    let state = world.body(balanced).unwrap();
    assert!(state.angular_velocity.length() < tol(1e-9), "{state:?}");
    assert!(
        (state.linear_velocity.y - 1.0).abs() < tol(1e-9),
        "{state:?}"
    );
}

/// A weightless world with a static sensor zone (a 2 m cube at the origin), a ball crossing it
/// at 3 m/s and a kinematic body walking into a second zone. Returns the zone, the ball, the
/// walker and the second zone.
fn sensor_scene(world: &mut dyn PhysicsBackend) -> [BodyId; 4] {
    let zone = |x: Real| {
        BodyDesc::with_colliders(
            BodyKind::Static,
            vec![ColliderDesc {
                sensor: true,
                ..ColliderDesc::new(cube_shape(1.0))
            }],
            Vec3::new(x, 0.0, 0.0),
        )
    };
    let first = world.add_body(&zone(0.0)).unwrap();
    let mut ball = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Sphere { radius: 0.25 },
        Vec3::new(-3.0, 0.0, 0.0),
    );
    ball.linear_velocity = Vec3::new(3.0, 0.0, 0.0);
    let ball = world.add_body(&ball).unwrap();
    let walker = world
        .add_body(&BodyDesc::new(
            BodyKind::Kinematic,
            Shape::Sphere { radius: 0.25 },
            Vec3::new(20.0, 0.0, 0.0),
        ))
        .unwrap();
    let second = world.add_body(&zone(23.0)).unwrap();
    [first, ball, walker, second]
}

/// Runs the sensor scene for 2 s, the walker moving 2 m/s along x, and logs the events.
fn sensor_log(world: &mut dyn PhysicsBackend, scene: [BodyId; 4]) -> Vec<(u64, ContactEvent)> {
    let mut out = Vec::new();
    for tick in 0..120_u32 {
        let x = 20.0 + 2.0 * real(tick + 1) / 60.0;
        world
            .set_kinematic_target(scene[2], Vec3::new(x, 0.0, 0.0), Quat::IDENTITY)
            .unwrap();
        world.step().unwrap();
        out.extend(world.contact_events().iter().map(|e| (u64::from(tick), *e)));
    }
    out
}

#[test]
fn a_sensor_reports_entered_and_left_and_pushes_nothing() {
    let mut world = weightless();
    let scene = sensor_scene(&mut world);
    let [zone, ball, walker, second] = scene;
    let events = sensor_log(&mut world, scene);
    let crossing: Vec<(u64, ContactPhase)> = events
        .iter()
        .filter(|(_, e)| (e.body_a, e.body_b) == (zone.min(ball), zone.max(ball)))
        .map(|(tick, e)| (*tick, e.phase))
        .collect();
    assert_eq!(crossing.len(), 2, "{events:?}");
    // The ball's surface reaches the zone at x = -1.25 (t = 0.58 s) and leaves it at 1.25.
    assert_eq!(crossing[0].1, ContactPhase::Entered);
    assert!((30..40).contains(&crossing[0].0), "{crossing:?}");
    assert_eq!(crossing[1].1, ContactPhase::Left);
    assert!((80..90).contains(&crossing[1].0), "{crossing:?}");
    // The sensor never pushed: the ball kept its velocity and position along the line.
    let state = world.body(ball).unwrap();
    assert!((state.linear_velocity - Vec3::new(3.0, 0.0, 0.0)).length() < tol(1e-9));
    assert!(
        (state.position - Vec3::new(3.0, 0.0, 0.0)).length() < tol(1e-9),
        "{state:?}"
    );
    // A kinematic body entering a static zone is reported too (a character in a trigger).
    let in_second: Vec<ContactPhase> = events
        .iter()
        .filter(|(_, e)| (e.body_a, e.body_b) == (walker.min(second), walker.max(second)))
        .map(|(_, e)| e.phase)
        .collect();
    assert_eq!(in_second, vec![ContactPhase::Entered], "{events:?}");
    // No contact phase for a pair that only overlaps a sensor.
    assert!(events
        .iter()
        .all(|(_, e)| matches!(e.phase, ContactPhase::Entered | ContactPhase::Left)));
    // The same events on every run and pool size.
    for threads in [1, 4] {
        let jobs = JobSystem::new(threads).unwrap();
        let mut logs = vec![(Vec::new(), 0); 4];
        jobs.parallel_for_each_mut(&mut logs, |out| {
            let mut world = weightless();
            let scene = sensor_scene(&mut world);
            *out = (sensor_log(&mut world, scene), world.state_hash());
        });
        let expected = (events.clone(), world.state_hash());
        assert!(logs.iter().all(|l| *l == expected), "{threads} threads");
    }
}

#[test]
fn a_sensor_on_a_body_reports_after_a_restore_like_the_first_run() {
    let mut world = weightless();
    let scene = sensor_scene(&mut world);
    run(&mut world, 50);
    let saved = world.save_state().unwrap();
    let first = sensor_log(&mut world, scene);
    world.restore_state(&saved).unwrap();
    assert_eq!(sensor_log(&mut world, scene), first);
}

/// A world whose response matrix makes layers 0 and 2 ignore each other and layers 0 and 3
/// only sense each other.
fn layered_world() -> RapierBackend {
    let mut response = ResponseMatrix::new();
    assert!(response.set(0, 2, Response::Ignore));
    assert!(response.set(0, 3, Response::Sense));
    RapierBackend::new(PhysicsSettings {
        response,
        ..PhysicsSettings::default()
    })
    .unwrap()
}

/// A dynamic unit cube on `layers` with `mask`, dropped from 1 m above the ground at `x`.
fn layered_cube(world: &mut dyn PhysicsBackend, x: Real, layers: u32, mask: u32) -> BodyId {
    let mut desc = BodyDesc::with_colliders(
        BodyKind::Dynamic,
        vec![ColliderDesc {
            layers,
            mask,
            ..ColliderDesc::new(cube_shape(0.5))
        }],
        Vec3::new(x, 1.5, 0.0),
    );
    desc.contact_events = true;
    world.add_body(&desc).unwrap()
}

#[test]
fn layers_that_do_not_collide_pass_through() {
    let mut world = layered_world();
    let floor = ground(&mut world);
    let rests = layered_cube(&mut world, 0.0, 0b1, u32::MAX);
    // Layer 1 whose mask leaves out layer 0 (the interaction groups).
    let masked = layered_cube(&mut world, 3.0, 0b10, !0b1);
    // Layer 2, which the matrix makes ignore layer 0 (the pair filter).
    let ignored = layered_cube(&mut world, 6.0, 0b100, u32::MAX);
    let events = log(&mut world, 60);
    assert!((world.body(rests).unwrap().position.y - 0.5).abs() < 0.02);
    for body in [masked, ignored] {
        let state = world.body(body).unwrap();
        assert!(state.position.y < -1.0, "{state:?}");
        assert!(events
            .iter()
            .all(|(_, e)| e.body_a != body && e.body_b != body));
    }
    let landed: Vec<ContactEvent> = events.iter().map(|(_, e)| *e).collect();
    assert_eq!(
        landed,
        vec![ContactEvent {
            body_a: floor.min(rests),
            body_b: floor.max(rests),
            phase: ContactPhase::Started,
        }]
    );
}

#[test]
fn layers_that_only_sense_report_entered_and_left_and_pass_through() {
    let mut world = layered_world();
    let floor = ground(&mut world);
    // Layer 3 senses layer 0: the cube falls through the ground and reports crossing it.
    let ghost = layered_cube(&mut world, 0.0, 0b1000, u32::MAX);
    // The same without asking for contact events: sensing pairs report all the same.
    let quiet = BodyDesc::with_colliders(
        BodyKind::Dynamic,
        vec![ColliderDesc {
            layers: 0b1000,
            ..ColliderDesc::new(cube_shape(0.5))
        }],
        Vec3::new(3.0, 1.5, 0.0),
    );
    let quiet = world.add_body(&quiet).unwrap();
    let events = log(&mut world, 60);
    for body in [ghost, quiet] {
        assert!(world.body(body).unwrap().position.y < -1.0);
        let phases: Vec<ContactPhase> = events
            .iter()
            .filter(|(_, e)| (e.body_a, e.body_b) == (floor.min(body), floor.max(body)))
            .map(|(_, e)| e.phase)
            .collect();
        assert_eq!(
            phases,
            vec![ContactPhase::Entered, ContactPhase::Left],
            "{events:?}"
        );
    }
    assert_eq!(events.len(), 4, "{events:?}");
}

#[test]
fn a_body_with_a_sensor_and_a_solid_collider_reports_both_kinds() {
    // A unit cube inside a ball of radius 1 that only senses (a sensor, or a solid ball on a
    // layer that senses the ground's), dropped on the ground: the ball enters the ground
    // first, then the cube lands; each kind is counted on its own.
    let ball = ColliderDesc::new(Shape::Sphere { radius: 1.0 });
    let sensor = ColliderDesc {
        sensor: true,
        ..ball.clone()
    };
    let sensing = ColliderDesc {
        layers: 0b1000,
        ..ball
    };
    sensor_and_solid(world(), sensor);
    sensor_and_solid(layered_world(), sensing);
}

fn sensor_and_solid(mut world: RapierBackend, halo: ColliderDesc) {
    let floor = ground(&mut world);
    let mut desc = BodyDesc::with_colliders(
        BodyKind::Dynamic,
        vec![ColliderDesc::new(cube_shape(0.5)), halo],
        Vec3::new(0.0, 2.0, 0.0),
    );
    desc.contact_events = true;
    let body = world.add_body(&desc).unwrap();
    let events = log(&mut world, 120);
    let pair = (floor.min(body), floor.max(body));
    assert!(events.iter().all(|(_, e)| (e.body_a, e.body_b) == pair));
    let phases: Vec<ContactPhase> = events.iter().map(|(_, e)| e.phase).collect();
    assert_eq!(
        phases,
        vec![ContactPhase::Entered, ContactPhase::Started],
        "{events:?}"
    );
    assert!(events[0].0 < events[1].0, "{events:?}");
    assert!((world.body(body).unwrap().position.y - 0.5).abs() < 0.02);
}

#[test]
fn a_fast_body_with_an_offset_collider_does_not_tunnel() {
    // A thin wall at x = 10 and a ball 1 m off the body origin crossing it at 600 m/s
    // (10 m per step): continuous collision detection stops it at the wall.
    let mut world = weightless();
    world
        .add_body(&BodyDesc::new(
            BodyKind::Static,
            Shape::Box {
                half_extents: Vec3::new(0.05, 5.0, 5.0),
            },
            Vec3::new(10.0, 0.0, 0.0),
        ))
        .unwrap();
    let mut desc = BodyDesc::with_colliders(
        BodyKind::Dynamic,
        vec![at(Shape::Sphere { radius: 0.2 }, Vec3::new(0.0, 1.0, 0.0))],
        Vec3::new(0.0, -1.0, 0.0),
    );
    desc.linear_velocity = Vec3::new(600.0, 0.0, 0.0);
    desc.ccd = true;
    let body = world.add_body(&desc).unwrap();
    run(&mut world, 3);
    let state = world.body(body).unwrap();
    assert!(state.position.x < 10.0, "{state:?}");
}

#[test]
fn bad_colliders_are_coded_errors() {
    let mut world = world();
    let base = BodyDesc::new(BodyKind::Dynamic, cube_shape(0.5), Vec3::ZERO);
    let mut empty = base.clone();
    empty.colliders.clear();
    let mut far = base.clone();
    far.colliders[0].position = Vec3::new(Real::NAN, 0.0, 0.0);
    let mut turned = base.clone();
    turned.colliders[0].rotation = Quat::from_xyzw(0.0, 0.0, 0.0, 2.0);
    let mut sticky = base.clone();
    sticky.colliders[0].material.friction = -1.0;
    // A dynamic body whose mass comes from its shapes needs a solid one.
    let mut hollow = base.clone();
    hollow.colliders[0].sensor = true;
    for desc in [empty, far, turned, sticky, hollow.clone()] {
        let error = world.add_body(&desc).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PHYS-0002", "{desc:?}");
    }
    // With the caller's mass it is fine.
    hollow.mass = Mass::Explicit(MassProperties {
        mass: 1.0,
        center_of_mass: Vec3::ZERO,
        principal_inertia: Vec3::ONE,
        inertia_frame: Quat::IDENTITY,
    });
    assert!(world.add_body(&hollow).is_ok());
}
