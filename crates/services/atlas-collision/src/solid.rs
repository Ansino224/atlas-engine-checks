//! Solids that answer one question, "which point of you is farthest that way?", and how far apart
//! or how deep any two of them are. Balls, boxes and capsules keep their own faster tests
//! ([`crate::contact_between`]); this one serves every other pair.
//!
//! A solid is a core and a rounding radius around it. Two cores are compared by the solid of
//! their differences: they meet when it holds the origin. [`crate::gjk`] finds its point nearest
//! the origin and [`crate::epa`], when the origin is inside, its nearest face. Any direction
//! gives a gap that is sure not to be larger than the true one, so an answer that did not settle
//! still never tells two solids as farther apart, or less deep, than they are.

use std::fmt::Debug;

use atlas_core::{err, Result};
use atlas_math::{Real, Vec3};

use crate::errors::INVALID_SIZE;
use crate::shape_data::LARGEST;
use crate::{epa, gjk, Contact, ConvexHull, Cylinder, Rotation, Shape};

/// How near the sure gap and the found one must be for an answer to be settled, as a part of the
/// size of the pair.
// fixed: over what a round solid is off after the last round, under anything that can be seen
pub(crate) const SETTLED: Real = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
    1e-8
} else {
    1e-4
};

/// How far the difference of the two points may be from the gap along the normal, as a part of
/// the size of the pair. On a round side points this far aside are as near but for `SETTLED`.
// fixed: the square root of `SETTLED`: the height of a round side goes with the square of the way
const ASIDE: Real = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
    1e-4
} else {
    1e-2
};

/// A convex solid in its own frame: a core, and a radius of rounding around it.
pub trait Solid: Debug + Send + Sync {
    /// The point of the core farthest along `direction`, which need not be of length one. The
    /// same direction always gives the same point.
    fn support(&self, direction: Vec3) -> Vec3;

    /// The radius around the core.
    fn rounding(&self) -> Real {
        0.0
    }

    /// A distance from the origin that no point of the core passes.
    fn reach(&self) -> Real;
}

/// `size`, on the side of zero that `along` is.
fn towards(size: Real, along: Real) -> Real {
    if along < 0.0 {
        -size
    } else {
        size
    }
}

impl Solid for Shape<3> {
    fn support(&self, direction: Vec3) -> Vec3 {
        match *self {
            Self::Ball { .. } => Vec3::ZERO,
            Self::Box { half: [x, y, z] } => Vec3::new(
                towards(x, direction.x),
                towards(y, direction.y),
                towards(z, direction.z),
            ),
            Self::Capsule { half_height, .. } => {
                Vec3::new(0.0, towards(half_height, direction.y), 0.0)
            }
        }
    }

    fn rounding(&self) -> Real {
        match *self {
            Self::Ball { radius } | Self::Capsule { radius, .. } => radius,
            Self::Box { .. } => 0.0,
        }
    }

    fn reach(&self) -> Real {
        match *self {
            Self::Ball { .. } => 0.0,
            Self::Box { half } => Vec3::from_array(half).length(),
            Self::Capsule { half_height, .. } => half_height,
        }
    }
}

impl Solid for Cylinder {
    fn support(&self, direction: Vec3) -> Vec3 {
        let across = Vec3::new(direction.x, 0.0, direction.z).normalize_or_zero();
        across * self.radius() + Vec3::Y * towards(self.half_height(), direction.y)
    }

    fn reach(&self) -> Real {
        self.radius() + self.half_height()
    }
}

impl Solid for ConvexHull {
    fn support(&self, direction: Vec3) -> Vec3 {
        let mut far = (Real::NEG_INFINITY, Vec3::ZERO);
        for point in self.points() {
            let point = Vec3::from_array(*point);
            let along = point.dot(direction);
            if along > far.0 {
                far = (along, point);
            }
        }
        far.1
    }

    fn reach(&self) -> Real {
        let bounds = self.bounds();
        let corner = |i: usize| bounds.min[i].abs().max(bounds.max[i].abs());
        Vec3::new(corner(0), corner(1), corner(2)).length()
    }
}

/// A solid made larger by a radius on every side, its corners and edges round.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rounded<S> {
    solid: S,
    radius: Real,
}

