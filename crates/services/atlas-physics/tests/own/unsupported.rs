//! What the first slice lacks is a coded error, and changes nothing.

use atlas_core::Result;
use atlas_math::{Quat, Vec3};
use atlas_physics::own::OwnBackend;
use atlas_physics::{
    Axes, BodyDesc, BodyKind, BoxPart, ColliderDesc, JointDesc, JointId, JointKind, Mass,
    MassProperties, Motor, OneWay, PhysicsBackend, PhysicsSettings, PhysicsState, QueryFilter,
    Response, Shape,
};

use crate::common::{ball, boxed, dynamic, world};

fn refused<T>(what: &str, result: Result<T>) {
    assert!(result.is_err(), "{what} was taken");
    let error = result.err().unwrap();
    assert_eq!(error.code().to_string(), "ATL-PHYS-0003", "{what}: {error}");
    assert!(error.to_string().contains("own"), "{error}");
}

#[test]
fn a_joint_on_the_own_backend_is_a_coded_error() {
    let mut world = world();
    let a = dynamic(&mut world, ball(0.5), Vec3::ZERO);
    let b = dynamic(&mut world, ball(0.5), 2.0 * Vec3::X);
    let hash = world.state_hash();
    for kind in [JointKind::Fixed, JointKind::Distance { length: 1.0 }] {
        refused("a joint", world.add_joint(&JointDesc::new(a, b, kind)));
    }
    let joint = JointId::from_raw(0);
    let motor = Motor {
        target_position: 0.0,
        target_velocity: 0.0,
        stiffness: 0.0,
        damping: 0.0,
        max_force: 1.0,
    };
    refused("a joint", world.remove_joint(joint));
    refused("a joint", world.joint_bodies(joint));
    refused("a motor", world.set_joint_motor(joint, motor));
    assert!(world.joint_impulses().is_empty());
    assert_eq!(world.state_hash(), hash);
}

/// One change of a description, by name.
type Change = (&'static str, fn(&mut BodyDesc));

const ONE_AXIS: Axes = Axes {
    x: false,
    y: true,
    z: false,
};

#[test]
fn what_a_body_may_not_have_yet_is_a_coded_error() {
    let changes: [Change; 13] = [
        ("ccd", |d| d.ccd = true),
        ("a sleeping start", |d| d.sleeping = true),
        ("impulse events", |d| d.impulse_events = Some(1.0)),
        ("contact events", |d| d.contact_events = true),
        ("a locked axis", |d| d.lock_position = ONE_AXIS),
        ("a locked turn", |d| d.lock_rotation = ONE_AXIS),
        ("two colliders", |d| {
            d.colliders.push(ColliderDesc::new(ball(1.0)));
        }),
        ("an offset collider", |d| d.colliders[0].position = Vec3::X),
        ("a turned collider", |d| {
            d.colliders[0].rotation = Quat::from_rotation_x(0.1);
        }),
        ("a compound", |d| {
            d.colliders[0].shape = Shape::Boxes(vec![BoxPart {
                center: Vec3::ZERO,
                half_extents: Vec3::ONE,
            }]);
        }),
        ("one way", |d| {
            d.colliders[0].one_way = Some(OneWay::default());
        }),
        ("a moving surface", |d| {
            d.colliders[0].surface_velocity = Vec3::X;
        }),
        ("a centre of mass", |d| {
            d.mass = Mass::Explicit(MassProperties {
                mass: 1.0,
                center_of_mass: 0.1 * Vec3::X,
                principal_inertia: Vec3::ONE,
                inertia_frame: Quat::IDENTITY,
            });
        }),
    ];
    for (what, change) in changes {
        let mut world = world();
        let cube = boxed(0.5, 0.5, 0.5);
        let mut desc = BodyDesc::new(BodyKind::Dynamic, cube, Vec3::ZERO);
        change(&mut desc);
        refused(what, world.add_body(&desc));
        assert_eq!(world.step().unwrap().bodies, 0, "{what} left a body");
    }
    let mut desc = BodyDesc::new(BodyKind::Static, ball(0.5), Vec3::ZERO);
    desc.colliders[0].sensor = true;
    refused("a sensor", world().add_body(&desc));
}

#[test]
fn layers_that_only_sense_are_a_coded_error_and_layers_that_ignore_are_kept() {
    let mut settings = PhysicsSettings::default();
    settings.response.set(3, 5, Response::Sense);
    refused("sensing layers", OwnBackend::new(settings));
    settings.response.set(3, 5, Response::Ignore);
    let mut world = OwnBackend::new(settings).unwrap();
    let mut on = |layer: u32, kind, x| {
        let y = if kind == BodyKind::Static { 0.0 } else { 1.0 };
        let mut desc = BodyDesc::new(kind, boxed(2.0, 0.5, 2.0), Vec3::new(x, y, 0.0));
        desc.colliders[0].layers = 1 << layer;
        world.add_body(&desc).unwrap()
    };
    on(3, BodyKind::Static, 0.0);
    on(3, BodyKind::Static, 9.0);
    let falls = on(5, BodyKind::Dynamic, 0.0);
    let stays = on(4, BodyKind::Dynamic, 9.0);
    for _ in 0..30 {
        world.step().unwrap();
    }
    assert!(world.body(falls).unwrap().position.y < 0.0);
    assert!(world.body(stays).unwrap().position.y > 0.99);
}

#[test]
fn queries_and_saved_states_are_coded_errors() {
    let mut world = world();
    let probe = ball(0.5);
    let (at, turn, all) = (Vec3::ZERO, Quat::IDENTITY, QueryFilter::default());
    refused("a ray", world.cast_ray(at, Vec3::X, 1.0, all));
    let swept = world.cast_shape(&probe, at, turn, Vec3::X, 1.0, all);
    refused("a sweep", swept);
    refused("an overlap", world.overlap(&probe, at, turn, all));
    refused("a save", world.save_state());
    let state = PhysicsState::new("own", 0, Box::new(()));
    refused("a restore", world.restore_state(&state));
    refused("bytes", world.encode_state(&state));
    refused("bytes", world.decode_state(&[]));
    let able = world.capabilities();
    assert!(!able.ccd && !able.multibody && !able.snapshot);
}
