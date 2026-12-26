//! Bodies, shapes, materials, mass, forces, joints and events.

use crate::common::tol;
use atlas_jobs::JobSystem;
use atlas_math::{Quat, Real, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, BoxPart, ContactEvent, ContactImpulse, ContactPhase, JointDesc,
    JointId, JointKind, Mass, MassProperties, Motor, PhysicsBackend, Shape,
};

use crate::common::{angle_between, cube, ground, run, weightless, world};

#[test]
fn box_falls_and_rests_on_ground() {
    let mut world = world();
    ground(&mut world);
    let body = cube(&mut world, Vec3::new(0.0, 3.0, 0.0));
    run(&mut world, 30);
    let falling = world.body(body).unwrap();
    assert!(falling.position.y < 3.0 && falling.linear_velocity.y < -1.0);
    run(&mut world, 270);
    let rest = world.body(body).unwrap();
    assert!((rest.position.y - 0.5).abs() < 0.02, "{rest:?}");
    assert!(rest.linear_velocity.length() < 0.01, "{rest:?}");
    assert!(angle_between(rest.rotation, Quat::IDENTITY) < 0.01);
}

/// The highest centre height after the first contact with the ground.
fn bounce_apex(restitution: Real) -> Real {
    let mut world = world();
    ground(&mut world);
    let mut desc = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Sphere { radius: 0.5 },
        Vec3::new(0.0, 5.0, 0.0),
    );
    desc.colliders[0].material.restitution = restitution;
    let ball = world.add_body(&desc).unwrap();
    let mut touched = false;
    let mut apex: Real = 0.0;
    for _ in 0..240 {
        world.step().unwrap();
        let state = world.body(ball).unwrap();
        if state.linear_velocity.y > 0.0 {
            touched = true;
        }
        if touched {
            apex = apex.max(state.position.y);
        }
    }
    apex
}

#[test]
fn sphere_bounces_with_restitution() {
    // Rapier averages the two restitutions: the ground has 0, so 0.9 gives 0.45 and a bounce of
    // about 0.45^2 of the 4.5 m drop above the resting height.
    let bouncy = bounce_apex(0.9);
    let dead = bounce_apex(0.0);
    assert!(bouncy > 1.2 && bouncy < 5.0, "bouncy apex {bouncy}");
    assert!(dead < 0.6, "dead apex {dead}");
}

/// How far a capsule lying along the slope slides down in 2 s.
fn slide(friction: Real) -> Real {
    let mut world = world();
    let tilt = Quat::from_rotation_z(30.0_f64.to_radians() as Real);
    let normal = tilt * Vec3::Y;
    let downhill = -(tilt * Vec3::X);
    let mut slope = BodyDesc::new(
        BodyKind::Static,
        Shape::Box {
            half_extents: Vec3::new(50.0, 0.5, 5.0),
        },
        -normal * 0.5,
    );
    slope.rotation = tilt;
    slope.colliders[0].material.friction = friction;
    world.add_body(&slope).unwrap();
    let start = normal * 0.31;
    let mut capsule = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Capsule {
            half_height: 0.5,
            radius: 0.3,
        },
        start,
    );
    capsule.rotation = tilt * Quat::from_rotation_z(-std::f64::consts::FRAC_PI_2 as Real);
    capsule.colliders[0].material.friction = friction;
    let body = world.add_body(&capsule).unwrap();
    run(&mut world, 120);
    (world.body(body).unwrap().position - start).dot(downhill)
}

#[test]
fn capsule_slides_on_slope_with_friction() {
    let ice = slide(0.0);
    let some = slide(0.3);
    let grip = slide(1.0);
    // Without friction a = g sin 30 = 4.9 m/s2: about 9.8 m in 2 s.
    assert!(ice > 8.0 && ice < 11.0, "ice {ice}");
    // With 0.3: a = g (sin 30 - 0.3 cos 30), about 4.7 m.
    assert!(some > 2.5 && some < 7.0, "some {some}");
    // tan 30 = 0.58 < 1: it holds.
    assert!(grip.abs() < 0.1, "grip {grip}");
}

