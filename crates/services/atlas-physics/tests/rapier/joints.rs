//! Joints of the trait (PH-12): the rope and the spring, the rest rotation, jointed bodies that
//! pass through each other, and the removal of one joint; what a joint
//! carries, and the joints that break of it (PH-13).

use std::collections::BTreeMap;

use atlas_math::{Quat, Real, Vec3};
use atlas_physics::errors::{UNKNOWN_BODY, UNKNOWN_JOINT};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{
    break_joints, BodyDesc, BodyId, BodyKind, JointDesc, JointId, JointKind, Motor, PhysicsBackend,
    PhysicsSettings, Shape,
};

use crate::common::{angle_between, real, run, weightless, world};

/// A body whose collider is a ball of 1 kg.
fn ball(world: &mut dyn PhysicsBackend, kind: BodyKind, position: Vec3) -> BodyId {
    let mut desc = BodyDesc::new(kind, Shape::Sphere { radius: 0.1 }, position);
    if kind == BodyKind::Dynamic {
        desc.mass = atlas_physics::Mass::Total(1.0);
        desc.linear_damping = 1.0;
    }
    world.add_body(&desc).unwrap()
}

#[test]
fn a_distance_joint_holds_its_length_and_lets_nearer() {
    let mut world = world();
    let hook = ball(&mut world, BodyKind::Static, Vec3::ZERO);
    let far = ball(&mut world, BodyKind::Dynamic, Vec3::new(0.5, -0.5, 0.0));
    let rope = JointDesc::new(hook, far, JointKind::Distance { length: 2.0 });
    world.add_joint(&rope).unwrap();
    // Nearer than its length it falls free, then it hangs at the length.
    run(&mut world, 10);
    let falling = world.body(far).unwrap();
    assert!(falling.linear_velocity.y < -1.0, "{falling:?}");
    run(&mut world, 900);
    let hangs = world.body(far).unwrap().position;
    assert!((hangs.length() - 2.0).abs() < 0.01, "{hangs:?}");
    assert!(hangs.y < -1.99, "{hangs:?}");
}

#[test]
fn a_spring_joint_hangs_where_its_pull_is_the_weight() {
    for mass in [1.0, 5.0] {
        let mut world = world();
        let hook = ball(&mut world, BodyKind::Static, Vec3::ZERO);
        let place = Vec3::new(0.0, -1.0, 0.0);
        let mut desc = BodyDesc::new(BodyKind::Dynamic, Shape::Sphere { radius: 0.1 }, place);
        desc.mass = atlas_physics::Mass::Total(mass);
        let weight = world.add_body(&desc).unwrap();
        let kind = JointKind::Spring {
            length: 1.0,
            stiffness: 50.0,
            damping: 5.0,
        };
        world
            .add_joint(&JointDesc::new(hook, weight, kind))
            .unwrap();
        run(&mut world, 1200);
        // Per kilogram: 9.81 / 50 below its length, whatever it weighs.
        let sag = -world.body(weight).unwrap().position.y - 1.0;
        assert!((sag - real(0.1962)).abs() < 0.01, "{mass} kg: {sag}");
    }
}

#[test]
fn a_fixed_joint_keeps_the_rest_rotation_and_the_anchors() {
    let turn = Quat::from_rotation_y(1.0) * Quat::from_rotation_x(0.5);
    for rotation in [Quat::IDENTITY, turn] {
        let mut world = weightless();
        let a = ball(&mut world, BodyKind::Static, Vec3::ZERO);
        let mut desc = BodyDesc::new(
            BodyKind::Dynamic,
            Shape::Box {
                half_extents: Vec3::splat(0.2),
            },
            Vec3::new(1.0, 0.0, 0.0) - rotation * Vec3::new(0.0, 0.5, 0.0),
        );
        desc.rotation = rotation;
        let b = world.add_body(&desc).unwrap();
        let mut joint = JointDesc::new(a, b, JointKind::Fixed);
        joint.anchor_a = Vec3::new(1.0, 0.0, 0.0);
        joint.anchor_b = Vec3::new(0.0, 0.5, 0.0);
        joint.rotation = rotation;
        world.add_joint(&joint).unwrap();
        run(&mut world, 60);
        let state = world.body(b).unwrap();
        // It was made at rest, so it stays.
        assert!(
            (state.position - desc.position).length() < 1e-3,
            "{state:?}"
        );
        assert!(angle_between(state.rotation, rotation) < 1e-3, "{state:?}");
        world.apply_impulse(b, Vec3::new(3.0, 2.0, 1.0)).unwrap();
        run(&mut world, 120);
        let state = world.body(b).unwrap();
        assert!(
            (state.position - desc.position).length() < 0.01,
            "{state:?}"
        );
        assert!(angle_between(state.rotation, rotation) < 0.01, "{state:?}");
    }
}

