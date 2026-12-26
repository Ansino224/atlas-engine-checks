//! Where a shape that moves without turning first touches another.
//!
//! Every shape is a line (a point, for a ball) with a radius around it, or a box. Two boxes are
//! apart as long as some axis of the separating axis test has a gap between them, and along each
//! axis the gap changes evenly: the time they touch is when the last gap closes, worked out for
//! each axis alone, without a search. The same planes hold a line and a box apart until near the
//! end; from there the gap between a line and what it meets is a convex function of the time, so
//! a step as long as the gap over the speed at which it closes (Newton's method) never goes past
//! the touch. It ends on it, and on a flat side it is there at once.
//!
//! Nothing here knows a place in the world: all is told from the centre of the shape that moves
//! at its start, so the answer has the same bits wherever the pair is.

use atlas_math::Real;

use crate::contact_posed::contact_between;
use crate::geometry::{
    add_scaled, closest_between_segments, closest_on_segment, dot, segment_box_distance_sq, sub,
};
use crate::shape_posed::capsule_segment;
use crate::{Rotation, Shape};

/// What rounding may do to a length, as a part of the size of the pair, and to the speed along
/// an axis, as a part of the whole. Two shapes nearer than this touch, and one that moves slower
/// than this towards another slides along it.
const HAIR: Real = 16.0 * Real::EPSILON; // fixed: a few roundings of a sum of products

/// How often the way to a rounded shape is worked out again.
// fixed: about 5 for most, and 27 where the way only grazes; each time halves what is left
const ROUNDS: usize = 64;

/// A shape and how it is turned.
type Turned<'a, const D: usize> = (&'a Shape<D>, &'a Rotation<D>);

/// How a shape that moves meets one that stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swept<const D: usize> {
    /// How far it goes before they touch, in units of the direction; 0 when they overlap at the
    /// start.
    pub t: Real,
    /// Unit, out of the shape that stands. From an overlap, the shortest way out of it.
    pub normal: [Real; D],
    /// Where they touch, on the surface of the shape that stands, from the centre of the one that
    /// moves at its start.
    pub point: [Real; D],
    /// How deep they overlap at the start; 0 when they do not.
    pub depth: Real,
}

/// Moves shape `a` along `dir`, which need not be of length one, until it touches shape `b`,
/// whose centre is at `offset` from its own; `None` when it does not before `max_t` (in units of
/// `dir`). Neither turns.
///
/// When they overlap at the start the answer is at 0, whichever way `a` goes, also with a zero
/// `dir`: with it and a `max_t` of 0 this is the test of an overlap. Merely touching is no
/// overlap: from there only a way into `b` meets it, and one along it or away from it does not.
#[must_use]
pub fn sweep<const D: usize>(
    a: Turned<'_, D>,
    b: Turned<'_, D>,
    offset: [Real; D],
    dir: [Real; D],
    max_t: Real,
) -> Option<Swept<D>> {
    if let (Shape::Box { .. }, None) = (b.0, line(a)) {
        return boxes(a, b, &offset, &dir, max_t);
    }
    if let Some(line) = line(a) {
        return rounded(&line, (a, b), &offset, &dir, max_t);
    }
    // A box that goes towards a line sees the line come.
    let back = |v: [Real; D]| v.map(|x| -x);
    let hit = rounded(&line(b)?, (b, a), &back(offset), &back(dir), max_t)?;
    let normal = back(hit.normal);
    let point = add_scaled(&offset, 1.0, &hit.point);
    let point = add_scaled(&point, hit.t, &dir);
    Some(Swept {
        normal,
        point: add_scaled(&point, hit.depth, &normal),
        ..hit
    })
}

/// The line of a ball or a capsule and the radius around it.
struct Line<const D: usize> {
    /// Its first end, from the centre of the shape, and the way to the other.
    start: [Real; D],
    along: [Real; D],
    radius: Real,
}

