//! Ray and its intersection with boxes.

use crate::{Aabb, Real, Vec3};

/// Ray with an origin and a normalized direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    /// Starting point.
    pub origin: Vec3,
    /// Unit direction (or zero if created from a zero vector).
    pub dir: Vec3,
}

impl Ray {
    /// Creates a ray and normalizes the direction; a zero direction yields a ray that never
    /// hits.
    #[must_use]
    pub fn new(origin: Vec3, dir: Vec3) -> Self {
        Self {
            origin,
            dir: dir.normalize_or_zero(),
        }
    }

    /// Returns the point at distance `t` from the origin.
    #[must_use]
    pub fn at(&self, t: Real) -> Vec3 {
        self.origin + self.dir * t
    }

    /// Returns the entry distance to the box (`0` if the origin is inside) or `None` on a miss.
    /// The faces, edges and corners belong to the box, also for a ray that runs along them.
    #[must_use]
    pub fn hit_aabb(&self, b: &Aabb) -> Option<Real> {
        if self.dir == Vec3::ZERO {
            return None;
        }
        let (mut near, mut far): (Real, Real) = (0.0, Real::INFINITY);
        for axis in 0..3 {
            let (origin, dir) = (self.origin[axis], self.dir[axis]);
            let (min, max) = (b.min[axis], b.max[axis]);
            if dir == 0.0 {
                // It never leaves this slab or never enters it: no distance answers (0 / 0).
                if origin < min || origin > max {
                    return None;
                }
                continue;
            }
            let (t1, t2) = ((min - origin) / dir, (max - origin) / dir);
            near = near.max(t1.min(t2));
            far = far.min(t1.max(t2));
        }
        (far >= near).then_some(near)
    }
}

#[cfg(test)]
mod tests {
    use super::Ray;
    use crate::{Aabb, Vec3};

    fn cube() -> Aabb {
        Aabb::from_center_half(Vec3::new(5.0, 0.0, 0.0), Vec3::splat(1.0))
    }

    #[test]
    fn new_normalizes_direction() {
        let r = Ray::new(Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0));
        assert!((r.dir.length() - 1.0).abs() < 1e-6);
        assert_eq!(r.at(3.0), Vec3::new(3.0, 0.0, 0.0));
    }

    #[test]
    fn hits_box_ahead() {
        let r = Ray::new(Vec3::ZERO, Vec3::X);
        let t = r.hit_aabb(&cube()).expect("must hit");
        assert!((t - 4.0).abs() < 1e-6);
    }

    #[test]
    fn misses_box_behind_and_aside() {
        assert!(Ray::new(Vec3::ZERO, -Vec3::X).hit_aabb(&cube()).is_none());
        assert!(Ray::new(Vec3::new(0.0, 5.0, 0.0), Vec3::X)
            .hit_aabb(&cube())
            .is_none());
    }

    #[test]
    fn origin_inside_returns_zero() {
        let r = Ray::new(Vec3::new(5.0, 0.0, 0.0), Vec3::Y);
        assert_eq!(r.hit_aabb(&cube()), Some(0.0));
    }

    #[test]
    fn a_ray_along_a_face_hits_and_one_beside_it_does_not() {
        // The box is closed: its faces, edges and corners are in it, whichever way the ray runs.
        let (min, max) = (cube().min, cube().max);
        for y in [min.y, 0.5, max.y] {
            for z in [min.z, 0.0, max.z] {
                let along = Ray::new(Vec3::new(0.0, y, z), Vec3::X);
                assert_eq!(along.hit_aabb(&cube()), Some(4.0), "{y} {z}");
                let minus = Ray::new(Vec3::new(0.0, y, z), Vec3::new(1.0, -0.0, -0.0));
                assert_eq!(minus.hit_aabb(&cube()), Some(4.0), "{y} {z}");
                let back = Ray::new(Vec3::new(10.0, y, z), Vec3::NEG_X);
                assert_eq!(back.hit_aabb(&cube()), Some(4.0), "{y} {z}");
            }
        }
        for (y, z) in [(1.001, 0.0), (-1.001, 1.0), (1.0, 1.001), (0.0, -1.001)] {
            let beside = Ray::new(Vec3::new(0.0, y, z), Vec3::X);
            assert_eq!(beside.hit_aabb(&cube()), None, "{y} {z}");
        }
    }

    #[test]
    fn a_slanted_ray_hits_at_the_last_face_it_enters_before_the_first_it_leaves() {
        // The components are powers of two, so every distance is exact.
        let hit = |origin: Vec3, dir: Vec3| Ray { origin, dir }.hit_aabb(&cube());
        let up = Vec3::new(0.5, 0.25, 0.0);
        // Between the x faces from 8 to 12; between the y faces from 6, from 10 and from 13.
        assert_eq!(hit(Vec3::new(0.0, -2.5, 0.0), up), Some(8.0));
        assert_eq!(hit(Vec3::new(0.0, -3.5, 0.0), up), Some(10.0));
        assert_eq!(hit(Vec3::new(0.0, -4.25, 0.0), up), None);
        // The same from the other side.
        assert_eq!(hit(Vec3::new(10.0, 2.5, 0.0), -up), Some(8.0));
        assert_eq!(hit(Vec3::new(10.0, 3.5, 0.0), -up), Some(10.0));
        assert_eq!(hit(Vec3::new(10.0, 4.25, 0.0), -up), None);
    }

    #[test]
    fn a_flat_box_is_hit_from_its_own_plane() {
        let floor = Aabb::from_center_half(Vec3::ZERO, Vec3::new(2.0, 0.0, 2.0));
        let along = Ray::new(Vec3::new(-5.0, 0.0, 0.0), Vec3::X);
        assert_eq!(along.hit_aabb(&floor), Some(3.0));
        let down = Ray::new(Vec3::new(2.0, 3.0, -2.0), Vec3::NEG_Y);
        assert_eq!(down.hit_aabb(&floor), Some(3.0));
    }

    #[test]
    fn zero_direction_never_hits() {
        let r = Ray::new(Vec3::ZERO, Vec3::ZERO);
        assert!(r.hit_aabb(&cube()).is_none());
    }
}
