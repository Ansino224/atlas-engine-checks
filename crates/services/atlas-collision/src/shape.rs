//! Convex shapes (balls, boxes and capsules) and colliders, which place a shape with a
//! position and a rotation.

// The loops walk the `D` dimensions of several arrays at once.

use atlas_math::Real;
use atlas_spatial::BoxN;

use crate::Rotation;

/// Convex shape, defined relative to the collider center in the collider's own frame (the
/// collider's rotation turns it; the methods without `_posed` take no rotation).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape<const D: usize> {
    /// Ball (circle in 2D, sphere in 3D).
    Ball {
        /// Radius.
        radius: Real,
    },
    /// Box (axis-aligned in its own frame).
    Box {
        /// Half extent per axis.
        half: [Real; D],
    },
    /// Capsule: the points within `radius` of a segment that runs along the local up axis
    /// (axis 1, or axis 0 in 1D) from `-half_height` to `half_height`.
    Capsule {
        /// Half the length of the segment.
        half_height: Real,
        /// Radius around the segment.
        radius: Real,
    },
}

impl<const D: usize> Shape<D> {
    /// Creates a ball of that radius (the sign is ignored).
    #[must_use]
    pub fn ball(radius: Real) -> Self {
        Self::Ball {
            radius: radius.abs(),
        }
    }

    /// Creates a box with that half extent per axis (the sign is ignored).
    #[must_use]
    pub fn cuboid(half: [Real; D]) -> Self {
        let mut half = half;
        for h in &mut half {
            *h = h.abs();
        }
        Self::Box { half }
    }

    /// Creates a capsule along the local up axis: a segment of half length `half_height` and
    /// a `radius` around it (the signs are ignored).
    #[must_use]
    pub fn capsule(half_height: Real, radius: Real) -> Self {
        Self::Capsule {
            half_height: half_height.abs(),
            radius: radius.abs(),
        }
    }

    /// Returns the box that contains the shape placed at `position`.
    #[must_use]
    pub fn aabb(&self, position: [Real; D]) -> BoxN<D> {
        match self {
            Self::Ball { radius } => BoxN::from_center_half(position, [*radius; D]),
            Self::Box { half } => BoxN::from_center_half(position, *half),
            Self::Capsule { .. } => self.aabb_posed(position, &Rotation::identity()),
        }
    }

    /// Returns the largest half extent on any axis.
    #[must_use]
    pub fn max_half_extent(&self) -> Real {
        match self {
            Self::Ball { radius } => *radius,
            Self::Box { half } => half.iter().copied().fold(0.0, Real::max),
            Self::Capsule {
                half_height,
                radius,
            } => half_height + radius,
        }
    }

    /// Returns whether the point is inside the shape or on its surface.
    #[must_use]
    pub fn contains_point(&self, position: [Real; D], p: [Real; D]) -> bool {
        match self {
            Self::Ball { radius } => {
                let mut sq = 0.0;
                for i in 0..D {
                    let d = p[i] - position[i];
                    sq += d * d;
                }
                sq <= radius * radius
            }
            Self::Box { .. } => self.aabb(position).contains_point(p),
            Self::Capsule { .. } => self.contains_point_posed(position, &Rotation::identity(), p),
        }
    }

    /// Returns the distance along the ray until it touches the shape (0 if the origin is inside),
    /// or `None` if it does not touch it before `max_t`. The direction need not be unit length; a
    /// zero direction never hits.
    #[must_use]
    pub fn ray_cast(
        &self,
        position: [Real; D],
        origin: [Real; D],
        dir: [Real; D],
        max_t: Real,
    ) -> Option<Real> {
        match self {
            Self::Box { .. } => self.aabb(position).ray_enter(origin, dir, max_t),
            Self::Capsule { .. } => {
                self.ray_cast_posed(position, &Rotation::identity(), origin, dir, max_t)
            }
            Self::Ball { radius } => {
                let (mut a, mut b, mut c) = (0.0, 0.0, -radius * radius);
                for i in 0..D {
                    let oc = origin[i] - position[i];
                    a += dir[i] * dir[i];
                    b += dir[i] * oc;
                    c += oc * oc;
                }
                if c <= 0.0 {
                    return Some(0.0);
                }
                if a <= Real::MIN_POSITIVE {
                    return None;
                }
                let discriminant = b * b - a * c;
                if b >= 0.0 || discriminant < 0.0 {
                    return None;
                }
                let t = (-b - discriminant.sqrt()) / a;
                (t <= max_t).then_some(t)
            }
        }
    }
}

