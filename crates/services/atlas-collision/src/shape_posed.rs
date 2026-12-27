//! Shapes placed with a position and a rotation: bounds, point tests, rays, spans, ball sweeps
//! and overlaps with a box or a ball. A box is turned into its own frame, where the axis-aligned
//! code of [`crate::shape`] answers; a capsule is a segment with a radius and is answered in the
//! world. With the identity rotation every method gives exactly what the unrotated one gives.

use atlas_math::Real;
use atlas_spatial::BoxN;

use crate::geometry::{
    add_scaled, capsule_span, closest_on_segment, dot, segment_box_distance_sq, sub,
};
use crate::{Rotation, Shape};

/// The local axis a capsule runs along: y (axis 1), or axis 0 in one dimension.
pub(crate) const fn up_axis<const D: usize>() -> usize {
    if D > 1 {
        1
    } else {
        0
    }
}

/// The segment of a capsule in the world: its first end and the vector to the other end.
pub(crate) fn capsule_segment<const D: usize>(
    half_height: Real,
    position: &[Real; D],
    rotation: &Rotation<D>,
) -> ([Real; D], [Real; D]) {
    let up = rotation.axis(up_axis::<D>());
    let start = add_scaled(position, -half_height, &up);
    let mut along = up;
    for x in &mut along {
        *x *= 2.0 * half_height;
    }
    (start, along)
}

impl<const D: usize> Shape<D> {
    /// Returns the half extent per world axis of the box that holds the shape turned by
    /// `rotation` (for a box, the sum of its half extents projected on each world axis).
    #[must_use]
    pub fn half_extents(&self, rotation: &Rotation<D>) -> [Real; D] {
        let m = rotation.matrix();
        let mut out = [0.0; D];
        match *self {
            Self::Ball { radius } => out = [radius; D],
            Self::Box { half } => {
                for (i, o) in out.iter_mut().enumerate() {
                    for (j, h) in half.iter().enumerate() {
                        *o += m[i][j].abs() * h;
                    }
                }
            }
            Self::Capsule {
                half_height,
                radius,
            } => {
                for (i, o) in out.iter_mut().enumerate() {
                    *o = m[i][up_axis::<D>()].abs() * half_height + radius;
                }
            }
        }
        out
    }

    /// Returns the box that contains the shape placed at `position` and turned by `rotation`.
    #[must_use]
    pub fn aabb_posed(&self, position: [Real; D], rotation: &Rotation<D>) -> BoxN<D> {
        BoxN::from_center_half(position, self.half_extents(rotation))
    }

    /// Returns whether the point is inside the placed shape or on its surface.
    #[must_use]
    pub fn contains_point_posed(
        &self,
        position: [Real; D],
        rotation: &Rotation<D>,
        p: [Real; D],
    ) -> bool {
        match *self {
            Self::Capsule {
                half_height,
                radius,
            } => capsule_distance_sq(half_height, &sub(&position, &p), rotation) <= radius * radius,
            Self::Box { half } if !rotation.is_identity() => {
                let local = rotation.apply_inverse(sub(&p, &position));
                (0..D).all(|i| local[i].abs() <= half[i])
            }
            _ => self.contains_point(position, p),
        }
    }

    /// Like [`Shape::ray_cast`] for the shape placed at `position` and turned by `rotation`.
    #[must_use]
    pub fn ray_cast_posed(
        &self,
        position: [Real; D],
        rotation: &Rotation<D>,
        origin: [Real; D],
        dir: [Real; D],
        max_t: Real,
    ) -> Option<Real> {
        match self {
            Self::Capsule { .. } => self
                .ray_span_posed(position, rotation, origin, dir, max_t)
                .map(|(enter, _)| enter),
            Self::Box { .. } if !rotation.is_identity() => {
                let (o, d) = local_ray(position, rotation, origin, dir);
                self.ray_cast([0.0; D], o, d, max_t)
            }
            _ => self.ray_cast(position, origin, dir, max_t),
        }
    }

    /// Like [`Shape::ray_span`] for the shape placed at `position` and turned by `rotation`.
    #[must_use]
    pub fn ray_span_posed(
        &self,
        position: [Real; D],
        rotation: &Rotation<D>,
        origin: [Real; D],
        dir: [Real; D],
        max_t: Real,
    ) -> Option<(Real, Real)> {
        match *self {
            Self::Capsule {
                half_height,
                radius,
            } => {
                let from = sub(&position, &origin);
                let (start, along) = capsule_segment(half_height, &from, rotation);
                let (t1, t2) = capsule_span(&start, &along, radius, &[0.0; D], &dir)?;
                let enter = t1.max(0.0);
                (t2 >= 0.0 && enter <= max_t).then_some((enter, t2))
            }
            Self::Box { .. } if !rotation.is_identity() => {
                let (o, d) = local_ray(position, rotation, origin, dir);
                self.ray_span([0.0; D], o, d, max_t)
            }
            _ => self.ray_span(position, origin, dir, max_t),
        }
    }

