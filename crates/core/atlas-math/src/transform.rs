//! Position, rotation and scale transform.

use crate::{Mat4, Quat, Vec3};

/// Translation, rotation and scale transform (scale must be non-zero).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    /// Translation.
    pub translation: Vec3,
    /// Rotation.
    pub rotation: Quat,
    /// Per-axis scale.
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }
}

impl Transform {
    /// Returns the equivalent matrix.
    #[must_use]
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }

    /// Maps a point from local space to parent space.
    #[must_use]
    pub fn transform_point(&self, p: Vec3) -> Vec3 {
        self.rotation * (self.scale * p) + self.translation
    }

    /// Maps a point from parent space to local space.
    #[must_use]
    pub fn inverse_transform_point(&self, p: Vec3) -> Vec3 {
        (self.rotation.inverse() * (p - self.translation)) / self.scale
    }
}

#[cfg(test)]
mod tests {
    use super::Transform;
    use crate::{Quat, Vec3};

    fn sample() -> Transform {
        Transform {
            translation: Vec3::new(1.0, 2.0, 3.0),
            rotation: Quat::from_rotation_y(0.7),
            scale: Vec3::new(2.0, 2.0, 2.0),
        }
    }

    #[test]
    fn default_is_identity() {
        let p = Vec3::new(4.0, -5.0, 6.0);
        assert_eq!(Transform::default().transform_point(p), p);
    }

    #[test]
    fn inverse_undoes_transform() {
        let t = sample();
        let p = Vec3::new(0.3, -1.2, 5.0);
        let back = t.inverse_transform_point(t.transform_point(p));
        assert!((back - p).length() < 1e-5);
    }

    #[test]
    fn matrix_agrees_with_transform_point() {
        let t = sample();
        let p = Vec3::new(1.0, 1.0, 1.0);
        assert!((t.matrix().transform_point3(p) - t.transform_point(p)).length() < 1e-5);
    }
}