#[test]
fn a_hinge_with_a_rest_rotation_measures_its_angle_from_it() {
    let mut world = weightless();
    let a = ball(&mut world, BodyKind::Static, Vec3::ZERO);
    let rest = Quat::from_rotation_x(real(std::f64::consts::FRAC_PI_2));
    let mut desc = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Box {
            half_extents: Vec3::new(0.5, 0.1, 0.1),
        },
        Vec3::ZERO,
    );
    desc.rotation = rest;
    let b = world.add_body(&desc).unwrap();
    // The hinge turns about z of `a`, which is y of `b` at rest.
    let mut joint = JointDesc::new(
        a,
        b,
        JointKind::Revolute {
            axis: rest.inverse() * Vec3::Z,
            limits: Some([0.0, 0.5]),
            motor: None,
        },
    );
    joint.rotation = rest;
    joint.contacts = false;
    world.add_joint(&joint).unwrap();
    for (spin, stop) in [(2.0, 0.5), (-2.0, 0.0)] {
        world.set_velocity(b, Vec3::ZERO, Vec3::Z * spin).unwrap();
        run(&mut world, 120);
        let turned = world.body(b).unwrap().rotation;
        let error = angle_between(turned, Quat::from_rotation_z(stop) * rest);
        assert!(error < 0.02, "spin {spin}: {error}");
    }
}

#[test]
fn jointed_bodies_pass_through_each_other_when_asked() {
    let pushed = |contacts: bool| -> Real {
        let mut world = weightless();
        let a = ball(&mut world, BodyKind::Static, Vec3::ZERO);
        let b = ball(&mut world, BodyKind::Dynamic, Vec3::new(0.05, 0.0, 0.0));
        let mut joint = JointDesc::new(a, b, JointKind::Distance { length: 1.0 });
        joint.contacts = contacts;
        world.add_joint(&joint).unwrap();
        run(&mut world, 60);
        world.body(b).unwrap().position.x
    };
    assert!(pushed(true) > 0.1);
    assert!((pushed(false) - 0.05).abs() < 1e-6);
}

#[test]
fn a_removed_joint_holds_no_more_and_is_unknown() {
    let mut world = world();
    let hook = ball(&mut world, BodyKind::Static, Vec3::ZERO);
    let a = ball(&mut world, BodyKind::Dynamic, Vec3::new(0.0, -1.0, 0.0));
    for multibody in [false, true] {
        let mut desc = JointDesc::new(hook, a, JointKind::Spherical);
        desc.anchor_a = Vec3::new(0.0, -1.0, 0.0);
        desc.multibody = multibody;
        let joint = world.add_joint(&desc).unwrap();
        assert_eq!(world.joint_bodies(joint).unwrap(), (hook, a));
        run(&mut world, 60);
        assert!((world.body(a).unwrap().position.y + 1.0).abs() < 0.01);
        world.remove_joint(joint).unwrap();
        for error in [
            world.remove_joint(joint).unwrap_err(),
            world.joint_bodies(joint).unwrap_err(),
        ] {
            assert_eq!(error.code(), UNKNOWN_JOINT.code, "{error}");
        }
        run(&mut world, 30);
        assert!(world.body(a).unwrap().position.y < -1.5, "it falls");
        world
            .set_pose(
                a,
                Vec3::new(0.0, -1.0, 0.0),
                Quat::IDENTITY,
                atlas_physics::TeleportVelocity::Clear,
            )
            .unwrap();
    }
    // A removed body takes its joints with it.
    let joint = world
        .add_joint(&JointDesc::new(
            hook,
            a,
            JointKind::Distance { length: 2.0 },
        ))
        .unwrap();
    world.remove_body(hook).unwrap();
    assert_eq!(
        world.joint_bodies(joint).unwrap_err().code(),
        UNKNOWN_JOINT.code
    );
    let gone = JointDesc::new(hook, a, JointKind::Fixed);
    assert_eq!(
        world.add_joint(&gone).unwrap_err().code(),
        UNKNOWN_BODY.code
    );
}

#[test]
fn a_bad_length_spring_or_rest_rotation_is_refused() {
    let mut world = weightless();
    let a = ball(&mut world, BodyKind::Static, Vec3::ZERO);
    let b = ball(&mut world, BodyKind::Dynamic, Vec3::X);
    let spring = |length, stiffness, damping| JointKind::Spring {
        length,
        stiffness,
        damping,
    };
    let mut bad = vec![
        JointDesc::new(a, b, JointKind::Distance { length: -1.0 }),
        JointDesc::new(a, b, JointKind::Distance { length: Real::NAN }),
        JointDesc::new(a, b, spring(-1.0, 1.0, 1.0)),
        JointDesc::new(a, b, spring(1.0, -1.0, 1.0)),
        JointDesc::new(a, b, spring(1.0, 1.0, Real::INFINITY)),
        JointDesc::new(a, b, JointKind::Fixed),
    ];
    bad[5].rotation = Quat::from_xyzw(0.0, 0.0, 0.0, 2.0);
    for desc in bad {
        let error = world.add_joint(&desc).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PHYS-0002", "{desc:?}");
    }
}

