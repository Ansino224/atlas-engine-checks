//! The same scenes on our backend and on Rapier.

use atlas_math::{Quat, Real, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, Mass, MassProperties, PhysicsBackend, PhysicsSettings, Shape,
};

use crate::common::{add, ball, boxed, dynamic, ground, ramp, run, tol, weightless, world};

type Scene = fn(&mut dyn PhysicsBackend) -> Vec<BodyId>;

fn drops(world: &mut dyn PhysicsBackend) -> Vec<BodyId> {
    ground(world);
    let lying = Quat::from_rotation_z(std::f64::consts::FRAC_PI_2 as Real);
    let capsule = Shape::Capsule {
        half_height: 0.5,
        radius: 0.3,
    };
    let at = (Vec3::new(6.0, 1.0, 0.0), lying);
    vec![
        dynamic(world, ball(0.5), Vec3::new(0.0, 1.5, 0.0)),
        dynamic(world, boxed(0.4, 0.6, 0.5), Vec3::new(3.0, 1.2, 0.0)),
        add(world, BodyKind::Dynamic, capsule, at, (0.5, 0.0)),
    ]
}

fn stack(world: &mut dyn PhysicsBackend) -> Vec<BodyId> {
    ground(world);
    (0..5_u8)
        .map(|i| {
            let at = Vec3::new(0.1 * Real::from(i % 2), 0.5 + Real::from(i), 0.0);
            dynamic(world, boxed(0.5, 0.5, 0.5), at)
        })
        .collect()
}

fn slope(world: &mut dyn PhysicsBackend) -> Vec<BodyId> {
    vec![ramp(world, 0.4, 0.25).0]
}

/// Scenes with one right answer, so two solvers have to agree on where things end: the place
/// after `steps` within `far` metres and the speed within as many metres a second.
#[test]
fn the_own_backend_and_rapier_agree_on_the_reference_scenes_within_tolerance() {
    let scenes: [(&str, Scene, u32, Real); 3] = [
        // The capsule that lands flat is off its place by under 1 mm here and 7 mm in Rapier.
        ("drops", drops, 300, 1e-2),
        ("stack", stack, 300, 5e-3),
        ("slope", slope, 90, 3e-2),
    ];
    for (name, scene, steps, far) in scenes {
        let mut own = world();
        let mut other = RapierBackend::new(PhysicsSettings::default()).unwrap();
        let ours = scene(&mut own);
        let theirs = scene(&mut other);
        run(&mut own, steps);
        run(&mut other, steps);
        for (a, b) in ours.iter().zip(&theirs) {
            let (a, b) = (own.body(*a).unwrap(), other.body(*b).unwrap());
            let off = (a.position - b.position).length();
            assert!(off < far, "{name}: {a:?} {b:?}");
            let speed = (a.linear_velocity - b.linear_velocity).length();
            assert!(speed < far, "{name}: {a:?} {b:?}");
        }
    }
}

/// A blow off the centre shows the mass and the whole inertia of a body.
#[test]
fn masses_and_inertias_are_rapiers() {
    let shapes = [
        ball(0.7),
        boxed(0.2, 0.5, 0.9),
        Shape::Capsule {
            half_height: 0.6,
            radius: 0.3,
        },
    ];
    let explicit = Mass::Explicit(MassProperties {
        mass: 3.0,
        center_of_mass: Vec3::ZERO,
        principal_inertia: Vec3::new(1.0, 2.0, 5.0),
        inertia_frame: Quat::from_rotation_x(0.7),
    });
    for shape in shapes {
        for mass in [Mass::FromShape, Mass::Total(12.0), explicit] {
            let mut desc = BodyDesc::new(BodyKind::Dynamic, shape.clone(), Vec3::ONE);
            desc.mass = mass;
            desc.rotation = Quat::from_rotation_z(0.4) * Quat::from_rotation_y(1.1);
            let blow = |world: &mut dyn PhysicsBackend| {
                let body = world.add_body(&desc).unwrap();
                // Rapier works out the mass of a new body in its first step.
                run(world, 1);
                let point = Vec3::new(1.3, 0.8, 1.6);
                let push = Vec3::new(5.0, -7.0, 11.0);
                world.apply_impulse_at_point(body, push, point).unwrap();
                world.body(body).unwrap()
            };
            let mut other = RapierBackend::new(weightless().settings()).unwrap();
            let (a, b) = (blow(&mut weightless()), blow(&mut other));
            let close = tol(1e-9, 1e-4);
            assert!((a.mass / b.mass - 1.0).abs() < close, "{a:?} {b:?}");
            let line = (a.linear_velocity - b.linear_velocity).length();
            assert!(line < close * b.linear_velocity.length(), "{a:?} {b:?}");
            let spin = (a.angular_velocity - b.angular_velocity).length();
            let most = close * b.angular_velocity.length();
            assert!(spin < most, "{shape:?} {mass:?}: {a:?} {b:?}");
        }
    }
}
