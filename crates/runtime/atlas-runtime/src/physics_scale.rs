//! The scale of a body entity and of its parents on its colliders (L-runtime-19): a collider is
//! given the size and the place its entity is drawn with, as far as its shape can have them.
//!
//! | Shape | Scale | The collider |
//! |---|---|---|
//! | any | the same on every axis, mirrored or not | exact |
//! | `box`, `boxes` | another on each axis, a quarter turn of a parent, a mirror | exact |
//! | `sphere`, `capsule` | another on each axis | round still: the largest scale across it ([`Loss::Round`]) |
//! | any | a turn between two scales that are not uniform (a shear) | right angles kept, the edges as long as drawn and the longest where it is drawn ([`Loss::Sheared`]) |
//! | of a moving body | a parent whose scale is not uniform | the size at the making: it does not change as the body turns ([`Loss::Turning`]) |
//! | any | 0 along an axis | refused (`ATL-PHYS-0002`): a body with no size |
//!
//! The side of a one-way collider and the way a surface moves are turned and mirrored as they are
//! drawn; the surface keeps its speed (PH-14).
//!
//! With every scale 1 nothing is computed and the colliders are those of the components, bit for
//! bit. The capsule of a `CharacterController` is not scaled: its sizes are metres of the world,
//! as its speeds and steps are.

use atlas_core::{err, Result};
use atlas_ecs::{Entity, World};
use atlas_math::{Mat3, Quat, Real, Transform, Vec3};
use atlas_physics::errors::INVALID_VALUE;
use atlas_physics::{ColliderDesc, Shape};

use crate::physics_frame::{parent_scales, Frame};

/// The relative difference under which two sizes are the same and two axes square.
const SAME: Real = 1.0e-6; // fixed: far above the rounding of a chain of parents, far under what is seen

/// Why colliders follow their scale only in part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Loss {
    /// A sphere or a capsule under a scale that differs between its axes.
    Round,
    /// A shear: a scale that differs between axes, then a turn, then another scale.
    Sheared,
    /// A moving body under a parent whose scale differs between axes.
    Turning,
}

impl Loss {
    /// The reason, for `ATL-PHYS-0018`.
    pub(crate) fn text(self) -> &'static str {
        match self {
            Self::Round => {
                "a sphere or a capsule stays round, so it has the largest of the scales across it"
            }
            Self::Sheared => {
                "a turn under a parent whose scale is not uniform shears it, and a collider keeps its right angles"
            }
            Self::Turning => {
                "a moving body under a parent whose scale is not uniform keeps the size it was made with when it turns"
            }
        }
    }
}

/// What the scales of an entity and its parents do to its body frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Stretch {
    /// The same scale on every axis.
    Uniform(Real),
    /// Where the axes of the body frame go, in the body frame.
    Axes([Vec3; 3]),
}

/// A scale with one in place of each part that is not finite, as the repair of a body entity's
/// transform puts there.
fn finite_scale(scale: Vec3) -> Vec3 {
    Vec3::from_array(
        scale
            .to_array()
            .map(|s| if s.is_finite() { s } else { 1.0 }),
    )
}

/// The number all the axes of `scale` have.
fn uniform(scale: Vec3) -> Option<Real> {
    (scale == Vec3::splat(scale.x)).then_some(scale.x)
}

/// The scales of `entity` (`own` is its local one) and then of its parents, or `None` when every
/// one is 1: what its colliders are made with.
pub(crate) fn scales(world: &World, entity: Entity, own: Vec3) -> Option<Vec<Vec3>> {
    let mut out = vec![finite_scale(own)];
    out.extend(parent_scales(world, entity));
    out.iter().any(|s| *s != Vec3::ONE).then_some(out)
}

/// Whether a parent among `scales` (the entity's own first) has another scale on each axis, so
/// that a turn of the entity changes its size; a mirror alone does not.
pub(crate) fn uneven_parent(scales: &[Vec3]) -> bool {
    scales.iter().skip(1).any(|s| uniform(s.abs()).is_none())
}

