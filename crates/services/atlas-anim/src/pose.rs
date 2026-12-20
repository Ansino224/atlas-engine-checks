//! The pose: one local transform per bone, kept as three contiguous arrays (structure of
//! arrays) in the skeleton's bone order, and the `f32` matrix helpers of the crate.

/// A 4 by 4 matrix, column-major (`m[column * 4 + row]`), as glTF and the GPU store it.
pub type Matrix = [f32; 16];

/// The identity matrix.
pub const IDENTITY_MATRIX: Matrix = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
]; // fixed: the identity matrix

/// A bone's transform relative to its parent: translation, rotation and scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoneTransform {
    /// Translation.
    pub translation: [f32; 3],
    /// Rotation as x, y, z, w, of length one.
    pub rotation: [f32; 4],
    /// Scale per axis.
    pub scale: [f32; 3],
}

impl BoneTransform {
    /// No translation, no rotation, scale one.
    pub const IDENTITY: Self = Self {
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    }; // fixed: the identity transform

    /// The matrix `translation * rotation * scale`.
    #[must_use]
    pub fn to_matrix(&self) -> Matrix {
        let [x, y, z, w] = self.rotation;
        let [sx, sy, sz] = self.scale;
        let [tx, ty, tz] = self.translation;
        let (xx, yy, zz) = (x * x, y * y, z * z);
        let (xy, xz, yz) = (x * y, x * z, y * z);
        let (wx, wy, wz) = (w * x, w * y, w * z);
        [
            (1.0 - 2.0 * (yy + zz)) * sx,
            2.0 * (xy + wz) * sx,
            2.0 * (xz - wy) * sx,
            0.0,
            2.0 * (xy - wz) * sy,
            (1.0 - 2.0 * (xx + zz)) * sy,
            2.0 * (yz + wx) * sy,
            0.0,
            2.0 * (xz + wy) * sz,
            2.0 * (yz - wx) * sz,
            (1.0 - 2.0 * (xx + yy)) * sz,
            0.0,
            tx,
            ty,
            tz,
            1.0,
        ]
    }
}

/// The product `a * b` of two column-major matrices.
#[must_use]
pub(crate) fn mul(a: &Matrix, b: &Matrix) -> Matrix {
    let mut out = [0.0; 16];
    for column in 0..4 {
        for row in 0..4 {
            out[column * 4 + row] = a[row] * b[column * 4]
                + a[4 + row] * b[column * 4 + 1]
                + a[8 + row] * b[column * 4 + 2]
                + a[12 + row] * b[column * 4 + 3];
        }
    }
    out
}

/// The local transforms of every bone of a skeleton, in its bone order.
#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    translations: Vec<[f32; 3]>,
    rotations: Vec<[f32; 4]>,
    scales: Vec<[f32; 3]>,
}

impl Pose {
    /// A pose of `bones` identity transforms.
    #[must_use]
    pub fn new(bones: usize) -> Self {
        Self {
            translations: vec![BoneTransform::IDENTITY.translation; bones],
            rotations: vec![BoneTransform::IDENTITY.rotation; bones],
            scales: vec![BoneTransform::IDENTITY.scale; bones],
        }
    }

    /// The number of bones.
    #[must_use]
    pub fn len(&self) -> usize {
        self.translations.len()
    }

    /// Whether the pose has no bones.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.translations.is_empty()
    }

    /// The translations, in bone order.
    #[must_use]
    pub fn translations(&self) -> &[[f32; 3]] {
        &self.translations
    }

    /// The rotations (x, y, z, w), in bone order.
    #[must_use]
    pub fn rotations(&self) -> &[[f32; 4]] {
        &self.rotations
    }

    /// The scales, in bone order.
    #[must_use]
    pub fn scales(&self) -> &[[f32; 3]] {
        &self.scales
    }

    /// The transform of `bone`, or `None` past the last bone.
    #[must_use]
    pub fn bone(&self, bone: usize) -> Option<BoneTransform> {
        Some(BoneTransform {
            translation: *self.translations.get(bone)?,
            rotation: *self.rotations.get(bone)?,
            scale: *self.scales.get(bone)?,
        })
    }

    /// Sets the transform of `bone`; returns `false` (and changes nothing) past the last bone.
    pub fn set_bone(&mut self, bone: usize, transform: BoneTransform) -> bool {
        let (Some(t), Some(r), Some(s)) = (
            self.translations.get_mut(bone),
            self.rotations.get_mut(bone),
            self.scales.get_mut(bone),
        ) else {
            return false;
        };
        *t = transform.translation;
        *r = transform.rotation;
        *s = transform.scale;
        true
    }

    /// Copies `other` into this pose without allocating when both have the same length.
    pub(crate) fn copy_from(&mut self, other: &Self) {
        self.translations.clone_from(&other.translations);
        self.rotations.clone_from(&other.rotations);
        self.scales.clone_from(&other.scales);
    }

    /// The bones the pose's storage holds without growing.
    pub(crate) fn capacity(&self) -> usize {
        self.translations.capacity() + self.rotations.capacity() + self.scales.capacity()
    }

    pub(crate) fn translations_mut(&mut self) -> &mut [[f32; 3]] {
        &mut self.translations
    }

    pub(crate) fn rotations_mut(&mut self) -> &mut [[f32; 4]] {
        &mut self.rotations
    }

    pub(crate) fn scales_mut(&mut self) -> &mut [[f32; 3]] {
        &mut self.scales
    }
}