#[test]
fn compound_of_boxes_uses_caller_mass_properties() {
    let mut world = weightless();
    let shape = Shape::Boxes(vec![
        BoxPart {
            center: Vec3::ZERO,
            half_extents: Vec3::splat(0.5),
        },
        BoxPart {
            center: Vec3::new(1.0, 0.0, 0.0),
            half_extents: Vec3::splat(0.5),
        },
    ]);
    let mut desc = BodyDesc::new(BodyKind::Dynamic, shape, Vec3::ZERO);
    desc.mass = Mass::Explicit(MassProperties {
        mass: 10.0,
        center_of_mass: Vec3::new(0.5, 0.0, 0.0),
        principal_inertia: Vec3::new(1.0, 2.0, 3.0),
        inertia_frame: Quat::IDENTITY,
    });
    let body = world.add_body(&desc).unwrap();
    // At the centre of mass: only translation, v = J / m.
    world
        .apply_impulse_at_point(body, Vec3::new(0.0, 10.0, 0.0), Vec3::new(0.5, 0.0, 0.0))
        .unwrap();
    let state = world.body(body).unwrap();
    assert!((state.linear_velocity - Vec3::new(0.0, 1.0, 0.0)).length() < tol(1e-9));
    assert!(state.angular_velocity.length() < tol(1e-9));
    // At the body origin, 0.5 m from the centre of mass: w = I^-1 (r x J) = (0, 0, -5 / 3).
    world.set_velocity(body, Vec3::ZERO, Vec3::ZERO).unwrap();
    world
        .apply_impulse_at_point(body, Vec3::new(0.0, 10.0, 0.0), Vec3::ZERO)
        .unwrap();
    let state = world.body(body).unwrap();
    assert!((state.angular_velocity - Vec3::new(0.0, 0.0, -5.0 / 3.0)).length() < tol(1e-9));
    // Density would give 2000 kg; the caller's 10 kg win.
    assert!((state.linear_velocity.y - 1.0).abs() < tol(1e-9));
}

fn hinge(multibody: bool) -> (RapierBackend, JointId, BodyId) {
    let mut world = weightless();
    let anchor = world
        .add_body(&BodyDesc::new(
            BodyKind::Static,
            Shape::Sphere { radius: 0.1 },
            Vec3::ZERO,
        ))
        .unwrap();
    let arm = world
        .add_body(&BodyDesc::new(
            BodyKind::Dynamic,
            Shape::Box {
                half_extents: Vec3::new(0.5, 0.1, 0.1),
            },
            Vec3::new(1.0, 0.0, 0.0),
        ))
        .unwrap();
    let motor = Motor {
        target_position: 1.0,
        target_velocity: 0.0,
        stiffness: 100.0,
        damping: 20.0,
        max_force: 1.0e6,
    };
    let joint = world
        .add_joint(&JointDesc {
            body_a: anchor,
            body_b: arm,
            anchor_a: Vec3::ZERO,
            anchor_b: Vec3::new(-1.0, 0.0, 0.0),
            rotation: Quat::IDENTITY,
            contacts: true,
            kind: JointKind::Revolute {
                axis: Vec3::Z,
                limits: None,
                motor: Some(motor),
            },
            multibody,
        })
        .unwrap();
    (world, joint, arm)
}

#[test]
fn joint_motor_reaches_target() {
    for multibody in [false, true] {
        let (mut world, joint, arm) = hinge(multibody);
        run(&mut world, 180);
        let rotation = world.body(arm).unwrap().rotation;
        let error = angle_between(rotation, Quat::from_rotation_z(1.0));
        assert!(error < 0.02, "multibody {multibody}: error {error}");
        // A new target is reached too.
        world
            .set_joint_motor(
                joint,
                Motor {
                    target_position: -0.5,
                    target_velocity: 0.0,
                    stiffness: 100.0,
                    damping: 20.0,
                    max_force: 1.0e6,
                },
            )
            .unwrap();
        run(&mut world, 180);
        let rotation = world.body(arm).unwrap().rotation;
        let error = angle_between(rotation, Quat::from_rotation_z(-0.5));
        assert!(error < 0.02, "multibody {multibody}: second error {error}");
    }
}