impl Stretch {
    /// The stretch of `entity`, whose local transform is `local`; `None` when every scale is 1.
    pub(crate) fn of(world: &World, entity: Entity, local: &Transform) -> Option<Self> {
        let scales = scales(world, entity, local.scale)?;
        let own = *scales.first()?;
        if scales.iter().skip(1).all(|s| uniform(*s).is_some()) {
            // The turns of the parents do not matter under uniform scales.
            let above: Real = scales.iter().skip(1).map(|s| s.x).product();
            return Some(match uniform(own) {
                Some(k) => Self::Uniform(k * above),
                None => Self::Axes([Vec3::X, Vec3::Y, Vec3::Z].map(|axis| axis * own * above)),
            });
        }
        let frame = Frame::of(world, entity)?;
        let (_, turn) = frame.to_world(local);
        let back = turn.inverse();
        let local = Transform {
            scale: own,
            ..*local
        };
        Some(Self::Axes(
            [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| back * frame.vector_to_world(&local, axis)),
        ))
    }

    /// Gives `collider` the size and the place it has under this stretch, and why it could not
    /// have all of it.
    ///
    /// # Errors
    /// `ATL-PHYS-0002` for a scale that is 0 along an axis.
    pub(crate) fn apply(self, collider: &mut ColliderDesc) -> Result<Option<Loss>> {
        let fit = match self {
            Self::Uniform(k) => Fit::uniform(k),
            Self::Axes(axes) => Fit::of(axes, collider.rotation),
        };
        let smallest = fit.size.min_element();
        if smallest <= 0.0 {
            return Err(err!(
                INVALID_VALUE,
                what = "the scale of a collider (it is 0 along an axis)"
            ));
        }
        collider.position = self.point(collider.position);
        if let Some(turn) = fit.turn {
            collider.rotation = (collider.rotation * turn).normalize();
        }
        let even = fit.size.max_element() - smallest <= SAME * fit.size.max_element();
        collider.shape = fit.shape(&collider.shape, even);
        if let Some(one_way) = &mut collider.one_way {
            one_way.direction = fit.outward(one_way.direction);
        }
        collider.surface_velocity = fit.along(collider.surface_velocity);
        let round = matches!(collider.shape, Shape::Sphere { .. } | Shape::Capsule { .. });
        Ok(if fit.sheared {
            Some(Loss::Sheared)
        } else {
            (round && !even).then_some(Loss::Round)
        })
    }

    /// A point of the body frame under this stretch.
    pub(crate) fn point(self, p: Vec3) -> Vec3 {
        match self {
            Self::Uniform(k) => p * k,
            Self::Axes([x, y, z]) => x * p.x + y * p.y + z * p.z,
        }
    }
}

/// A stretch as a collider can have it: in the collider's own frame, a turn and a size for each
/// of its axes.
struct Fit {
    /// How many times as long the collider is along each of its axes.
    size: Vec3,
    /// The turn of the collider's frame (`None`: none).
    turn: Option<Quat>,
    /// What the stretch does to a point, in the turned frame.
    inner: [Vec3; 3],
    /// The stretched axes are not square to each other.
    sheared: bool,
}

impl Fit {
    fn uniform(k: Real) -> Self {
        Self {
            size: Vec3::splat(k.abs()),
            turn: None,
            inner: [Vec3::X * k, Vec3::Y * k, Vec3::Z * k],
            sheared: false,
        }
    }

