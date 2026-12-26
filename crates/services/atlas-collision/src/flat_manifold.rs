//! The points that hold two solids in contact in the plane, one or two. Every solid is a
//! [`Polygon`], so one test serves every pair: the side of least overlap, the side that faces it
//! cut to its length, the radii taken off. Cores that meet with no side meet corner to corner.
//! Everything is told from the centre of the first solid: no place in the world is used.

use std::cmp::Ordering;

use atlas_math::{Real, Vec2};

use crate::{Polygon, Rotation};

/// What rounding may leave between two ways to measure the same gap, as a part of the size of
/// the pair.
// fixed: a few dozen roundings, one for each product and sum on the way
const ROUNDING: Real = 64.0 * Real::EPSILON;

/// Two corners nearer than this, as a part of the size of the pair, do not tell the way from one
/// to the other: the side does.
// fixed: the rounding of their places turns that way by about a millionth (a hundredth in f32)
const HAIR: Real = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
    1e-10
} else {
    1e-5
};

/// The cosine under which a side beside a corner contact holds nothing of it.
// fixed: 45 degrees; a steeper side rises out of any margin at once, and its height is not sure
const FACE: Real = 0.7;

/// A solid and how it is turned.
type Turned<'a> = (&'a Polygon, &'a Rotation<2>);

/// One point of a [`FlatManifold`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FlatSpot {
    /// The middle of the gap (or overlap), from the centre of the first solid.
    pub offset: Vec2,
    /// The gap along the normal, negative when the solids overlap.
    pub separation: Real,
    /// The name of the point in its contact: the corner that ends the side there, always of the
    /// smaller solid (of two as large, of the second). A body that slides, rocks or tips over a
    /// corner keeps it from step to step, also where the other solid ends first.
    pub corner: usize,
}

/// The points of a contact in the plane.
#[derive(Clone, Copy, Debug)]
pub struct FlatManifold {
    /// Unit, from the first solid towards the second.
    pub normal: Vec2,
    spots: [FlatSpot; Self::POINTS],
    count: usize,
}

impl FlatManifold {
    /// The most points a contact has.
    pub const POINTS: usize = 2; // fixed: the two ends of a side hold it

    /// The points, one or two.
    #[must_use]
    pub fn spots(&self) -> &[FlatSpot] {
        &self.spots[..self.count]
    }
}

/// The points that hold solid `b`, at `offset` from the centre of solid `a`, each with its
/// rotation; `None` when they are apart by `margin` or more, or a number is not finite.
///
/// The gap of the nearest point is the distance of the two solids, or, when they overlap, the
/// least way out with its sign turned. The pair in the other order has the same normal turned
/// and the same gaps, bit for bit.
#[must_use]
pub fn flat_manifold(
    a: (&Polygon, &Rotation<2>),
    b: (&Polygon, &Rotation<2>),
    offset: Vec2,
    margin: Real,
) -> Option<FlatManifold> {
    let name_first = a.0.width() < b.0.width();
    if !goes_second(a, b, offset) {
        return in_order(a, b, offset, margin, name_first);
    }
    let mut found = in_order(b, a, -offset, margin, !name_first)?;
    found.normal = -found.normal;
    for spot in &mut found.spots {
        spot.offset += offset;
    }
    Some(found)
}

/// Whether the pair is worked out in the other order: one order for a pair, whichever comes
/// first. The place decides; with both centres in one place, the solids themselves.
fn goes_second((a, turn_a): Turned<'_>, (b, turn_b): Turned<'_>, offset: Vec2) -> bool {
    if let Some(along) = offset.to_array().into_iter().find(|x| *x != 0.0) {
        return along < 0.0;
    }
    let key = |p: &Polygon, turn: &Rotation<2>| {
        let corners = p.corners().len();
        let places: [_; Polygon::CORNERS] =
            std::array::from_fn(|i| p.corners().get(i).map_or([0.0; 2], Vec2::to_array));
        let sizes = [corners as Real, p.radius()];
        let turn = turn.matrix().into_iter().flatten();
        sizes
            .into_iter()
            .chain(turn)
            .chain(places.into_iter().flatten())
    };
    key(b, turn_b)
        .zip(key(a, turn_a))
        .map(|(x, y)| x.total_cmp(&y))
        .find(|order| order.is_ne())
        .is_some_and(Ordering::is_lt)
}