fn line<const D: usize>((shape, turn): Turned<'_, D>) -> Option<Line<D>> {
    let (half_height, radius) = match *shape {
        Shape::Ball { radius } => (0.0, radius),
        Shape::Capsule {
            half_height,
            radius,
        } => (half_height, radius),
        Shape::Box { .. } => return None,
    };
    let (start, along) = capsule_segment(half_height, &[0.0; D], turn);
    Some(Line {
        start,
        along,
        radius,
    })
}

/// The part of the way on which no axis tried so far has a gap.
struct Window<const D: usize> {
    /// From the centre of the shape that stands to that of the one that moves.
    from: [Real; D],
    dir: [Real; D],
    /// A speed below this is none, and a length below this is nothing.
    still: Real,
    hair: Real,
    enter: Real,
    exit: Real,
    /// The axis whose gap closes last, towards the shape that moves.
    normal: [Real; D],
}

impl<const D: usize> Window<D> {
    fn new(shapes: [&Shape<D>; 2], offset: &[Real; D], dir: &[Real; D]) -> Self {
        let size: Real = shapes.iter().map(|shape| shape.max_half_extent()).sum();
        Self {
            from: offset.map(|x| -x),
            dir: *dir,
            still: HAIR * dot(dir, dir).sqrt(),
            hair: HAIR * (size + dot(offset, offset).sqrt()),
            enter: Real::NEG_INFINITY,
            exit: Real::INFINITY,
            normal: [0.0; D],
        }
    }

    /// Leaves the times out at which the shapes are apart along `axis`, on which their halves
    /// together are as long as `reach` says. `false` when there is no time left.
    fn cut(&mut self, axis: [Real; D], reach: impl FnOnce(&[Real; D]) -> Real) -> bool {
        let square = dot(&axis, &axis);
        if square <= Real::MIN_POSITIVE {
            return true;
        }
        let length = square.sqrt();
        let axis = axis.map(|x| x / length);
        let (at, speed, reach) = (dot(&self.from, &axis), dot(&self.dir, &axis), reach(&axis));
        if speed.abs() <= self.still {
            return at.abs() < reach - self.hair;
        }
        // It comes from the side it does not go to.
        let side = -speed.signum();
        let (enter, exit) = ((side * reach - at) / speed, (-side * reach - at) / speed);
        if enter > self.enter {
            self.enter = enter;
            self.normal = axis.map(|x| x * side);
        }
        self.exit = self.exit.min(exit);
        self.enter <= self.exit && self.exit >= 0.0
    }

    /// The overlap at the start of `a` with `b`, the shape that stands, when no axis has a gap.
    fn overlap(&self, a: Turned<'_, D>, b: Turned<'_, D>) -> Option<Swept<D>> {
        if self.enter > 0.0 {
            return None;
        }
        let contact = contact_between(a, b, self.from.map(|x| -x))?;
        let normal = contact.normal.map(|x| -x);
        (contact.depth > self.hair).then(|| Swept {
            t: 0.0,
            normal,
            // From the middle of the overlap to the surface of `b`.
            point: add_scaled(&contact.point, 0.5 * contact.depth, &normal),
            depth: contact.depth,
        })
    }
}

/// Two boxes: every axis of the separating axis test, face or crossed edges.
fn boxes<const D: usize>(
    a: Turned<'_, D>,
    b: Turned<'_, D>,
    offset: &[Real; D],
    dir: &[Real; D],
    max_t: Real,
) -> Option<Swept<D>> {
    let (&Shape::Box { half: ha }, &Shape::Box { half: hb }) = (a.0, b.0) else {
        return None;
    };
    let mut window = Window::new([a.0, b.0], offset, dir);
    let reach = |axis: &[Real; D]| shadow(&ha, a.1, axis) + shadow(&hb, b.1, axis);
    for i in 0..D {
        if !(window.cut(a.1.axis(i), reach) && window.cut(b.1.axis(i), reach)) {
            return None;
        }
    }
    if D == 3 {
        for (i, j) in (0..D).flat_map(|i| (0..D).map(move |j| (i, j))) {
            if !window.cut(across(&a.1.axis(i), &b.1.axis(j)), reach) {
                return None;
            }
        }
    }
    if let Some(overlap) = window.overlap(a, b) {
        return Some(overlap);
    }
    // They do not overlap, so the start is before the way through or after it, but for rounding.
    let t = window.enter.max(0.0);
    if !(t <= max_t && window.enter + window.exit > 0.0) {
        return None;
    }
    let here = add_scaled(&window.from, t, dir);
    let near = 16.0 * window.hair;
    let (a, b) = ((&ha, &here, a.1), (&hb, &[0.0; D], b.1));
    let (mut sum, mut whole) = ([0.0; D], 0.0);
    for (edges, of) in [(a, b), (b, a)] {
        shared_edges(edges, of, near, |middle, long| {
            sum = add_scaled(&sum, long, &middle);
            whole += long;
        });
    }
    Some(Swept {
        t,
        normal: window.normal,
        point: add_scaled(offset, 1.0 / whole, &sum),
        depth: 0.0,
    })
}