#[test]
fn impulse_at_point_spins_body() {
    let mut world = weightless();
    let ball = world
        .add_body(&BodyDesc::new(
            BodyKind::Dynamic,
            Shape::Sphere { radius: 1.0 },
            Vec3::ZERO,
        ))
        .unwrap();
    world.apply_impulse(ball, Vec3::new(0.0, 0.0, 1.0)).unwrap();
    assert!(world.body(ball).unwrap().angular_velocity.length() < tol(1e-12));
    world.set_velocity(ball, Vec3::ZERO, Vec3::ZERO).unwrap();
    world
        .apply_impulse_at_point(ball, Vec3::new(0.0, 0.0, 1.0), Vec3::new(1.0, 0.0, 0.0))
        .unwrap();
    let state = world.body(ball).unwrap();
    // r x J = (1, 0, 0) x (0, 0, 1) = (0, -1, 0); I = 2/5 m r^2 with m = 4/3 pi 1000.
    let mass = 4.0 / 3.0 * std::f64::consts::PI as Real * 1000.0;
    let inertia = 0.4 * mass;
    assert!((state.angular_velocity.y + 1.0 / inertia).abs() < tol(1e-9) / inertia);
    assert!(
        state.angular_velocity.x.abs() < tol(1e-15) && state.angular_velocity.z.abs() < tol(1e-15)
    );
    assert!((state.linear_velocity.z - 1.0 / mass).abs() < tol(1e-12));
    run(&mut world, 10);
    let turned = world.body(ball).unwrap().rotation;
    // Turned about -y. (The angle itself, about 1e-4 rad, reads as 0 in f32, where the cosine
    // of half of it rounds to 1.)
    assert!(turned.y < 0.0, "{turned:?}");
}

/// In which order the scene of [`drop_box`] is made.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Order {
    /// Ground, then box: the ground has the lower id and the lower collider slot.
    GroundFirst,
    /// Box, then ground: the box has the lower id and the lower collider slot.
    BoxFirst,
    /// A body, the ground, the body removed, then the box in the freed slots: the ground has
    /// the lower id (an older generation) but the box the lower collider slot, so Rapier's pair
    /// is reversed.
    Reused,
}

/// Drops a 1000 kg box 2 m onto the ground; returns the floor, the box, the first event with
/// its tick, the last event and the number of events more than 15 ticks after the landing.
fn drop_box(
    order: Order,
    threshold: Real,
) -> (
    BodyId,
    BodyId,
    Option<(u32, ContactImpulse)>,
    Option<ContactImpulse>,
    usize,
) {
    let mut world = world();
    let mut desc = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Box {
            half_extents: Vec3::splat(0.5),
        },
        Vec3::new(0.0, 2.5, 0.0),
    );
    desc.impulse_events = Some(threshold);
    let (floor, dropped) = match order {
        Order::GroundFirst => {
            let floor = ground(&mut world);
            (floor, world.add_body(&desc).unwrap())
        }
        Order::BoxFirst => {
            let dropped = world.add_body(&desc).unwrap();
            (ground(&mut world), dropped)
        }
        Order::Reused => {
            let gone = cube(&mut world, Vec3::new(-9.0, 9.0, 0.0));
            let floor = ground(&mut world);
            world.remove_body(gone).unwrap();
            (floor, world.add_body(&desc).unwrap())
        }
    };
    let quiet = cube(&mut world, Vec3::new(5.0, 2.5, 0.0));
    let (mut first, mut last, mut late) = (None, None, 0);
    for tick in 0..180 {
        world.step().unwrap();
        for event in world.contact_impulses() {
            assert!(event.body_a < event.body_b);
            assert!(event.body_a != quiet && event.body_b != quiet);
            let (landed, _) = *first.get_or_insert((tick, *event));
            last = Some(*event);
            if tick > landed + 15 {
                late += 1;
            }
        }
    }
    (floor, dropped, first, last, late)
}

