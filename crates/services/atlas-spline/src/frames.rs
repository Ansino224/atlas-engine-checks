//! Frames along a spline: rotation-minimising frames by double reflection (Wang, Juettler, Zheng
//! and Liu, "Computation of rotation minimizing frames", ACM Transactions on Graphics 27(1),
//! 2008), the knots' tilt, and the twist a closed spline spreads over its length.
//!
//! The table stores the up vector at the start of every piece, carried from piece to piece by
//! two reflections: the first across the plane halfway between the two points, the second across
//! the plane that then takes the reflected tangent onto the next tangent. A frame inside a piece
//! takes one more such step from the piece's start, so a query costs one solve and a few dot
//! products. The method's error falls as the fourth power of the step; the pieces are at most
//! the interval long and turn by at most 5 degrees.

use atlas_math::{det, Real, Vec3};

use crate::curve::{bezier, direction, Piece, Spline};

/// How the up vector of a frame is chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Up {
    /// Rotation-minimising frames: the up vector turns no more about the curve than the curve
    /// makes it (no twist on a planar curve); it starts as the world's +Y across the first
    /// tangent (+X when the curve starts vertical).
    #[default]
    Frames,
    /// The world's +Y projected across the curve, so the right vector stays level (roads,
    /// rails); where the curve is vertical the rotation-minimising up is used.
    WorldY,
}

/// An orthonormal, right-handed frame on a spline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// The point on the curve.
    pub position: Vec3,
    /// The unit tangent, the way the distance grows.
    pub forward: Vec3,
    /// The unit up vector, across the tangent.
    pub up: Vec3,
    /// `forward x up`.
    pub right: Vec3,
}

impl Spline {
    /// The frame at a distance along the spline (clamped or wrapped as
    /// [`Spline::position_at`]): the rotation-minimising up vector (or the level one of
    /// [`Up::WorldY`]), rolled by the tilt interpolated between the knots and, on a closed
    /// spline, by its share of the closing twist.
    #[must_use]
    pub fn frame_at(&self, distance: Real) -> Frame {
        let (piece, t, s) = self.locate(distance);
        let p = &self.segments[piece.segment];
        let position = bezier(p, t);
        let forward = direction(p, t).unwrap_or(piece.tangent);
        let carried = reflect(piece.position, piece.tangent, piece.up, position, forward);
        let (base, twist) = match self.settings.up {
            // An open spline's twist is zero.
            Up::Frames => (carried, self.twist * (s / self.length)),
            Up::WorldY => (across(Vec3::Y, forward).unwrap_or(carried), 0.0),
        };
        let roll = self.tilt_at(piece.segment, s) + twist;
        let up = if roll == 0.0 {
            base
        } else {
            rotate(base, forward, roll)
        };
        Frame {
            position,
            forward,
            up,
            right: forward.cross(up),
        }
    }

    /// The twist a closed spline spreads over its length, in radians: the angle about the first
    /// tangent that takes the up vector carried round the loop back onto the first one. Zero on
    /// an open spline.
    #[must_use]
    pub fn closing_twist(&self) -> Real {
        self.twist
    }

    /// The tilt at distance `s` inside a segment, in radians: the knots' tilts interpolated by
    /// distance.
    fn tilt_at(&self, segment: usize, s: Real) -> Real {
        let count = self.knots.len();
        let from = self.knots[segment].tilt;
        let to = self.knots[(segment + 1) % count].tilt;
        let start = self.knot_distances[segment];
        let end = self
            .knot_distances
            .get(segment + 1)
            .copied()
            .unwrap_or(self.length);
        let span = end - start;
        let share = if span > 0.0 {
            ((s - start) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (from + (to - from) * share).to_radians()
    }
}

/// Fills the up vector at the start of every piece, carried from the first piece's start.
pub(crate) fn propagate(segments: &[[Vec3; 4]], pieces: &mut [Piece]) {
    let mut previous: Option<Piece> = None;
    for piece in pieces.iter_mut() {
        piece.up = match previous {
            None => first_up(piece.tangent),
            Some(prev) => {
                let (end, tangent, up) = carry_to_end(segments, &prev);
                reflect(end, tangent, up, piece.position, piece.tangent)
            }
        };
        previous = Some(*piece);
    }
}

/// The twist that takes the up vector carried to the end of a closed spline onto the first up
/// vector, about the first tangent (radians, in `(-pi, pi]`).
pub(crate) fn closing_twist(segments: &[[Vec3; 4]], pieces: &[Piece]) -> Real {
    let (Some(first), Some(last)) = (pieces.first(), pieces.last()) else {
        return 0.0;
    };
    let (end, tangent, up) = carry_to_end(segments, last);
    let back = reflect(end, tangent, up, first.position, first.tangent);
    let sin = back.cross(first.up).dot(first.tangent);
    let cos = back.dot(first.up);
    det::atan2(wide(sin), wide(cos)) as Real
}

/// The point, tangent and carried up vector at the end of a piece.
fn carry_to_end(segments: &[[Vec3; 4]], piece: &Piece) -> (Vec3, Vec3, Vec3) {
    let p = &segments[piece.segment];
    let end = bezier(p, piece.t1);
    let tangent = direction(p, piece.t1).unwrap_or(piece.tangent);
    let up = reflect(piece.position, piece.tangent, piece.up, end, tangent);
    (end, tangent, up)
}

/// One double-reflection step: the up vector `r0` at point `x0` with unit tangent `t0`, carried
/// to `x1` with unit tangent `t1`. Two points in the same place (a corner) reflect across the
/// plane of `t0` instead, so the pair is still the smallest rotation from `t0` to `t1`.
pub(crate) fn reflect(x0: Vec3, t0: Vec3, r0: Vec3, x1: Vec3, t1: Vec3) -> Vec3 {
    let mut v1 = x1 - x0;
    let mut c1 = v1.dot(v1);
    if c1 == 0.0 {
        v1 = t0;
        c1 = t0.dot(t0);
    }
    let r_left = r0 - v1 * (2.0 * v1.dot(r0) / c1);
    let t_left = t0 - v1 * (2.0 * v1.dot(t0) / c1);
    let v2 = t1 - t_left;
    let c2 = v2.dot(v2);
    let r1 = if c2 == 0.0 {
        r_left
    } else {
        r_left - v2 * (2.0 * v2.dot(r_left) / c2)
    };
    across(r1, t1).unwrap_or_else(|| first_up(t1))
}

/// The first up vector for a tangent: +Y across it, or +X when the tangent is vertical.
fn first_up(tangent: Vec3) -> Vec3 {
    across(Vec3::Y, tangent)
        .or_else(|| across(Vec3::X, tangent))
        .unwrap_or(Vec3::Z)
}

/// `v` with its part along the unit `t` removed, made unit; `None` when nothing is left.
fn across(v: Vec3, t: Vec3) -> Option<Vec3> {
    (v - t * t.dot(v)).try_normalize()
}

/// `v` turned by `angle` radians about the unit `axis` (right-handed), for `v` across `axis`.
fn rotate(v: Vec3, axis: Vec3, angle: Real) -> Vec3 {
    let (sin, cos) = det::sin_cos(wide(angle));
    v * cos as Real + axis.cross(v) * sin as Real
}

/// `Real` as `f64`, for the `det` functions.
#[cfg(not(feature = "precision-f32"))]
pub(crate) fn wide(x: Real) -> f64 {
    x
}

/// `Real` as `f64`, for the `det` functions.
#[cfg(feature = "precision-f32")]
pub(crate) fn wide(x: Real) -> f64 {
    f64::from(x)
}
