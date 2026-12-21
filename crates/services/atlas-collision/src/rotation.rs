//! Rotation of a collider: an orthonormal matrix in `D` dimensions.

use atlas_math::{det, Real};

use crate::precision::wide;

/// How far the columns of a rotation may be from orthonormal (dot products against the identity).
// fixed: well above the rounding of a matrix built from an angle or a unit quaternion: 1e-9 in
// f64, 1e-5 in f32 (`precision-f32`), whose rounding of such a matrix is about 1e-7
const ORTHONORMAL_TOLERANCE: Real = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
    1e-9
} else {
    1e-5
};

/// The rotation of a collider: an orthonormal matrix whose column `j` is the local axis `j`
/// seen in the world (`world = matrix * local + position`). In 2D it comes from an angle, in 3D
/// from a quaternion; other dimensions accept only the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rotation<const D: usize> {
    m: [[Real; D]; D],
}

impl<const D: usize> Default for Rotation<D> {
    fn default() -> Self {
        Self::identity()
    }
}

impl<const D: usize> Rotation<D> {
    /// The identity: local axes are the world axes.
    #[must_use]
    pub fn identity() -> Self {
        let mut m = [[0.0; D]; D];
        for (i, row) in m.iter_mut().enumerate() {
            row[i] = 1.0;
        }
        Self { m }
    }

    /// A rotation from its matrix (`m[row][column]`, column `j` is local axis `j` in the world).
    /// It is not checked here: [`crate::CollisionWorld::add`] refuses a collider whose rotation
    /// is not orthonormal (see [`Rotation::is_orthonormal`]).
    #[must_use]
    pub fn from_matrix(m: [[Real; D]; D]) -> Self {
        Self { m }
    }

    /// The matrix, `m[row][column]`.
    #[must_use]
    pub fn matrix(&self) -> [[Real; D]; D] {
        self.m
    }

    /// Whether it is exactly the identity (the fast, axis-aligned paths).
    #[must_use]
    pub fn is_identity(&self) -> bool {
        *self == Self::identity()
    }

    /// Whether the matrix is finite and orthonormal to a tolerance of 1e-9 (a reflection is
    /// allowed: every shape is symmetric, so it places the same set of points). Beyond three
    /// dimensions only the identity is accepted, since the separating-axis tests only know 2D
    /// and 3D.
    #[must_use]
    pub fn is_orthonormal(&self) -> bool {
        if D > 3 {
            return self.is_identity();
        }
        for i in 0..D {
            for j in 0..D {
                let mut dot = 0.0;
                for k in 0..D {
                    dot += self.m[k][i] * self.m[k][j];
                }
                let expected = if i == j { 1.0 } else { 0.0 };
                let off = (dot - expected).abs();
                if off.is_nan() || off > ORTHONORMAL_TOLERANCE {
                    return false;
                }
            }
        }
        true
    }

    /// Local axis `j` in the world (column `j`).
    #[must_use]
    pub fn axis(&self, j: usize) -> [Real; D] {
        let mut v = [0.0; D];
        for (i, x) in v.iter_mut().enumerate() {
            *x = self.m[i][j];
        }
        v
    }

    /// Turns a local vector into the world: `matrix * v`.
    #[must_use]
    pub fn apply(&self, v: [Real; D]) -> [Real; D] {
        let mut out = [0.0; D];
        for (i, o) in out.iter_mut().enumerate() {
            let mut sum = 0.0;
            for (j, x) in v.iter().enumerate() {
                sum += self.m[i][j] * x;
            }
            *o = sum;
        }
        out
    }

    /// Turns a world vector into the local frame: `transpose(matrix) * v`.
    #[must_use]
    pub fn apply_inverse(&self, v: [Real; D]) -> [Real; D] {
        let mut out = [0.0; D];
        for (j, o) in out.iter_mut().enumerate() {
            let mut sum = 0.0;
            for (i, x) in v.iter().enumerate() {
                sum += self.m[i][j] * x;
            }
            *o = sum;
        }
        out
    }
}

impl Rotation<2> {
    /// A counter-clockwise rotation by `radians` (deterministic sine and cosine).
    #[must_use]
    pub fn from_angle(radians: Real) -> Self {
        let (s, c) = det::sin_cos(wide(radians));
        let (s, c) = (s as Real, c as Real);
        Self {
            m: [[c, -s], [s, c]],
        }
    }
}

impl Rotation<3> {
    /// The rotation of the quaternion `[x, y, z, w]`, normalised first; a zero or non-finite
    /// quaternion gives a matrix of NaN, which `add` refuses.
    #[must_use]
    #[expect(
        clippy::many_single_char_names,
        reason = "x, y, z and w are the quaternion's own names"
    )]
    pub fn from_quaternion(q: [Real; 4]) -> Self {
        let [x, y, z, w] = q;
        let n = (x * x + y * y + z * z + w * w).sqrt();
        let (x, y, z, w) = (x / n, y / n, z / n, w / n);
        Self {
            m: [
                [
                    1.0 - 2.0 * (y * y + z * z),
                    2.0 * (x * y - z * w),
                    2.0 * (x * z + y * w),
                ],
                [
                    2.0 * (x * y + z * w),
                    1.0 - 2.0 * (x * x + z * z),
                    2.0 * (y * z - x * w),
                ],
                [
                    2.0 * (x * z - y * w),
                    2.0 * (y * z + x * w),
                    1.0 - 2.0 * (x * x + y * y),
                ],
            ],
        }
    }

    /// A rotation by `radians` about a unit-length `axis` (deterministic sine and cosine).
    #[must_use]
    pub fn from_axis_angle(axis: [Real; 3], radians: Real) -> Self {
        let (s, c) = det::sin_cos(0.5 * wide(radians));
        let (s, c) = (s as Real, c as Real);
        Self::from_quaternion([axis[0] * s, axis[1] * s, axis[2] * s, c])
    }
}