impl<const D: usize> Shape<D> {
    /// Returns where the ray enters and leaves the shape, `(enter, exit)` in units of `dir`, or
    /// `None` if it does not touch it before `max_t`. `enter` is 0 if the origin is inside (and is
    /// what [`Shape::ray_cast`] returns); `exit` is not limited by `max_t`. A shape behind the
    /// origin, a zero direction and a ray that only grazes nothing give `None`.
    #[must_use]
    pub fn ray_span(
        &self,
        position: [Real; D],
        origin: [Real; D],
        dir: [Real; D],
        max_t: Real,
    ) -> Option<(Real, Real)> {
        match self {
            Self::Box { half } => {
                let (mut near, mut far): (Real, Real) = (0.0, Real::INFINITY);
                for i in 0..D {
                    let (lo, hi) = (position[i] - half[i], position[i] + half[i]);
                    if dir[i].abs() <= Real::MIN_POSITIVE {
                        if origin[i] < lo || origin[i] > hi {
                            return None;
                        }
                        continue;
                    }
                    let (t1, t2) = ((lo - origin[i]) / dir[i], (hi - origin[i]) / dir[i]);
                    near = near.max(t1.min(t2));
                    far = far.min(t1.max(t2));
                }
                let moving = dir.iter().any(|d| d.abs() > Real::MIN_POSITIVE);
                (moving && near <= far && near <= max_t).then_some((near, far))
            }
            Self::Ball { radius } => {
                let (mut a, mut b, mut c) = (0.0, 0.0, -radius * radius);
                for i in 0..D {
                    let oc = origin[i] - position[i];
                    a += dir[i] * dir[i];
                    b += dir[i] * oc;
                    c += oc * oc;
                }
                if a <= Real::MIN_POSITIVE {
                    return None;
                }
                let discriminant = b * b - a * c;
                if discriminant < 0.0 {
                    return None;
                }
                let root = discriminant.sqrt();
                let (t1, t2) = ((-b - root) / a, (-b + root) / a);
                let enter = t1.max(0.0);
                (t2 >= 0.0 && enter <= max_t).then_some((enter, t2))
            }
            Self::Capsule { .. } => {
                self.ray_span_posed(position, &Rotation::identity(), origin, dir, max_t)
            }
        }
    }

    /// Returns the time (in units of `dir`) at which a ball of `radius` travelling from `origin`
    /// touches this shape placed at `position`, or `None` if it does not touch it before `max_t`.
    /// Returns 0 if they already touch. It is exact: against a box it uses the rounded border,
    /// not the expanded box.
    #[must_use]
    pub fn sweep_ball(
        &self,
        position: [Real; D],
        origin: [Real; D],
        dir: [Real; D],
        radius: Real,
        max_t: Real,
    ) -> Option<Real> {
        let radius = radius.abs();
        let half = match self {
            Self::Ball { radius: r } => {
                return Self::ball(r + radius).ray_cast(position, origin, dir, max_t);
            }
            Self::Box { half } => half,
            Self::Capsule {
                half_height,
                radius: r,
            } => {
                return Self::capsule(*half_height, r + radius)
                    .ray_cast(position, origin, dir, max_t);
            }
        };
        let shape_box = self.aabb(position);
        // Distance from the ball to the box minus its radius: convex along the ray.
        let gap = |t: Real| {
            let mut p = origin;
            for i in 0..D {
                p[i] = dir[i] * t + origin[i];
            }
            shape_box.distance_sq_to_point(p).sqrt() - radius
        };
        if gap(0.0) <= 0.0 {
            return Some(0.0);
        }
        // Entry and exit of the box expanded by the radius: outside that span there is no contact.
        let entry = BoxN::from_center_half(position, half.map(|h| h + radius))
            .ray_enter(origin, dir, max_t)?;
        let mut exit = max_t;
        for i in 0..D {
            if dir[i] != 0.0 {
                let reach = half[i] + radius;
                let rel = origin[i] - position[i];
                let far = if dir[i] > 0.0 {
                    (reach - rel) / dir[i]
                } else {
                    (-reach - rel) / dir[i]
                };
                exit = exit.min(far);
            }
        }
        if exit < entry {
            return None;
        }
        let tolerance = 1e-12 * (radius + half.iter().copied().fold(0.0, Real::max)).max(1.0);
        if gap(entry) <= tolerance {
            return Some(entry);
        }
        // Minimum of the convex function over [entry, exit] and, if it penetrates, the first zero
        // crossing.
        let (mut lo, mut hi) = (entry, exit);
        for _ in 0..100 {
            let a = lo + (hi - lo) / 3.0;
            let b = hi - (hi - lo) / 3.0;
            if gap(a) < gap(b) {
                hi = b;
            } else {
                lo = a;
            }
        }
        let lowest = 0.5 * (lo + hi);
        if gap(lowest) > tolerance {
            return None;
        }
        let (mut outside, mut inside) = (entry, lowest);
        for _ in 0..100 {
            let mid = 0.5 * (outside + inside);
            if gap(mid) > 0.0 {
                outside = mid;
            } else {
                inside = mid;
            }
        }
        Some(inside)
    }
}