/// A box as its half extents, its centre and its rotation.
type Placed<'a, const D: usize> = (&'a [Real; D], &'a [Real; D], &'a Rotation<D>);

/// Gives the middle and half the length of the part of each edge of a box that is in another, made
/// larger by `near`. When the two only touch, these go around what they share, so their mean is in
/// the middle of it.
fn shared_edges<const D: usize>(
    (half, centre, turn): Placed<'_, D>,
    (within, middle, frame): Placed<'_, D>,
    near: Real,
    mut give: impl FnMut([Real; D], Real),
) {
    for along in 0..D {
        let way = turn.axis(along).map(|x| 2.0 * half[along] * x);
        // Each corner at the lower end of its edge along this axis.
        for corner in (0..1_usize << D).filter(|corner| corner >> along & 1 == 0) {
            let mut start = *centre;
            for (i, h) in half.iter().enumerate() {
                let side = if corner >> i & 1 == 0 { -h } else { *h };
                start = add_scaled(&start, side, &turn.axis(i));
            }
            let (at, by) = (
                frame.apply_inverse(sub(&start, middle)),
                frame.apply_inverse(way),
            );
            let (mut lo, mut hi): (Real, Real) = (0.0, 1.0);
            for i in 0..D {
                let limit = within[i] + near;
                if by[i] == 0.0 {
                    if at[i].abs() > limit {
                        hi = -1.0;
                    }
                    continue;
                }
                let (x, y) = ((-limit - at[i]) / by[i], (limit - at[i]) / by[i]);
                (lo, hi) = (lo.max(x.min(y)), hi.min(x.max(y)));
            }
            if lo < hi {
                give(
                    add_scaled(&start, 0.5 * (lo + hi), &way),
                    (hi - lo) * half[along],
                );
            }
        }
    }
}

/// Two shapes with a gap between them.
struct Gap<const D: usize> {
    distance: Real,
    /// Unit, out of the shape that stands.
    normal: [Real; D],
    /// The point nearest the other on the shape that stands, from its centre.
    point: [Real; D],
}

/// A ball or a capsule against any shape.
fn rounded<const D: usize>(
    a: &Line<D>,
    (moves, stands): (Turned<'_, D>, Turned<'_, D>),
    offset: &[Real; D],
    dir: &[Real; D],
    max_t: Real,
) -> Option<Swept<D>> {
    let other = line(stands);
    let radius = a.radius + other.as_ref().map_or(0.0, |b| b.radius);
    let mut window = Window::new([moves.0, stands.0], offset, dir);
    if let Shape::Box { half } = stands.0 {
        let reach = |axis: &[Real; D]| {
            radius + 0.5 * dot(&a.along, axis).abs() + shadow(half, stands.1, axis)
        };
        for i in 0..D {
            let face = stands.1.axis(i);
            if !(window.cut(face, reach) && window.cut(across(&a.along, &face), reach)) {
                return None;
            }
        }
    }
    if let Some(overlap) = window.overlap(moves, stands) {
        return Some(overlap);
    }
    let mut t = window.enter.max(0.0);
    let mut hit = None;
    for _ in 0..ROUNDS {
        let start = add_scaled(&add_scaled(&window.from, t, dir), 1.0, &a.start);
        let gap = match (&other, stands.0) {
            (Some(b), _) => between_lines(a, &start, b),
            (None, Shape::Box { half }) => line_to_box(a, &start, half, stands.1),
            _ => return None,
        };
        // Without a radius the two points meet, and the way between them is lost.
        let normal = if radius > window.hair {
            gap.normal
        } else {
            window.normal
        };
        let speed = -dot(&normal, dir);
        // Not nearer from here on, so never again: the gap is convex.
        if !(speed > window.still && t <= max_t) {
            return None;
        }
        hit = Some(Swept {
            t,
            normal,
            point: add_scaled(offset, 1.0, &gap.point),
            depth: 0.0,
        });
        if gap.distance <= window.hair {
            break;
        }
        t += gap.distance / speed;
    }
    hit
}