impl<S: Solid> Rounded<S> {
    /// `solid` with `radius` more around it.
    ///
    /// # Errors
    /// `ATL-COLL-0009` with a radius that is negative, not finite or too large.
    pub fn new(solid: S, radius: Real) -> Result<Self> {
        if !(0.0..=LARGEST).contains(&radius) {
            return Err(err!(
                INVALID_SIZE,
                shape = "rounded solid",
                name = "radius",
                size = radius
            ));
        }
        Ok(Self { solid, radius })
    }
}

impl<S: Solid> Solid for Rounded<S> {
    fn support(&self, direction: Vec3) -> Vec3 {
        self.solid.support(direction)
    }

    fn rounding(&self) -> Real {
        self.solid.rounding() + self.radius
    }

    fn reach(&self) -> Real {
        self.solid.reach()
    }
}

/// How two solids are placed: how far apart, or how deep. Points are told from the centre of the
/// first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Separation {
    /// The gap along the normal; negative when they overlap, and then moving the second by as
    /// much along the normal is the shortest way out.
    pub distance: Real,
    /// Unit, from the first towards the second.
    pub normal: Vec3,
    /// The point of the first nearest the second, or deepest in it.
    pub on_a: Vec3,
    /// The point of the second nearest the first, or deepest in it.
    pub on_b: Vec3,
    /// Whether the search ended by itself. When it did not, the solids are no farther apart (and
    /// no deeper) than `distance` says, but may be nearer (or less deep); who steps a world
    /// counts these.
    pub settled: bool,
}

impl Separation {
    /// The contact, when the solids overlap (merely touching does not count).
    #[must_use]
    pub fn contact(&self) -> Option<Contact<3>> {
        (self.distance < 0.0).then(|| Contact {
            normal: self.normal.to_array(),
            depth: -self.distance,
            point: (0.5 * (self.on_a + self.on_b)).to_array(),
        })
    }
}

/// How far apart solid `a` is from solid `b` at `offset` from the centre of `a`, each with its
/// rotation. The answer for the pair in the other order is the same, bit for bit, with the normal
/// the other way. A place or a size that is not finite gives an answer that touches nothing and
/// is not settled.
#[must_use]
pub fn separation(
    a: (&dyn Solid, &Rotation<3>),
    b: (&dyn Solid, &Rotation<3>),
    offset: [Real; 3],
) -> Separation {
    let offset = Vec3::from_array(offset);
    if !goes_second(a, b, offset) {
        return in_order(a, b, offset, ROUNDS);
    }
    let swapped = in_order(b, a, -offset, ROUNDS);
    Separation {
        normal: -swapped.normal,
        on_a: swapped.on_b + offset,
        on_b: swapped.on_a + offset,
        ..swapped
    }
}

/// How many times each search asks the pair for one more point.
// fixed: boxes and hulls take at most 40; a round side as far all around takes up to 128
const ROUNDS: usize = 128;

/// Whether the pair is worked out in the other order: one order for a pair, whichever comes
/// first. The place decides; with both centres in one place, the solids themselves.
fn goes_second(
    (a, ra): (&dyn Solid, &Rotation<3>),
    (b, rb): (&dyn Solid, &Rotation<3>),
    offset: Vec3,
) -> bool {
    if let Some(along) = offset.to_array().into_iter().find(|x| *x != 0.0) {
        return along < 0.0;
    }
    let key = |s: &dyn Solid, r: &Rotation<3>| {
        let sizes = [s.reach(), s.rounding()];
        sizes.into_iter().chain(r.matrix().into_iter().flatten())
    };
    key(b, rb)
        .zip(key(a, ra))
        .map(|(x, y)| x.total_cmp(&y))
        .find(|order| order.is_ne())
        .is_some_and(std::cmp::Ordering::is_lt)
}