/// A shape placed in the world, with its identifier, rotation, layers and mask.
///
/// The fields a ray against a ball reads (shape, position, id, layers, sensor) come first and
/// the rotation last (`repr(C)` keeps that order), so the rotation adds no memory traffic to
/// the batched rays of a world of balls.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Collider<const D: usize> {
    /// Shape.
    pub shape: Shape<D>,
    /// Center position.
    pub position: [Real; D],
    /// Identifier, unique within its world.
    pub id: u32,
    /// Layers it belongs to (a bit mask).
    pub layers: u32,
    /// Layers it interacts with.
    pub mask: u32,
    /// The material, a number the game gives meaning to (what a ray does when it crosses the
    /// collider: see [`crate::SurfaceTable`]); 0 by default.
    pub material: u32,
    /// A sensor detects overlaps but does not generate solid contacts.
    pub sensor: bool,
    /// A fixed collider never moves while the world runs (a wall, the ground). Two fixed
    /// colliders never make a pair with each other, and the broad phase keeps them in a tree
    /// that is built once. Moving one anyway is allowed and is seen, at the cost of rebuilding
    /// that tree.
    pub fixed: bool,
    /// Rotation of the shape about its center (the identity by default).
    pub rotation: Rotation<D>,
}

impl<const D: usize> Collider<D> {
    /// Creates a solid collider on layer 1 that interacts with all layers.
    #[must_use]
    pub fn new(id: u32, shape: Shape<D>, position: [Real; D]) -> Self {
        Self {
            id,
            shape,
            position,
            rotation: Rotation::identity(),
            layers: 1,
            mask: u32::MAX,
            sensor: false,
            material: 0,
            fixed: false,
        }
    }

    /// Sets the rotation (see [`Rotation`]).
    #[must_use]
    pub fn rotated(mut self, rotation: Rotation<D>) -> Self {
        self.rotation = rotation;
        self
    }

    /// Returns the box that contains the collider, rotation included.
    #[must_use]
    pub fn aabb(&self) -> BoxN<D> {
        self.shape.aabb_posed(self.position, &self.rotation)
    }

    /// Returns the largest half extent of [`Collider::aabb`] on any axis.
    #[must_use]
    pub fn max_half_extent(&self) -> Real {
        self.shape
            .half_extents(&self.rotation)
            .iter()
            .copied()
            .fold(0.0, Real::max)
    }

    /// Sets the material.
    #[must_use]
    pub fn material(mut self, material: u32) -> Self {
        self.material = material;
        self
    }

    /// Sets the layers it belongs to.
    #[must_use]
    pub fn layers(mut self, layers: u32) -> Self {
        self.layers = layers;
        self
    }

    /// Sets the layers it interacts with.
    #[must_use]
    pub fn mask(mut self, mask: u32) -> Self {
        self.mask = mask;
        self
    }

    /// Marks it as fixed (see [`Collider::fixed`]).
    #[must_use]
    pub fn fixed(mut self) -> Self {
        self.fixed = true;
        self
    }

    /// Turns it into a sensor.
    #[must_use]
    pub fn sensor(mut self) -> Self {
        self.sensor = true;
        self
    }

    /// Returns whether position and size are finite numbers (and the size is not negative).
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let size_ok = match self.shape {
            Shape::Ball { radius } => radius.is_finite() && radius >= 0.0,
            Shape::Box { half } => half.iter().all(|h| h.is_finite() && *h >= 0.0),
            Shape::Capsule {
                half_height,
                radius,
            } => [half_height, radius]
                .iter()
                .all(|x| x.is_finite() && *x >= 0.0),
        };
        size_ok && self.position.iter().all(|p| p.is_finite())
    }

    /// Returns whether the two colliders see each other: each one belongs to a layer in the
    /// other's mask.
    #[must_use]
    pub fn interacts_with(&self, other: &Self) -> bool {
        self.layers & other.mask != 0 && other.layers & self.mask != 0
    }
}

#[cfg(test)]
#[path = "shape_tests.rs"]
mod tests;