/// The side of `a` that `b` is farthest out of, by its normal, with how far out it is: less than
/// nothing when every side cuts `b`. `None` for a circle, which has no side.
fn best_side(a: &Polygon, b: &Polygon) -> Option<(Real, usize)> {
    let mut best: Option<(Real, usize)> = None;
    for (i, (normal, start)) in a.normals().iter().zip(a.corners()).enumerate() {
        let out = b.corners().iter().map(|c| normal.dot(*c - *start));
        let nearer = |least, out| if out < least { out } else { least };
        let out = out.fold(Real::INFINITY, nearer);
        if best.is_none_or(|(most, _)| out > most) {
            best = Some((out, i));
        }
    }
    best
}

/// The side that looks most along `normal`; 0 for a circle, which has none.
fn facing(polygon: &Polygon, normal: Vec2) -> usize {
    let normals = polygon.normals();
    let looks = |i: usize| normals[i].dot(normal);
    let more = |best: usize, i: usize| if looks(i) > looks(best) { i } else { best };
    (0..normals.len()).fold(0, more)
}

/// A point of the core of the solid on top: where it is, how far it is along the normal from the
/// core below, and the two corners that end there, of the solid below and of the one on top.
type Rest = (Vec2, Real, [usize; 2]);

/// The two ends of what side `i` of `base` and the side of `top` that faces it share, seen along
/// `normal`; twice the same for a circle on top. `None` when they share no more than
/// `hair`: such solids meet corner to corner.
fn cut(base: &Polygon, i: usize, top: &Polygon, normal: Vec2, hair: Real) -> Option<[Rest; 2]> {
    let along = normal.perp();
    let start = base.corners()[i];
    let side = base.corners()[base.next(i)] - start;
    let long = along.dot(side);
    let rise = normal.dot(side) / long;
    let high = facing(top, -normal);
    let low = top.next(high);
    // The two sides run against each other.
    let (from, to) = (top.corners()[low], top.corners()[high]);
    let (first, last) = (along.dot(from - start), along.dot(to - start));
    if last <= hair || first >= long - hair {
        return None;
    }
    let point = |at: Real, p: Vec2, corners| (p, normal.dot(p - start) - at * rise, corners);
    let between = |at: Real| from.lerp(to, (at - first) / (last - first));
    let begin = if first < 0.0 {
        point(0.0, between(0.0), [i, low])
    } else {
        point(first, from, [i, low])
    };
    let next = base.next(i);
    let end = if last > long {
        point(long, between(long), [next, high])
    } else {
        point(last, to, [next, high])
    };
    Some([begin, end])
}

/// Two circles: their middles tell all, in no frame of either.
fn circles(
    (a, turn_a): Turned<'_>,
    (b, turn_b): Turned<'_>,
    offset: Vec2,
    margin: Real,
) -> Option<FlatManifold> {
    let middle =
        |p: &Polygon, turn: &Rotation<2>| Vec2::from_array(turn.apply(p.corners()[0].to_array()));
    let from = middle(a, turn_a);
    let way = offset + middle(b, turn_b) - from;
    let length = way.length();
    let separation = length - a.radius() - b.radius();
    if separation < margin {
        let normal = if length > 0.0 { way / length } else { Vec2::X };
        let spot = FlatSpot {
            offset: from + (a.radius() + 0.5 * separation) * normal,
            separation,
            corner: 0,
        };
        return Some(FlatManifold {
            normal,
            spots: [spot, FlatSpot::default()],
            count: 1,
        });
    }
    None
}

/// The pair of corners nearest each other: the way from that of `a` to that of `b`, and both.
fn nearest_corners(a: &Polygon, b: &Polygon) -> (Vec2, [usize; 2]) {
    let mut best = (Vec2::INFINITY, [0; 2]);
    for (i, p) in a.corners().iter().enumerate() {
        for (j, q) in b.corners().iter().enumerate() {
            if (*q - *p).length_squared() < best.0.length_squared() {
                best = (*q - *p, [i, j]);
            }
        }
    }
    best
}