/// The force on every joint in the last step (N).
fn forces(world: &RapierBackend, dt: Real) -> BTreeMap<JointId, Real> {
    let impulses = world.joint_impulses();
    impulses.iter().map(|i| (i.joint, i.impulse / dt)).collect()
}

#[test]
fn the_impulse_of_a_joint_is_the_load_it_carries() {
    let kinds = [
        JointKind::Fixed,
        JointKind::Spherical,
        JointKind::Revolute {
            axis: Vec3::Z,
            limits: None,
            motor: None,
        },
        // On its limit, along the axis that is free within it.
        JointKind::Prismatic {
            axis: Vec3::Y,
            limits: Some([0.0, 1.0]),
            motor: None,
        },
        JointKind::Distance { length: 1.0 },
        JointKind::Spring {
            length: 1.0,
            stiffness: 400.0,
            damping: 30.0,
        },
    ];
    for kind in kinds {
        for substeps in [4, 10] {
            let mut settings = PhysicsSettings::default();
            settings.solver.substeps = substeps;
            let dt = settings.dt;
            let mut world = RapierBackend::new(settings).unwrap();
            let hook = ball(&mut world, BodyKind::Static, Vec3::ZERO);
            let drop = Vec3::new(0.0, -1.0, 0.0);
            let mut desc = BodyDesc::new(BodyKind::Dynamic, Shape::Sphere { radius: 0.1 }, drop);
            desc.mass = atlas_physics::Mass::Total(10.0);
            desc.can_sleep = false;
            let load = world.add_body(&desc).unwrap();
            let mut joint = JointDesc::new(hook, load, kind);
            if !matches!(kind, JointKind::Distance { .. } | JointKind::Spring { .. }) {
                joint.anchor_a = drop;
            }
            let joint = world.add_joint(&joint).unwrap();
            run(&mut world, 300);
            let force = forces(&world, dt)[&joint];
            assert!(
                (force - 98.1).abs() < 1.0,
                "{kind:?}, {substeps} substeps: {force} N"
            );
        }
    }
}

/// The force on a ball of 2 kg at the end of `kind`, below its hook, given the speed `blow` just
/// before the step, held
/// `arm` from its middle.
fn struck(kind: JointKind, arm: Vec3, blow: Vec3) -> Real {
    let mut world = weightless();
    let dt = PhysicsSettings::default().dt;
    let hook = ball(&mut world, BodyKind::Static, Vec3::ZERO);
    let mut desc = BodyDesc::new(
        BodyKind::Dynamic,
        Shape::Sphere { radius: 0.5 },
        Vec3::new(0.0, -1.0, 0.0),
    );
    desc.mass = atlas_physics::Mass::Total(2.0);
    let load = world.add_body(&desc).unwrap();
    let mut joint = JointDesc::new(hook, load, kind);
    if !matches!(kind, JointKind::Distance { .. }) {
        joint.anchor_a = Vec3::new(0.0, -1.0, 0.0) + arm;
    }
    joint.anchor_b = arm;
    joint.contacts = false;
    let joint = world.add_joint(&joint).unwrap();
    run(&mut world, 2);
    assert!(forces(&world, dt)[&joint] < 1e-6, "{kind:?} at rest");
    world.apply_impulse(load, blow).unwrap();
    run(&mut world, 1);
    let force = forces(&world, dt)[&joint];
    run(&mut world, 1);
    let after = forces(&world, dt)[&joint];
    // One held away from its middle turns on, and its joint carries that.
    let still = arm == Vec3::ZERO;
    assert!(
        !still || after < force.max(1.0) * 0.2,
        "{kind:?}: {after} N after it"
    );
    force * dt
}

