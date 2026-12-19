//! Atlas splines (LB-1 of the level-building design, own): cubic Bezier curves through knots
//! with four tangent modes, open or closed, evaluated by distance along the curve.
//!
//! - **Knots** carry a position, in and out tangents (offsets from the position to the Bezier
//!   handles), a tilt in degrees and a mode: `Auto` (smooth tangents from the neighbours),
//!   `Bezier` (free), `Mirrored` (the in tangent is minus the out tangent) and `Linear`
//!   (straight towards the neighbours).
//! - **Distance**: an arc-length table built once at a fixed interval (0.25 m by default),
//!   split further where the curve bends; a distance is turned into a curve parameter by a
//!   bracketed Newton solve on a Gauss-Legendre integral, so lengths are exact to near the
//!   rounding of `Real`, not to the table's step.
//! - **Frames**: rotation-minimising frames by the double reflection method (Wang, Juettler,
//!   Zheng and Liu, 2008), the knots' tilt interpolated along the length, and on a closed
//!   spline the twist left at the end spread over the length so the frame meets itself.
//! - **Picking**: the point of the curve nearest to a ray.
//!
//! **Determinism**: only IEEE `+ - * /` and `sqrt`, the deterministic `atlas_math::det`
//! functions for angles, fixed iteration counts and no hash containers; the same knots give
//! the same bits on every machine. `Real` is `f64` by default, `f32` with `precision-f32`.

pub mod errors;

mod curve;
mod frames;

#[cfg(test)]
mod curve_tests;

pub use curve::{Knot, KnotMode, RayNearest, Spline, SplineSettings, DEFAULT_INTERVAL};
pub use frames::{Frame, Up};