#[test]
fn contact_impulse_event_is_reported() {
    let mass = 1000.0;
    let weight = mass * 9.81 / 60.0;
    for order in [Order::GroundFirst, Order::BoxFirst, Order::Reused] {
        let (floor, dropped, first, last, late) = drop_box(order, 100.0);
        // Below the weight, the resting box keeps reporting until it sleeps.
        assert!(late > 0, "{order:?}");
        let ((tick, first), last) = (first.unwrap(), last.unwrap());
        // A 2 m fall takes about 0.64 s (38 ticks) and lands at 6.3 m/s.
        assert!((30..50).contains(&tick), "{order:?}: tick {tick}");
        // Body A is the lower id; the direction points from A to B.
        let (a, b, up) = if floor < dropped {
            (floor, dropped, 1.0)
        } else {
            (dropped, floor, -1.0)
        };
        assert_eq!(order == Order::BoxFirst, up < 0.0, "{order:?}");
        assert_eq!((first.body_a, first.body_b), (a, b), "{order:?}");
        assert!(first.direction.y * up > 0.9, "{order:?}: {first:?}");
        // The landing stops at most the box's momentum (with a margin for the contact settling).
        assert!(
            first.impulse > 100.0 && first.impulse < 1.5 * mass * 6.3,
            "{first:?}"
        );
        // At rest the floor carries the weight: m g dt per step.
        assert!((last.impulse - weight).abs() < 0.05 * weight, "{last:?}");
        assert!(last.direction.y * up > 0.99, "{order:?}: {last:?}");
    }
    // Above the weight, the threshold lets the landing through and keeps the resting box quiet.
    let (_, _, first, _, late) = drop_box(Order::GroundFirst, 2.0 * weight);
    assert!(first.is_some());
    assert_eq!(late, 0);
}

#[test]
fn force_acts_for_one_step() {
    let mut world = weightless();
    let body = cube(&mut world, Vec3::ZERO);
    // 1000 kg, 60 000 N for 1/60 s: 1 m/s.
    world
        .apply_force(body, Vec3::new(60_000.0, 0.0, 0.0))
        .unwrap();
    world.step().unwrap();
    let after = world.body(body).unwrap().linear_velocity;
    assert!((after - Vec3::X).length() < tol(1e-9), "{after}");
    world.step().unwrap();
    let later = world.body(body).unwrap().linear_velocity;
    assert!(
        (later - Vec3::X).length() < tol(1e-9),
        "the force lasted one step: {later}"
    );
    assert!(world.apply_force(body, Vec3::NAN).is_err());
}

#[test]
fn kinematic_body_follows_its_target() {
    let mut world = weightless();
    let mover = world
        .add_body(&BodyDesc::new(
            BodyKind::Kinematic,
            Shape::Box {
                half_extents: Vec3::splat(0.5),
            },
            Vec3::ZERO,
        ))
        .unwrap();
    let turn = Quat::from_rotation_y(0.5);
    world
        .set_kinematic_target(mover, Vec3::new(1.0, 2.0, 3.0), turn)
        .unwrap();
    world.step().unwrap();
    let state = world.body(mover).unwrap();
    assert!(
        (state.position - Vec3::new(1.0, 2.0, 3.0)).length() < tol(1e-9),
        "{state:?}"
    );
    assert!(angle_between(state.rotation, turn) < tol(1e-6));
    let stretched = Quat::from_xyzw(0.0, 0.0, 0.0, 2.0);
    assert!(world
        .set_kinematic_target(mover, Vec3::ZERO, stretched)
        .is_err());
    let free = cube(&mut world, Vec3::new(5.0, 0.0, 0.0));
    let error = world
        .set_kinematic_target(free, Vec3::ZERO, Quat::IDENTITY)
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PHYS-0002");
}

#[test]
fn bad_descriptions_are_coded_errors() {
    let mut world = world();
    let bad = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Sphere { radius: -1.0 },
        Vec3::ZERO,
    );
    let error = world.add_body(&bad).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PHYS-0002");
    let empty = BodyDesc::new(BodyKind::Dynamic, Shape::Boxes(vec![]), Vec3::ZERO);
    assert_eq!(
        world.add_body(&empty).unwrap_err().code().to_string(),
        "ATL-PHYS-0002"
    );
    let body = cube(&mut world, Vec3::ZERO);
    world.remove_body(body).unwrap();
    assert_eq!(
        world.body(body).unwrap_err().code().to_string(),
        "ATL-PHYS-0001"
    );
    assert_eq!(
        world
            .apply_impulse(body, Vec3::X)
            .unwrap_err()
            .code()
            .to_string(),
        "ATL-PHYS-0001"
    );
}

/// The bodies of the contact scene.
struct ContactScene {
    /// Made first, so its id is below the ground's.
    right: BodyId,
    ground: BodyId,
    left: BodyId,
    /// Never asks for contact events.
    quiet: BodyId,
}

