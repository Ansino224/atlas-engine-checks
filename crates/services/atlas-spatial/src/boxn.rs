// fixed-constants: huge finite inverse for rays parallel to an axis
//! Axis-aligned box in any dimension.

// The loops walk the `D` dimensions of several arrays at once.
#![expect(
    clippy::needless_range_loop,
    reason = "The loops walk the `D` dimensions of several arrays at once"
)]

use atlas_math::Real;

/// Axis-aligned box in `D` dimensions. The bounds are inclusive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxN<const D: usize> {
    /// Minimum corner.
    pub min: [Real; D],
    /// Maximum corner.
    pub max: [Real; D],
}

impl<const D: usize> BoxN<D> {
    /// Creates a box between any two corners (sorted axis by axis).
    #[must_use]
    pub fn new(a: [Real; D], b: [Real; D]) -> Self {
        let (mut min, mut max) = (a, b);
        for i in 0..D {
            if a[i] > b[i] {
                min[i] = b[i];
                max[i] = a[i];
            }
        }
        Self { min, max }
    }

    /// Creates a zero-volume box at a point.
    #[must_use]
    pub fn from_point(p: [Real; D]) -> Self {
        Self { min: p, max: p }
    }

    /// Creates a box with that center and that half-extent per axis.
    #[must_use]
    pub fn from_center_half(center: [Real; D], half: [Real; D]) -> Self {
        let mut a = center;
        let mut b = center;
        for i in 0..D {
            a[i] -= half[i];
            b[i] += half[i];
        }
        Self::new(a, b)
    }

    /// Returns the center of the box.
    #[must_use]
    pub fn center(&self) -> [Real; D] {
        let mut c = self.min;
        for i in 0..D {
            c[i] = (self.min[i] + self.max[i]) * 0.5;
        }
        c
    }

    /// Returns whether the point is inside or on the boundary.
    #[must_use]
    pub fn contains_point(&self, p: [Real; D]) -> bool {
        (0..D).all(|i| p[i] >= self.min[i] && p[i] <= self.max[i])
    }

    /// Returns whether `other` lies entirely inside this box (touching the boundary counts).
    #[must_use]
    pub fn contains_box(&self, other: &Self) -> bool {
        (0..D).all(|i| self.min[i] <= other.min[i] && other.max[i] <= self.max[i])
    }

    /// Returns whether the boxes overlap or touch.
    #[must_use]
    pub fn intersects(&self, other: &Self) -> bool {
        (0..D).all(|i| self.min[i] <= other.max[i] && other.min[i] <= self.max[i])
    }

    /// Returns the smallest box containing both.
    #[must_use]
    pub fn union(&self, other: &Self) -> Self {
        let (mut min, mut max) = (self.min, self.max);
        for i in 0..D {
            min[i] = min[i].min(other.min[i]);
            max[i] = max[i].max(other.max[i]);
        }
        Self { min, max }
    }

    /// Returns the box grown by `margin` on every side.
    #[must_use]
    pub fn expanded(&self, margin: Real) -> Self {
        let (mut min, mut max) = (self.min, self.max);
        for i in 0..D {
            min[i] -= margin;
            max[i] += margin;
        }
        Self { min, max }
    }

    /// Returns the squared distance from the point to the box (0 if inside).
    #[must_use]
    pub fn distance_sq_to_point(&self, p: [Real; D]) -> Real {
        let mut total = 0.0;
        for i in 0..D {
            let d = (self.min[i] - p[i]).max(p[i] - self.max[i]).max(0.0);
            total += d * d;
        }
        total
    }

    /// Returns the axis of greatest extent (the first one on a tie).
    #[must_use]
    pub fn longest_axis(&self) -> usize {
        let mut best = 0;
        for i in 1..D {
            if self.max[i] - self.min[i] > self.max[best] - self.min[best] {
                best = i;
            }
        }
        best
    }