/// The normal and the points of two solids of which no side faces the other. `side` is the best
/// one, by its normal and its gap.
fn corner_to_corner(
    base: &Polygon,
    top: &Polygon,
    side: (Vec2, Real),
    (hair, reach): (Real, Real),
) -> (Vec2, [Rest; 2]) {
    let (way, corners) = nearest_corners(base, top);
    let length = way.length();
    // Cores that overlap have their deepest corner over a side; whatever rounding makes of it,
    // the side is the way out.
    let (normal, gap) = if length <= HAIR * reach || side.1 < -hair {
        side
    } else {
        (way / length, length)
    };
    let corner = (top.corners()[corners[1]], gap, corners);
    // What the sides at those corners share goes on from there, so a solid that rocks over the
    // end of another keeps its far point.
    let i = facing(base, normal);
    let shared = if base.normals()[i].dot(normal) > FACE {
        cut(base, i, top, normal, hair)
    } else {
        None
    };
    let rests = shared.map(|rests| rests.map(|r| if r.2 == corners { corner } else { r }));
    (normal, rests.unwrap_or([corner; 2]))
}

fn in_order(
    (a, turn_a): Turned<'_>,
    (b, turn_b): Turned<'_>,
    offset: Vec2,
    margin: Real,
    name_first: bool,
) -> Option<FlatManifold> {
    if a.normals().is_empty() && b.normals().is_empty() {
        return circles((a, turn_a), (b, turn_b), offset, margin);
    }
    // Everything in the frame of `a`: only one solid is moved.
    let into = |v: [Real; 2]| Vec2::from_array(turn_a.apply_inverse(v));
    let out = |v: Vec2| Vec2::from_array(turn_a.apply(v.to_array()));
    let b = &b.seen(
        into(turn_b.axis(0)),
        into(turn_b.axis(1)),
        into(offset.to_array()),
    );
    let radii = a.radius() + b.radius();
    let limit = margin + radii;
    let reach = a.reach() + b.reach();
    let hair = ROUNDING * reach;

    // Of the cores: the gap across the best side is never more than how far they are apart, and
    // when they overlap it is the way out.
    let on_a = best_side(a, b);
    if on_a.is_some_and(|(gap, _)| gap >= limit) {
        return None;
    }
    let side = match (on_a, best_side(b, a)) {
        (Some(on_a), Some(on_b)) if on_b.0 > on_a.0 => Some((on_b, false)),
        (None, Some(on_b)) => Some((on_b, false)),
        (on_a, _) => on_a.map(|on_a| (on_a, true)),
    };
    let ((gap, i), first) = side?;
    if gap >= limit {
        return None;
    }
    let (base, top) = if first { (a, b) } else { (b, a) };
    let up = base.normals()[i];
    // Something of the other solid as near as the side is far from it all: that is the gap.
    let facing_it = cut(base, i, top, up, hair).filter(|[p, q]| p.1.min(q.1) <= gap + hair);
    let (normal, rests) = facing_it.map_or_else(
        || corner_to_corner(base, top, (up, gap), (hair, reach)),
        |rests| (up, rests),
    );

    let mut found = FlatManifold {
        normal: out(if first { normal } else { -normal }),
        spots: [FlatSpot::default(); FlatManifold::POINTS],
        count: 0,
    };
    // Two points in one place are one: the lower.
    let apart = (rests[0].0 - rests[1].0).dot(normal.perp()).abs() > hair;
    let kept = match &rests {
        rests if apart => &rests[..],
        [begin, end] if end.1 < begin.1 => &rests[1..],
        _ => &rests[..1],
    };
    for (point, height, [below, above]) in kept {
        let separation = height - radii;
        if separation < margin {
            let middle = 0.5 * (base.radius() - top.radius() - height);
            found.spots[found.count] = FlatSpot {
                offset: out(*point + middle * normal),
                separation,
                corner: if first == name_first { *below } else { *above },
            };
            found.count += 1;
        }
    }
    (found.count > 0).then_some(found)
}

#[cfg(test)]
#[path = "flat_manifold_tests.rs"]
mod tests;