/// The gap between two lines with their radii, the first of which starts at `start` from the
/// centre of the second.
fn between_lines<const D: usize>(a: &Line<D>, start: &[Real; D], b: &Line<D>) -> Gap<D> {
    let end = |start, line: &Line<D>| add_scaled(start, 1.0, &line.along);
    let on_a = |p: &[Real; D]| closest_on_segment(start, &a.along, p);
    let on_b = |p: &[Real; D]| closest_on_segment(&b.start, &b.along, p);
    let way = |(s, t): (Real, Real)| {
        let point = add_scaled(&b.start, t, &b.along);
        (sub(&add_scaled(start, s, &a.along), &point), point)
    };
    let (s, t) = closest_between_segments(start, &a.along, &b.start, &b.along);
    let mut near = way((s, t));
    // Of two lines nearly side by side that is some point where they are side by side; an end
    // may be nearer.
    for ends in [
        (0.0, on_b(start)),
        (1.0, on_b(&end(start, a))),
        (on_a(&b.start), 0.0),
        (on_a(&end(&b.start, b)), 1.0),
    ] {
        let end = way(ends);
        if dot(&end.0, &end.0) < (1.0 - HAIR) * dot(&near.0, &near.0) {
            near = end;
        }
    }
    let (way, point) = near;
    let far = length(&way);
    let normal = way.map(|x| x / far);
    Gap {
        distance: far - a.radius - b.radius,
        normal,
        point: add_scaled(&point, b.radius, &normal),
    }
}

/// The gap between a line with its radius, that starts at `start` from the centre of a box, and
/// the box.
fn line_to_box<const D: usize>(
    a: &Line<D>,
    start: &[Real; D],
    half: &[Real; D],
    turn: &Rotation<D>,
) -> Gap<D> {
    let (start, along) = (turn.apply_inverse(*start), turn.apply_inverse(a.along));
    let (square, t) = segment_box_distance_sq(&start, &along, half);
    let near = add_scaled(&start, t, &along);
    let mut point = near;
    for (p, h) in point.iter_mut().zip(half) {
        *p = p.clamp(-h, *h);
    }
    let far = square.sqrt();
    Gap {
        distance: far - a.radius,
        normal: turn.apply(sub(&near, &point).map(|x| x / far)),
        point: turn.apply(point),
    }
}

fn length<const D: usize>(v: &[Real; D]) -> Real {
    dot(v, v).sqrt()
}

/// Half the length of a box seen along an axis.
fn shadow<const D: usize>(half: &[Real; D], turn: &Rotation<D>, axis: &[Real; D]) -> Real {
    let mut sum = 0.0;
    for (i, h) in half.iter().enumerate() {
        sum += h * dot(&turn.axis(i), axis).abs();
    }
    sum
}

/// Square to both vectors in space; in the plane, square to the first.
fn across<const D: usize>(a: &[Real; D], b: &[Real; D]) -> [Real; D] {
    let mut out = [0.0; D];
    if D == 2 {
        (out[0], out[1 % D]) = (-a[1 % D], a[0]);
    } else if D == 3 {
        for (k, x) in out.iter_mut().enumerate() {
            let (i, j) = ((k + 1) % D, (k + 2) % D);
            *x = a[i] * b[j] - a[j] * b[i];
        }
    }
    out
}

#[cfg(test)]
#[path = "sweep_tests.rs"]
mod tests;
