//! Mass and inertia of a body, from its shape or as given.

use atlas_core::{err, Result};
use atlas_math::{Mat3, Real, Vec3};

use super::unsupported;
use crate::errors::INVALID_VALUE;
use crate::{Mass, Shape};

/// Pi in the precision of the build.
const PI: Real = std::f64::consts::PI as Real; // fixed: a constant of nature

/// The mass of a body and the inverse of its inertia about its origin, in its own frame.
#[derive(Clone, Copy, Debug)]
pub(super) struct Inertia {
    pub(super) mass: Real,
    pub(super) inverse: Mat3,
}

/// The mass of `shape` at `density` and its moments about the body axes. A compound has none: it
/// is refused before.
fn spread(shape: &Shape, density: Real) -> (Real, Vec3) {
    match *shape {
        Shape::Box { half_extents: h } => {
            let mass = density * 8.0 * h.x * h.y * h.z;
            let sq = h * h;
            let sums = Vec3::new(sq.y + sq.z, sq.x + sq.z, sq.x + sq.y);
            (mass, sums * (mass / 3.0))
        }
        Shape::Sphere { radius } => {
            let mass = density * PI * radius * radius * radius * 4.0 / 3.0;
            (mass, Vec3::splat(0.4 * mass * radius * radius))
        }
        Shape::Capsule {
            half_height: h,
            radius: r,
        } => {
            // A cylinder and two half balls, each moved out by half the height; the centre of a
            // half ball is 3/8 of its radius from its flat face.
            let cylinder = density * PI * r * r * 2.0 * h;
            let ends = density * PI * r * r * r * 4.0 / 3.0;
            let along = 0.5 * cylinder * r * r + 0.4 * ends * r * r;
            let across = cylinder * (0.25 * r * r + h * h / 3.0)
                + ends * (0.4 * r * r + h * h + 0.75 * h * r);
            (cylinder + ends, Vec3::new(across, along, across))
        }
        Shape::Boxes(_) => (0.0, Vec3::ZERO),
    }
}

/// The mass and inverse inertia of a dynamic body.
///
/// # Errors
/// `ATL-PHYS-0002` for a mass or an inertia that is zero or overflows; `ATL-PHYS-0003` for a
/// centre of mass away from the origin.
pub(super) fn of(shape: &Shape, density: Real, mass: &Mass) -> Result<Inertia> {
    let (mass, moments, frame) = match *mass {
        Mass::FromShape => {
            let (mass, moments) = spread(shape, density);
            (mass, moments, Mat3::IDENTITY)
        }
        Mass::Total(total) => {
            let (mass, moments) = spread(shape, density);
            (total, moments * (total / mass), Mat3::IDENTITY)
        }
        Mass::Explicit(props) => {
            if props.center_of_mass != Vec3::ZERO {
                return unsupported("a centre of mass away from the body's origin");
            }
            let frame = Mat3::from_quat(props.inertia_frame);
            (props.mass, props.principal_inertia, frame)
        }
    };
    let inverse = moments.recip();
    let usable = |x: Real| x.is_finite() && x > 0.0;
    if ![mass, mass.recip(), inverse.x, inverse.y, inverse.z]
        .into_iter()
        .all(usable)
    {
        return Err(err!(INVALID_VALUE, what = "the mass of a dynamic body"));
    }
    Ok(Inertia {
        mass,
        inverse: frame * Mat3::from_diagonal(inverse) * frame.transpose(),
    })
}

/// The mass of the shape of a body that no force moves: told, never used.
pub(super) fn told(shape: &Shape, density: Real, mass: &Mass) -> Real {
    match mass {
        Mass::FromShape => spread(shape, density).0,
        Mass::Total(total) => *total,
        Mass::Explicit(props) => props.mass,
    }
}
