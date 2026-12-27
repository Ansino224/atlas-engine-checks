//! Axis-aligned bounding box.

use crate::Vec3;

/// Axis-aligned box defined by its minimum and maximum corners.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    /// Corner with the smallest coordinates.
    pub min: Vec3,
    /// Corner with the largest coordinates.
    pub max: Vec3,
}

impl Aabb {
    /// Creates the box containing both points, in either order.
    #[must_use]
    pub fn new(a: Vec3, b: Vec3) -> Self {
        Self {
            min: a.min(b),
            max: a.max(b),
        }
    }

    /// Creates a box from its center and half extents (absolute values are used).
    #[must_use]
    pub fn from_center_half(center: Vec3, half: Vec3) -> Self {
        let half = half.abs();
        Self {
            min: center - half,
            max: center + half,
        }
    }

    /// Returns the center of the box.
    #[must_use]
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// Returns the half extents of the box.
    #[must_use]
    pub fn half_extents(&self) -> Vec3 {
        (self.max - self.min) * 0.5
    }

    /// Returns whether the point is inside the box (the boundary counts as inside).
    #[must_use]
    pub fn contains_point(&self, p: Vec3) -> bool {
        p.cmpge(self.min).all() && p.cmple(self.max).all()
    }

    /// Returns whether the two boxes overlap or touch.
    #[must_use]
    pub fn intersects(&self, other: &Self) -> bool {
        self.min.cmple(other.max).all() && other.min.cmple(self.max).all()
    }

    /// Returns the smallest box containing both.
    #[must_use]
    pub fn union(&self, other: &Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Aabb;
    use crate::Vec3;

    fn unit() -> Aabb {
        Aabb::new(Vec3::new(1.0, 1.0, 1.0), Vec3::new(-1.0, -1.0, -1.0))
    }

    #[test]
    fn new_orders_corners() {
        let b = unit();
        assert_eq!(b.min, Vec3::new(-1.0, -1.0, -1.0));
        assert_eq!(b.max, Vec3::new(1.0, 1.0, 1.0));
    }

    #[test]
    fn center_and_half_extents_roundtrip() {
        let b = Aabb::from_center_half(Vec3::new(2.0, 0.0, -4.0), Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(b.center(), Vec3::new(2.0, 0.0, -4.0));
        assert_eq!(b.half_extents(), Vec3::new(1.0, 2.0, 3.0));
    }

    #[test]
    fn contains_point_includes_boundary() {
        let b = unit();
        assert!(b.contains_point(Vec3::ZERO));
        assert!(b.contains_point(Vec3::ONE));
        assert!(!b.contains_point(Vec3::new(1.1, 0.0, 0.0)));
    }

    #[test]
    fn intersects_and_union() {
        let a = unit();
        let near = Aabb::from_center_half(Vec3::new(1.5, 0.0, 0.0), Vec3::splat(1.0));
        let far = Aabb::from_center_half(Vec3::new(5.0, 0.0, 0.0), Vec3::splat(1.0));
        assert!(a.intersects(&near) && near.intersects(&a));
        assert!(!a.intersects(&far));
        let u = a.union(&far);
        assert_eq!(u.min, Vec3::new(-1.0, -1.0, -1.0));
        assert_eq!(u.max, Vec3::new(6.0, 1.0, 1.0));
    }
}