    /// The unit normal of the shape turned by `rotation` at a point of its surface, told from its
    /// centre. On an edge of a box it is that of one of the faces; at the core of a ball or a
    /// capsule, which has none, it is zero.
    #[must_use]
    pub fn normal_at(&self, rotation: &Rotation<D>, point: [Real; D]) -> [Real; D] {
        let half_height = match *self {
            Self::Box { half } => {
                let local = rotation.apply_inverse(point);
                let mut face = (Real::NEG_INFINITY, [0.0; D]);
                for (i, (x, h)) in local.iter().zip(&half).enumerate() {
                    if x.abs() - h > face.0 {
                        let side = x.signum();
                        face = (x.abs() - h, rotation.axis(i).map(|a| a * side));
                    }
                }
                return face.1;
            }
            Self::Ball { .. } => 0.0,
            Self::Capsule { half_height, .. } => half_height,
        };
        let away = from_core(half_height, &sub(&[0.0; D], &point), rotation).map(|x| 0.0 - x);
        let length = dot(&away, &away).sqrt();
        if length > 0.0 {
            away.map(|x| x / length)
        } else {
            away
        }
    }

    /// Like [`Shape::sweep_ball`] for the shape placed at `position` and turned by `rotation`.
    #[must_use]
    pub fn sweep_ball_posed(
        &self,
        position: [Real; D],
        rotation: &Rotation<D>,
        origin: [Real; D],
        dir: [Real; D],
        radius: Real,
        max_t: Real,
    ) -> Option<Real> {
        match *self {
            Self::Capsule {
                half_height,
                radius: r,
            } => Self::capsule(half_height, r + radius.abs())
                .ray_cast_posed(position, rotation, origin, dir, max_t),
            Self::Box { .. } if !rotation.is_identity() => {
                let (o, d) = local_ray(position, rotation, origin, dir);
                self.sweep_ball([0.0; D], o, d, radius, max_t)
            }
            _ => self.sweep_ball(position, origin, dir, radius, max_t),
        }
    }

    /// Returns whether the placed shape touches the axis-aligned box `area` (touching counts).
    #[must_use]
    pub fn overlaps_box_posed(
        &self,
        position: [Real; D],
        rotation: &Rotation<D>,
        area: &BoxN<D>,
    ) -> bool {
        match *self {
            Self::Ball { radius } => area.distance_sq_to_point(position) <= radius * radius,
            Self::Box { half } => {
                if rotation.is_identity() {
                    return self.aabb(position).intersects(area);
                }
                let centre = area.center();
                let area_half = half_of(area);
                crate::contact_posed::box_overlap(
                    (&half, &position, rotation),
                    (&area_half, &centre, &Rotation::identity()),
                )
                .is_some()
            }
            Self::Capsule {
                half_height,
                radius,
            } => {
                let from = sub(&position, &area.center());
                let (start, along) = capsule_segment(half_height, &from, rotation);
                let (sq, _) = segment_box_distance_sq(&start, &along, &half_of(area));
                sq <= radius * radius
            }
        }
    }

    /// Returns whether the placed shape touches the ball `(centre, radius)` (touching counts).
    #[must_use]
    pub fn overlaps_ball_posed(
        &self,
        position: [Real; D],
        rotation: &Rotation<D>,
        centre: [Real; D],
        radius: Real,
    ) -> bool {
        match *self {
            Self::Ball { radius: own } => {
                let d = sub(&position, &centre);
                let reach = radius + own;
                dot(&d, &d) <= reach * reach
            }
            Self::Box { half } => {
                let local_box = if rotation.is_identity() {
                    self.aabb(position).distance_sq_to_point(centre)
                } else {
                    BoxN::from_center_half([0.0; D], half)
                        .distance_sq_to_point(rotation.apply_inverse(sub(&centre, &position)))
                };
                local_box <= radius * radius
            }
            Self::Capsule {
                half_height,
                radius: own,
            } => {
                let reach = radius + own;
                capsule_distance_sq(half_height, &sub(&position, &centre), rotation)
                    <= reach * reach
            }
        }
    }
}

/// The squared distance from the core of a capsule at `from` to where `from` is told from.
fn capsule_distance_sq<const D: usize>(
    half_height: Real,
    from: &[Real; D],
    rotation: &Rotation<D>,
) -> Real {
    let q = from_core(half_height, from, rotation);
    dot(&q, &q)
}

/// The point of the core of a capsule at `from` nearest to where `from` is told from.
fn from_core<const D: usize>(
    half_height: Real,
    from: &[Real; D],
    rotation: &Rotation<D>,
) -> [Real; D] {
    let (start, along) = capsule_segment(half_height, from, rotation);
    let nearest = closest_on_segment(&start, &along, &[0.0; D]);
    add_scaled(&start, nearest, &along)
}

/// Half the size of a box on each axis.
fn half_of<const D: usize>(area: &BoxN<D>) -> [Real; D] {
    let mut half = [0.0; D];
    for (h, (lo, hi)) in half.iter_mut().zip(area.min.iter().zip(&area.max)) {
        *h = 0.5 * (hi - lo);
    }
    half
}

/// The ray in the frame of a shape placed at `position` and turned by `rotation` (the parameter
/// `t` is the same in both frames: a rotation keeps lengths).
fn local_ray<const D: usize>(
    position: [Real; D],
    rotation: &Rotation<D>,
    origin: [Real; D],
    dir: [Real; D],
) -> ([Real; D], [Real; D]) {
    (
        rotation.apply_inverse(sub(&origin, &position)),
        rotation.apply_inverse(dir),
    )
}

#[cfg(test)]
#[path = "shape_posed_tests.rs"]
mod tests;