    /// The fit of the stretch `axes` (of the body frame) for a collider turned by `rotation`.
    fn of(axes: [Vec3; 3], rotation: Quat) -> Self {
        let stretch = Stretch::Axes(axes);
        let back = rotation.inverse();
        let inner = [Vec3::X, Vec3::Y, Vec3::Z].map(|axis| back * stretch.point(rotation * axis));
        let [x, y, z] = inner;
        let largest = x.length().max(y.length()).max(z.length());
        let diagonal = Vec3::new(x.x, y.y, z.z);
        let off = [x.y, x.z, y.x, y.z, z.x, z.y];
        if off.iter().all(|v| v.abs() <= SAME * largest) {
            // The collider keeps its turn: each of its axes only grows (or mirrors).
            return Self {
                size: diagonal.abs(),
                turn: None,
                inner: [
                    Vec3::X * diagonal.x,
                    Vec3::Y * diagonal.y,
                    Vec3::Z * diagonal.z,
                ],
                sheared: false,
            };
        }
        // The axes made square, the longest kept where it is drawn, then the next one.
        let mut order = [0, 1, 2];
        order.sort_by(|a, b| inner[*b].length().total_cmp(&inner[*a].length()));
        let [long, next, last] = order;
        let first = inner[long].normalize_or_zero();
        let second = (inner[next] - first * first.dot(inner[next])).normalize_or_zero();
        // Every shape is the same mirrored along an axis, so the frame is right-handed whatever
        // the stretch is.
        let hand = if (long + 1) % 3 == next { 1.0 } else { -1.0 };
        let mut frame = [Vec3::ZERO; 3];
        (frame[long], frame[next], frame[last]) = (first, second, first.cross(second) * hand);
        let square = |a: Vec3, b: Vec3| a.dot(b).abs() <= SAME * a.length() * b.length();
        // Flat along an axis (a scale of 0) leaves no frame: the size 0 is refused.
        let flat = frame[last] == Vec3::ZERO
            || frame[last].dot(inner[last]).abs() <= SAME * SAME * largest;
        let size = if flat {
            Vec3::ZERO
        } else {
            Vec3::new(x.length(), y.length(), z.length())
        };
        let [first, second, third] = frame;
        Self {
            size,
            turn: Some(Quat::from_mat3(&Mat3::from_cols(first, second, third))),
            inner: inner.map(|v| Vec3::new(first.dot(v), second.dot(v), third.dot(v))),
            sheared: !(square(x, y) && square(y, z) && square(z, x)),
        }
    }

    /// Where the way `out` of a face goes: square to the face as it is drawn.
    fn outward(&self, out: Vec3) -> Vec3 {
        let [x, y, z] = self.inner;
        let mirrored = if x.dot(y.cross(z)) < 0.0 { -1.0 } else { 1.0 };
        let turned = y.cross(z) * out.x + z.cross(x) * out.y + x.cross(y) * out.z;
        // A way that is not a number or zero stays so, and the body is refused for it.
        (turned * mirrored).try_normalize().unwrap_or(out)
    }

    /// Where a velocity along the collider goes: the way it is drawn, as fast.
    fn along(&self, velocity: Vec3) -> Vec3 {
        let way = Stretch::Axes(self.inner).point(velocity);
        way.try_normalize()
            .map_or(velocity, |way| way * velocity.length())
    }

    /// `shape` with this size; `even` when it is the same along every axis.
    fn shape(&self, shape: &Shape, even: bool) -> Shape {
        match shape {
            Shape::Box { half_extents } => Shape::Box {
                half_extents: *half_extents * self.size,
            },
            Shape::Sphere { radius } => Shape::Sphere {
                radius: radius * self.size.max_element(),
            },
            Shape::Capsule {
                half_height,
                radius,
            } if even => Shape::Capsule {
                half_height: half_height * self.size.y,
                radius: radius * self.size.y,
            },
            Shape::Capsule {
                half_height,
                radius,
            } => {
                // As tall as it is drawn, unless its round ends alone are taller.
                let round = radius * self.size.x.max(self.size.z);
                let straight = (half_height + radius) * self.size.y - round;
                if straight > SAME * round {
                    Shape::Capsule {
                        half_height: straight,
                        radius: round,
                    }
                } else {
                    Shape::Sphere { radius: round }
                }
            }
            Shape::Boxes(parts) => Shape::Boxes(
                parts
                    .iter()
                    .map(|part| {
                        let mut part = *part;
                        part.center = Stretch::Axes(self.inner).point(part.center);
                        part.half_extents *= self.size;
                        part
                    })
                    .collect(),
            ),
        }
    }
}