/// A ground and three unit cubes dropped 1 m on it; `right` and `left` ask for contact
/// events when `events` is set (`left` asks for impulse events too).
fn contact_scene(world: &mut dyn PhysicsBackend, events: bool) -> ContactScene {
    let drop = |x: Real, listen: bool| {
        let mut desc = BodyDesc::new(
            BodyKind::Dynamic,
            Shape::Box {
                half_extents: Vec3::splat(0.5),
            },
            Vec3::new(x, 1.5, 0.0),
        );
        desc.contact_events = listen;
        desc
    };
    let right = world.add_body(&drop(3.0, events)).unwrap();
    let ground = ground(world);
    let mut left = drop(0.0, events);
    if events {
        left.impulse_events = Some(0.0);
    }
    let left = world.add_body(&left).unwrap();
    let quiet = world.add_body(&drop(6.0, false)).unwrap();
    ContactScene {
        right,
        ground,
        left,
        quiet,
    }
}

/// The inputs of a tick: `left` jumps at tick 60 (and lands again about 50 ticks later),
/// `right` is removed at tick 90.
fn contact_inputs(world: &mut dyn PhysicsBackend, scene: &ContactScene, tick: u64) {
    if tick == 60 {
        world
            .set_velocity(scene.left, Vec3::new(0.0, 4.0, 0.0), Vec3::ZERO)
            .unwrap();
    }
    if tick == 90 {
        world.remove_body(scene.right).unwrap();
    }
}

/// Runs the scene's ticks `from..to` and logs every contact event with its tick.
fn contact_log(
    world: &mut dyn PhysicsBackend,
    scene: &ContactScene,
    from: u64,
    to: u64,
) -> Vec<(u64, ContactEvent)> {
    let mut log = Vec::new();
    for tick in from..to {
        contact_inputs(world, scene, tick);
        world.step().unwrap();
        log.extend(world.contact_events().iter().map(|event| (tick, *event)));
    }
    log
}

/// The phases a pair reported, with their ticks.
fn phases(log: &[(u64, ContactEvent)], a: BodyId, b: BodyId) -> Vec<(u64, ContactPhase)> {
    log.iter()
        .filter(|(_, e)| (e.body_a, e.body_b) == (a, b))
        .map(|(tick, e)| (*tick, e.phase))
        .collect()
}

#[test]
fn contact_started_and_stopped_are_reported_once_in_pair_order() {
    let mut world = world();
    let scene = contact_scene(&mut world, true);
    let mut log = Vec::new();
    let mut landing_impulses = 0;
    for tick in 0..150 {
        contact_inputs(&mut world, &scene, tick);
        world.step().unwrap();
        let events = world.contact_events();
        // Sorted by pair (lower id first), each pair at most once per step.
        for pair in events.windows(2) {
            assert!(
                (pair[0].body_a, pair[0].body_b) < (pair[1].body_a, pair[1].body_b),
                "tick {tick}: {events:?}"
            );
        }
        for event in events {
            assert!(event.body_a < event.body_b, "{event:?}");
            assert!(event.body_a != scene.quiet && event.body_b != scene.quiet);
        }
        if events.iter().any(|e| e.phase == ContactPhase::Started) {
            landing_impulses += world.contact_impulses().len();
        }
        log.extend(events.iter().map(|event| (tick, *event)));
    }
    let left = phases(&log, scene.ground, scene.left);
    let right = phases(&log, scene.right, scene.ground);
    // Both cubes land on the same step: one list, the lower pair first.
    let landed = left[0].0;
    assert!((20..40).contains(&landed), "{log:?}");
    let first: Vec<ContactEvent> = log
        .iter()
        .filter(|(tick, _)| *tick == landed)
        .map(|(_, e)| *e)
        .collect();
    assert_eq!(
        first,
        vec![
            ContactEvent {
                body_a: scene.right,
                body_b: scene.ground,
                phase: ContactPhase::Started,
            },
            ContactEvent {
                body_a: scene.ground,
                body_b: scene.left,
                phase: ContactPhase::Started,
            },
        ]
    );
    // `left` jumps at 60 and lands again. A step finds its contacts from the poses it starts
    // with, so the contact ends in the step after the one that lifted the cube.
    assert_eq!(left.len(), 3, "{left:?}");
    assert_eq!(
        &left[..2],
        &[(landed, ContactPhase::Started), (61, ContactPhase::Stopped)]
    );
    assert_eq!(left[2].1, ContactPhase::Started);
    assert!((100..125).contains(&left[2].0), "{left:?}");
    // A removed body stops its contacts on the next step, naming the removed body.
    assert_eq!(
        right,
        vec![(landed, ContactPhase::Started), (90, ContactPhase::Stopped)]
    );
    // Impulse events still come with contact events on the same body.
    assert!(landing_impulses > 0);
    // The same events on every run and pool size.
    for threads in [1, 4] {
        let jobs = JobSystem::new(threads).unwrap();
        let mut logs = vec![Vec::new(); 4];
        jobs.parallel_for_each_mut(&mut logs, |out| {
            let mut world = crate::common::world();
            let scene = contact_scene(&mut world, true);
            *out = contact_log(&mut world, &scene, 0, 150);
        });
        assert!(logs.iter().all(|l| *l == log), "{threads} threads");
    }
}

