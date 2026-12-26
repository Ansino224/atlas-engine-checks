//! Scenes shared by the tests of our own backend.

use atlas_math::{Quat, Real, Vec3};
use atlas_physics::own::OwnBackend;
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, ColliderDesc, Material, PhysicsBackend, PhysicsSettings, Shape,
};

/// The step of the grid of places (m): 2^-22.
pub const GRID: f64 = 1.0 / 4_194_304.0;

/// A tolerance: `x` in f64, at least `least` with `precision-f32`.
pub fn tol(x: f64, least: f64) -> Real {
    if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
        x as Real
    } else {
        x.max(least) as Real
    }
}

pub fn world() -> OwnBackend {
    OwnBackend::new(PhysicsSettings::default()).unwrap()
}

/// A world without gravity.
pub fn weightless() -> OwnBackend {
    OwnBackend::new(PhysicsSettings {
        gravity: Vec3::ZERO,
        ..PhysicsSettings::default()
    })
    .unwrap()
}

pub fn boxed(x: Real, y: Real, z: Real) -> Shape {
    Shape::Box {
        half_extents: Vec3::new(x, y, z),
    }
}

pub fn ball(radius: Real) -> Shape {
    Shape::Sphere { radius }
}

/// Whether a world is one of our own backend; Rapier's sleep as they always did.
pub fn ours(world: &dyn PhysicsBackend) -> bool {
    world.name() == "own"
}

/// Adds a body of `shape` with this friction and restitution. On our own backend it
/// never sleeps: the tests that
/// use it look at the solver, and asleep they would look at nothing (`sleep.rs` has the others).
pub fn add(
    world: &mut dyn PhysicsBackend,
    kind: BodyKind,
    shape: Shape,
    (position, rotation): (Vec3, Quat),
    (friction, restitution): (Real, Real),
) -> BodyId {
    let mut collider = ColliderDesc::new(shape);
    collider.material = Material {
        friction,
        restitution,
        ..Material::default()
    };
    let mut desc = BodyDesc::with_colliders(kind, vec![collider], position);
    desc.rotation = rotation;
    desc.can_sleep = !ours(world);
    world.add_body(&desc).unwrap()
}

/// A dynamic body with the default material, that never sleeps either.
pub fn dynamic(world: &mut dyn PhysicsBackend, shape: Shape, position: Vec3) -> BodyId {
    let mut desc = BodyDesc::new(BodyKind::Dynamic, shape, position);
    desc.can_sleep = !ours(world);
    world.add_body(&desc).unwrap()
}

/// A static slab whose top is y = 0. Its centre is far from where the tests put things, so a
/// contact point that leans towards the middle of the slab shows.
pub fn ground(world: &mut dyn PhysicsBackend) -> BodyId {
    let centre = Vec3::new(20.0, -0.5, -15.0);
    let slab = boxed(50.0, 0.5, 50.0);
    world
        .add_body(&BodyDesc::new(BodyKind::Static, slab, centre))
        .unwrap()
}

pub fn run(world: &mut dyn PhysicsBackend, steps: u32) {
    for _ in 0..steps {
        world.step().unwrap();
    }
}

pub fn place(world: &dyn PhysicsBackend, body: BodyId) -> Vec3 {
    world.body(body).unwrap().position
}

/// A slab turned by `angle` about z whose top face passes through the origin, and a box resting
/// on it at the origin; the way down the slope.
pub fn ramp(world: &mut dyn PhysicsBackend, angle: Real, friction: Real) -> (BodyId, Vec3) {
    let turn = Quat::from_rotation_z(-angle);
    let surface = (friction, 0.0);
    let slab = (turn * Vec3::new(0.0, -0.5, 0.0), turn);
    add(
        world,
        BodyKind::Static,
        boxed(40.0, 0.5, 5.0),
        slab,
        surface,
    );
    let at = (turn * Vec3::new(0.0, 0.25, 0.0), turn);
    let body = add(world, BodyKind::Dynamic, boxed(0.5, 0.25, 0.4), at, surface);
    (body, turn * Vec3::X)
}

/// A pile of boxes, balls and capsules that falls on the ground and mixes.
pub fn pile(world: &mut dyn PhysicsBackend) -> Vec<BodyId> {
    ground(world);
    let mut bodies = Vec::new();
    for layer in 0..5_u8 {
        for i in 0..9_u8 {
            let (x, z) = (Real::from(i % 3), Real::from(i / 3));
            let lean = 0.13 * Real::from(layer);
            let at = Vec3::new(x + lean, 0.6 + 1.1 * Real::from(layer), z - 0.5 * lean);
            let shape = match (layer + i) % 3 {
                0 => boxed(0.45, 0.4, 0.35),
                1 => ball(0.4),
                _ => Shape::Capsule {
                    half_height: 0.25,
                    radius: 0.25,
                },
            };
            bodies.push(dynamic(world, shape, at));
        }
    }
    bodies
}
