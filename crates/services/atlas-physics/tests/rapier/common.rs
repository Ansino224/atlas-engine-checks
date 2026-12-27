//! Scenes shared by the backend tests.

use atlas_math::{Quat, Real, Vec3};
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{
    BodyDesc, BodyId, BodyKind, PhysicsBackend, PhysicsSettings, Shape, SolverSettings,
};

/// A world with the default settings.
/// `x` as a `Real` in either precision (L-physics-06): exact in f64, the nearest f32 with
/// `precision-f32`.
pub fn real(x: impl Into<f64>) -> Real {
    let wide: f64 = x.into();
    wide as Real
}

/// `f64_value` in f64, `f32_value` with `precision-f32`: a tolerance where f32 needs its own.
pub fn per_precision(f64_value: f64, f32_value: f64) -> Real {
    if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
        f64_value as Real
    } else {
        f32_value as Real
    }
}

/// A tolerance (or a small offset that must survive rounding): `x` itself in f64, so the f64
/// tests are unchanged; at least `1e-4` with `precision-f32`.
pub fn tol(x: f64) -> Real {
    per_precision(x, x.max(1e-4))
}

/// The exact bits of a scalar of either precision, widened to `f64` first.
pub fn bits(x: impl Into<f64>) -> u64 {
    let wide: f64 = x.into();
    wide.to_bits()
}

pub fn world() -> RapierBackend {
    RapierBackend::new(PhysicsSettings::default()).unwrap()
}

/// A world with the default settings but `solver`.
pub fn world_with(solver: SolverSettings) -> RapierBackend {
    RapierBackend::new(PhysicsSettings {
        solver,
        ..PhysicsSettings::default()
    })
    .unwrap()
}

/// A world without gravity.
pub fn weightless() -> RapierBackend {
    RapierBackend::new(PhysicsSettings {
        gravity: Vec3::ZERO,
        ..PhysicsSettings::default()
    })
    .unwrap()
}

/// A static ground box whose top face is the plane y = 0.
pub fn ground(world: &mut dyn PhysicsBackend) -> BodyId {
    let shape = Shape::Box {
        half_extents: Vec3::new(50.0, 0.5, 50.0),
    };
    world
        .add_body(&BodyDesc::new(
            BodyKind::Static,
            shape,
            Vec3::new(0.0, -0.5, 0.0),
        ))
        .unwrap()
}

/// A dynamic unit cube (half extent 0.5) at `position`.
pub fn cube(world: &mut dyn PhysicsBackend, position: Vec3) -> BodyId {
    let shape = Shape::Box {
        half_extents: Vec3::splat(0.5),
    };
    world
        .add_body(&BodyDesc::new(BodyKind::Dynamic, shape, position))
        .unwrap()
}

/// Steps `n` times.
pub fn run(world: &mut dyn PhysicsBackend, n: u32) {
    for _ in 0..n {
        world.step().unwrap();
    }
}

/// A ground and a pyramid of cubes, `base` cubes wide at the bottom, slightly offset so the
/// pile settles with real contacts and some sliding.
pub fn pyramid(world: &mut dyn PhysicsBackend, base: u32) -> Vec<BodyId> {
    ground(world);
    let mut bodies = Vec::new();
    for row in 0..base {
        for i in 0..(base - row) {
            let x = Real::from(i as u8) * 1.05 + Real::from(row as u8) * 0.525;
            let y = 0.5 + Real::from(row as u8) * 1.0 + 0.01;
            let z = Real::from(((i + row) % 3) as u8) * 0.02;
            bodies.push(cube(world, Vec3::new(x, y, z)));
        }
    }
    bodies
}

/// Angle between two rotations.
pub fn angle_between(a: Quat, b: Quat) -> Real {
    a.angle_between(b)
}