#[test]
fn a_body_without_contact_events_reports_none() {
    let mut world = world();
    let scene = contact_scene(&mut world, false);
    assert_eq!(contact_log(&mut world, &scene, 0, 150), vec![]);
    // The cubes did land: the contacts exist, only the events are off.
    assert!(world.body(scene.left).unwrap().position.y < 1.0);
}

#[test]
fn contact_events_after_restore_match_the_first_run() {
    let mut world = world();
    let scene = contact_scene(&mut world, true);
    contact_log(&mut world, &scene, 0, 40);
    let saved = world.save_state().unwrap();
    let first = contact_log(&mut world, &scene, 40, 150);
    assert_eq!(first.len(), 3, "{first:?}");
    world.restore_state(&saved).unwrap();
    assert!(world.contact_events().is_empty());
    let again = contact_log(&mut world, &scene, 40, 150);
    assert_eq!(again, first);
    // A restore right after a step with events empties the list; one before the step that
    // reports a removal brings the body back and nothing names it as gone.
    let mut world = crate::common::world();
    let scene = contact_scene(&mut world, true);
    contact_log(&mut world, &scene, 0, 90);
    let saved = world.save_state().unwrap();
    assert_eq!(contact_log(&mut world, &scene, 90, 91).len(), 1);
    world.restore_state(&saved).unwrap();
    assert!(world.contact_events().is_empty());
    world.remove_body(scene.right).unwrap();
    world.restore_state(&saved).unwrap();
    world.step().unwrap();
    assert!(
        world.contact_events().is_empty(),
        "{:?}",
        world.contact_events()
    );
}

#[test]
fn contact_events_name_the_lower_body_first() {
    // The ground gets the lower id (an older generation) but the cube the lower collider slot,
    // so Rapier names the pair the other way round (as `Order::Reused` above).
    let mut world = world();
    let gone = cube(&mut world, Vec3::new(-9.0, 9.0, 0.0));
    let floor = ground(&mut world);
    world.remove_body(gone).unwrap();
    let mut desc = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Box {
            half_extents: Vec3::splat(0.5),
        },
        Vec3::new(0.0, 1.5, 0.0),
    );
    desc.contact_events = true;
    let dropped = world.add_body(&desc).unwrap();
    assert!(floor < dropped);
    let mut events = Vec::new();
    for _ in 0..40 {
        world.step().unwrap();
        events.extend_from_slice(world.contact_events());
    }
    assert_eq!(
        events,
        vec![ContactEvent {
            body_a: floor,
            body_b: dropped,
            phase: ContactPhase::Started,
        }]
    );
}

#[test]
fn contact_events_do_not_change_the_hash() {
    let mut listening = world();
    let mut deaf = crate::common::world();
    let a = contact_scene(&mut listening, true);
    let b = contact_scene(&mut deaf, false);
    assert_eq!(listening.state_hash(), deaf.state_hash());
    let mut events = 0;
    for tick in 0..150 {
        contact_inputs(&mut listening, &a, tick);
        contact_inputs(&mut deaf, &b, tick);
        listening.step().unwrap();
        deaf.step().unwrap();
        events += listening.contact_events().len();
        assert_eq!(listening.state_hash(), deaf.state_hash(), "tick {tick}");
    }
    assert_eq!(events, 5);
}