fn in_order(
    a: (&dyn Solid, &Rotation<3>),
    b: (&dyn Solid, &Rotation<3>),
    offset: Vec3,
    rounds: usize,
) -> Separation {
    let size = a.0.reach() + b.0.reach() + offset.length();
    let rounding = (a.0.rounding(), b.0.rounding());
    if !(size + rounding.0 + rounding.1).is_finite() {
        return Separation {
            distance: Real::INFINITY,
            normal: Vec3::X,
            on_a: Vec3::ZERO,
            on_b: Vec3::ZERO,
            settled: false,
        };
    }
    // Worked out at a size near one: the power of two under the size, so nothing is rounded.
    let unit = Real::from_bits(size.to_bits() & Real::INFINITY.to_bits());
    let unit = if unit > 0.0 { unit } else { 1.0 };
    let cores = Cores {
        a,
        b,
        offset: offset / unit,
        unit,
    };
    let answer = match gjk::nearest(&cores, rounds) {
        gjk::Found::Apart(answer) if answer.is_settled() => answer,
        // Cores a hair apart: the way between them is lost in rounding, and a face has it whole.
        gjk::Found::Apart(near) => {
            let face = epa::deepest(&cores, &near.simplex, rounds);
            // Inside the solid of the differences, the length GJK ended with was rounding.
            let most = if face.most < 0.0 {
                face.most
            } else {
                near.most
            };
            if face.gap > near.gap {
                Answer { most, ..face }
            } else {
                near
            }
        }
        gjk::Found::Meet(simplex) => epa::deepest(&cores, &simplex, rounds),
    };
    let settled = answer.is_settled();
    let gap = if settled { answer.most } else { answer.gap };
    let (on_a, on_b) = answer.simplex.points();
    Separation {
        distance: gap * unit - rounding.0 - rounding.1,
        normal: answer.normal,
        on_a: on_a * unit + answer.normal * rounding.0,
        on_b: on_b * unit - answer.normal * rounding.1,
        settled,
    }
}

/// What a search found about two cores.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Answer {
    /// Unit, from the first core towards the second.
    pub(crate) normal: Vec3,
    /// The gap along the normal: the true one is at least this.
    pub(crate) gap: Real,
    /// The true gap is at most this.
    pub(crate) most: Real,
    /// Where the nearest points are.
    pub(crate) simplex: gjk::Simplex,
}

impl Answer {
    pub(crate) fn is_settled(&self) -> bool {
        let aside = self.simplex.place() + self.normal * self.gap;
        self.most - self.gap <= SETTLED && aside.length() <= ASIDE
    }
}

/// Two cores in place, in units of the size of the pair.
pub(crate) struct Cores<'a> {
    a: (&'a dyn Solid, &'a Rotation<3>),
    b: (&'a dyn Solid, &'a Rotation<3>),
    offset: Vec3,
    unit: Real,
}

/// A point of the solid of the differences, and the two points it is the difference of.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Corner {
    pub(crate) on_a: Vec3,
    pub(crate) on_b: Vec3,
    pub(crate) at: Vec3,
}

impl Cores<'_> {
    /// The farthest point along `n` of the first core less the second.
    pub(crate) fn support(&self, n: Vec3) -> Corner {
        let far = |(solid, turn): (&dyn Solid, &Rotation<3>), n: Vec3| {
            let local = Vec3::from_array(turn.apply_inverse(n.to_array()));
            let point = solid.support(local) / self.unit;
            Vec3::from_array(turn.apply(point.to_array()))
        };
        let on_a = far(self.a, n);
        let on_b = far(self.b, -n) + self.offset;
        Corner {
            on_a,
            on_b,
            at: on_a - on_b,
        }
    }

    /// The place of the second core from the first.
    pub(crate) fn offset(&self) -> Vec3 {
        self.offset
    }

    /// The axes of both solids.
    pub(crate) fn axes(&self) -> impl Iterator<Item = Vec3> + '_ {
        let of = |turn: &Rotation<3>| [0, 1, 2].map(|i| Vec3::from_array(turn.axis(i)));
        of(self.a.1).into_iter().chain(of(self.b.1))
    }
}

#[cfg(test)]
pub(crate) mod testing {
    //! What the tests of the two searches share.

    use super::{in_order, Cores, Rotation, Separation, Solid};
    use atlas_math::{Real, Vec3};

    /// Two unturned solids, `offset` apart, with the size of the pair as it is.
    pub(crate) fn with_cores<T>(
        a: &dyn Solid,
        b: &dyn Solid,
        offset: [Real; 3],
        then: impl FnOnce(&Cores<'_>) -> T,
    ) -> T {
        let id = Rotation::identity();
        then(&Cores {
            a: (a, &id),
            b: (b, &id),
            offset: Vec3::from_array(offset),
            unit: 1.0,
        })
    }

    /// The answer after so many rounds of each search.
    pub(crate) fn after_rounds(
        a: &dyn Solid,
        b: (&dyn Solid, &Rotation<3>),
        offset: [Real; 3],
        rounds: usize,
    ) -> Separation {
        let id = Rotation::identity();
        in_order((a, &id), b, Vec3::from_array(offset), rounds)
    }
}