#[test]
fn a_blow_between_two_steps_is_the_impulse_the_joint_took_up() {
    let slider = JointKind::Prismatic {
        axis: Vec3::X,
        limits: Some([0.0, 5.0]),
        motor: None,
    };
    let rope = JointKind::Distance { length: 1.0 };
    let near = |got: Real, want: Real| assert!((got - want).abs() < 0.02, "{got} N s, not {want}");
    let none = Vec3::ZERO;
    let down = Vec3::new(0.0, -6.0, 0.0);
    // A ball held at its middle takes the whole blow, whatever its direction.
    near(struck(JointKind::Spherical, none, down), 6.0);
    near(
        struck(JointKind::Fixed, none, Vec3::new(3.0, 4.0, 0.0)),
        5.0,
    );
    // Held a metre from its middle it turns: the share of 1/m to 1/m + r2/I, with I 0.2 kg m2.
    near(
        struck(JointKind::Spherical, Vec3::X, down),
        6.0 * 0.5 / (0.5 + 1.0 / 0.2),
    );
    // A slider holds across its axis, and along it only at its limit.
    near(struck(slider, none, Vec3::new(3.0, -4.0, 0.0)), 4.0);
    near(struck(slider, none, Vec3::new(-3.0, 0.0, 0.0)), 3.0);
    // A rope holds when it is taut, against what stretches it.
    near(struck(rope, none, down), 6.0);
    near(struck(rope, none, -down), 0.0);
    near(
        struck(
            JointKind::Distance { length: 1.5 },
            none,
            Vec3::new(0.0, -1.0, 0.0),
        ),
        0.0,
    );
}

#[test]
fn a_motor_pulls_with_the_force_it_reports() {
    let mut world = weightless();
    let dt = PhysicsSettings::default().dt;
    let rail = ball(&mut world, BodyKind::Static, Vec3::ZERO);
    let cart = ball(&mut world, BodyKind::Dynamic, Vec3::ZERO);
    let kind = JointKind::Prismatic {
        axis: Vec3::X,
        limits: None,
        motor: Some(Motor {
            target_position: 0.0,
            target_velocity: 100.0,
            stiffness: 0.0,
            damping: 1000.0,
            max_force: 5.0,
        }),
    };
    let mut joint = JointDesc::new(rail, cart, kind);
    joint.contacts = false;
    let joint = world.add_joint(&joint).unwrap();
    run(&mut world, 10);
    let force = forces(&world, dt)[&joint];
    assert!((force - 5.0).abs() < 0.1, "{force} N");
}

#[test]
fn a_spring_or_a_motor_without_gains_does_not_pull() {
    let motor = Motor {
        target_position: 3.0,
        target_velocity: 5.0,
        stiffness: 0.0,
        damping: 0.0,
        max_force: 1e6,
    };
    let kinds = [
        JointKind::Spring {
            length: 1.0,
            stiffness: 0.0,
            damping: 0.0,
        },
        JointKind::Prismatic {
            axis: Vec3::Y,
            limits: None,
            motor: Some(motor),
        },
    ];
    for kind in kinds {
        let mut world = world();
        let hook = ball(&mut world, BodyKind::Static, Vec3::ZERO);
        let load = ball(&mut world, BodyKind::Dynamic, Vec3::new(0.0, -1.0, 0.0));
        let free = ball(&mut world, BodyKind::Dynamic, Vec3::new(5.0, -1.0, 0.0));
        world.add_joint(&JointDesc::new(hook, load, kind)).unwrap();
        run(&mut world, 60);
        let fell = |body| world.body(body).unwrap().position.y;
        assert!((fell(load) - fell(free)).abs() < 1e-3, "{kind:?}");
    }
}

#[test]
fn only_a_joint_above_its_force_breaks() {
    let dt = PhysicsSettings::default().dt;
    let mut world = world();
    let hook = ball(&mut world, BodyKind::Static, Vec3::ZERO);
    let mut hang = |x: Real| {
        let load = ball(&mut world, BodyKind::Dynamic, Vec3::new(x, -1.0, 0.0));
        let mut joint = JointDesc::new(hook, load, JointKind::Spherical);
        joint.anchor_a = Vec3::new(x, -1.0, 0.0);
        (world.add_joint(&joint).unwrap(), load)
    };
    // Each carries 9.81 N.
    let (weak, load) = hang(0.0);
    let (strong, _) = hang(1.0);
    let (unnamed, _) = hang(2.0);
    let limits = BTreeMap::from([(weak, 9.0), (strong, 11.0)]);
    assert_eq!(
        break_joints(&mut world, &limits, dt).unwrap(),
        Vec::new(),
        "before a step nothing is carried"
    );
    run(&mut world, 5);
    let broken = break_joints(&mut world, &limits, dt).unwrap();
    assert_eq!(broken.len(), 1, "{broken:?}");
    assert_eq!(
        (broken[0].joint, broken[0].body_a, broken[0].body_b),
        (weak, hook, load)
    );
    assert!((broken[0].force - 9.81).abs() < 0.2, "{broken:?}");
    assert!(world.joint_bodies(weak).is_err());
    assert!(world.joint_bodies(strong).is_ok() && world.joint_bodies(unnamed).is_ok());
    run(&mut world, 5);
    assert_eq!(break_joints(&mut world, &limits, dt).unwrap(), Vec::new());
}