    /// Returns the distance along the ray until it enters the box (0 if the origin is inside),
    /// or `None` if it does not touch it before `max_t`. A zero direction never hits.
    #[must_use]
    pub fn ray_enter(&self, origin: [Real; D], dir: [Real; D], max_t: Real) -> Option<Real> {
        Ray::new(origin, dir).enter(self, max_t)
    }
}

/// Prepared ray: the inverse direction and the parallel axes are computed once, to test many
/// boxes with the same ray.
#[derive(Clone, Copy, Debug)]
pub struct Ray<const D: usize> {
    pub(crate) origin: [Real; D],
    pub(crate) inv: [Real; D],
    pub(crate) moving: bool,
}

/// Inverse used for axes parallel to the ray: huge but finite, so that a `NaN` (0 times
/// infinity) never appears and the comparisons compile to a single instruction. `1e150` in f64;
/// in f32 (`precision-f32`), where `1e150` is out of range, `1e20`, so the inverse times any
/// distance up to `1e18` stays finite.
// fixed: one value per precision; the f64 one is unchanged since the BVH was written
const PARALLEL_INVERSE: Real = if Real::MAX_EXP > f32::MAX_EXP {
    1e150_f64 as Real
} else {
    1e20_f64 as Real
};

#[inline]
pub(crate) fn larger(a: Real, b: Real) -> Real {
    if a > b {
        a
    } else {
        b
    }
}

#[inline]
pub(crate) fn smaller(a: Real, b: Real) -> Real {
    if a < b {
        a
    } else {
        b
    }
}

impl<const D: usize> Ray<D> {
    /// Prepares a ray. The direction need not be unit length; a zero one never hits anything.
    #[must_use]
    pub fn new(origin: [Real; D], dir: [Real; D]) -> Self {
        let mut inv = [PARALLEL_INVERSE; D];
        let mut moving = false;
        for i in 0..D {
            if dir[i].abs() > Real::MIN_POSITIVE {
                inv[i] = 1.0 / dir[i];
                moving = true;
            }
        }
        Self {
            origin,
            inv,
            moving,
        }
    }

    /// Entry and exit of the ray in the box: `(t_near, t_far)`, with `t_near <= t_far` if it hits.
    ///
    /// Branch-free per axis: an axis parallel to the ray has a huge inverse, which leaves it
    /// unbounded if the origin is inside the slab and out of reach if it is outside. Avoiding
    /// unpredictable branches and the `NaN` handling of `f64::min` and `f64::max` is what makes
    /// the tree traversal fast.
    #[inline]
    fn slab(&self, b: &BoxN<D>, max_t: Real) -> (Real, Real) {
        let mut t_near: Real = 0.0;
        let mut t_far = max_t;
        for i in 0..D {
            let t1 = (b.min[i] - self.origin[i]) * self.inv[i];
            let t2 = (b.max[i] - self.origin[i]) * self.inv[i];
            t_near = larger(t_near, smaller(t1, t2));
            t_far = smaller(t_far, larger(t1, t2));
        }
        (t_near, t_far)
    }

    /// Returns the distance until the ray enters the box (0 if the origin is inside), or `None`
    /// if it does not touch it before `max_t`.
    #[inline]
    #[must_use]
    pub fn enter(&self, b: &BoxN<D>, max_t: Real) -> Option<Real> {
        let (t_near, t_far) = self.slab(b, max_t);
        (self.moving && t_near <= t_far).then_some(t_near)
    }

    /// Like [`Ray::enter`], but returns `Real::INFINITY` on a miss, without an `Option`: this is
    /// what the tree traversal uses, where comparing two distances is cheaper than two branches.
    #[inline]
    #[must_use]
    pub fn enter_or_infinity(&self, b: &BoxN<D>, max_t: Real) -> Real {
        let (t_near, t_far) = self.slab(b, max_t);
        if self.moving && t_near <= t_far {
            t_near
        } else {
            Real::INFINITY
        }
    }
}

#[cfg(test)]
#[path = "boxn_tests.rs"]
mod tests;
