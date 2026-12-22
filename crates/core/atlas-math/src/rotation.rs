//! Rotation drift: how far a quaternion or a 3x3 basis has left the rotations, and its repair
//! (math-design section 4; engine pitfalls section 4). A rotation composed every tick gains a
//! rounding error per product; simulation code renormalises on a schedule with
//! [`QuatRepair::renormalize_if_drifted`], and a basis is made a rotation again with
//! [`Mat3Repair::orthonormalize_polar`]. Both use only `+ - * /` and `sqrt` (exact in IEEE
//! 754), so the repair gives the same bits on every machine.

use crate::{approx_eq, Mat3, Mat4, Quat, Real, Tol};

/// The most Newton steps of [`Mat3Repair::orthonormalize_polar`]: a scale of `2^k` away from
/// one takes about `k` steps to come back, then a few more to converge.
const POLAR_STEPS: usize = 64; // fixed: covers scales and condition numbers up to about 2^55

/// Drift measure and repair of a rotation quaternion.
pub trait QuatRepair: Sized {
    /// How far the quaternion is from unit length: `|q.q - 1|` (0 for a unit quaternion; NaN
    /// or infinite when a part is not finite).
    #[must_use]
    fn drift(self) -> Real;

    /// The quaternion itself, bit for bit, when its squared length is 1 within `tol`;
    /// otherwise the quaternion divided by its length. `None` when it has no direction (zero
    /// length) or a part is not finite.
    #[must_use]
    fn renormalize_if_drifted(self, tol: Tol) -> Option<Self>;
}

/// Drift measure and repair of a 3x3 basis that should be a rotation.
pub trait Mat3Repair: Sized {
    /// The largest absolute entry of `M^T M - I` (0 for an orthonormal basis); NaN when an
    /// entry is not finite.
    #[must_use]
    fn drift(&self) -> Real;

    /// The rotation nearest the basis (the orthogonal factor of its polar decomposition, which
    /// treats every axis alike, unlike Gram-Schmidt), bit for bit the input when its drift is
    /// already within `Tol::UNIT.abs`. `None` when it is not one: a basis that is singular, mirrored
    /// (negative determinant) or not finite.
    #[must_use]
    fn orthonormalize_polar(&self) -> Option<Self>;
}

/// How a frame looks at the world: the unit rotation whose `-Z` is the way the `-Z` axis of `m`
/// points and whose `+Y` is as near the `+Y` axis of `m` as a right angle allows. The scale, a
/// mirror and the shear of an uneven scale over a turn are left out, which reading the axes as
/// they are (`Mat4::to_scale_rotation_translation`) does not do for a shear: that quaternion is
/// not of unit length and bends what it turns. `None` when `m` has no size along one of the two
/// axes or is not finite.
#[must_use]
pub fn view_turn(m: &Mat4) -> Option<Quat> {
    let back = m.z_axis.truncate().try_normalize()?;
    let up = m.y_axis.truncate();
    let up = (up - back * up.dot(back)).try_normalize()?;
    let turn = Quat::from_mat3(&Mat3::from_cols(up.cross(back), up, back));
    Some(turn.normalize())
}

impl QuatRepair for Quat {
    fn drift(self) -> Real {
        (self.length_squared() - 1.0).abs()
    }

    fn renormalize_if_drifted(self, tol: Tol) -> Option<Self> {
        let squared = self.length_squared();
        if approx_eq(squared, 1.0, tol) {
            Some(self)
        } else if squared > 0.0 && squared.is_finite() {
            Some(self / squared.sqrt())
        } else {
            None
        }
    }
}

impl Mat3Repair for Mat3 {
    fn drift(&self) -> Real {
        if !self.is_finite() {
            return Real::NAN;
        }
        (self.transpose() * *self - Self::IDENTITY)
            .to_cols_array()
            .iter()
            .fold(0.0, |worst, e| worst.max(e.abs()))
    }

    fn orthonormalize_polar(&self) -> Option<Self> {
        // Newton's iteration for the polar factor, `X <- (X + X^-T) / 2`: every singular value
        // goes to `(s + 1/s) / 2`, so it converges for any non-singular basis (quadratically
        // near a rotation, halving a far scale per step) and keeps the sign of the determinant.
        // `X^-T` is the cofactor basis over the determinant: the columns `b x c`, `c x a`,
        // `a x b` of `X = [a b c]`.
        let mut x = *self;
        for _ in 0..POLAR_STEPS {
            let (a, b, c) = (x.x_axis, x.y_axis, x.z_axis);
            let det = a.dot(b.cross(c));
            if !(det > 0.0 && det.is_finite()) {
                return None;
            }
            if x.drift() <= Tol::UNIT.abs {
                return Some(x);
            }
            let cofactor = Self::from_cols(b.cross(c), c.cross(a), a.cross(b));
            x = (x + cofactor / det) * 0.5;
        }
        None
    }
}

#[cfg(test)]
#[path = "rotation_tests.rs"]
mod tests;
