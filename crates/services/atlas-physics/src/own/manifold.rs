//! From the one contact `atlas-collision` finds for a pair (whether it touches, along which
//! normal and how deep) to the points that hold it. `atlas-collision` gives a pair one point
//! (L-collision-03: manifolds are the job of this crate), and a box cannot rest on one, so a
//! box face that meets a face or the side of a capsule gets up to four.

use atlas_collision::{contact_posed, Contact, Rotation, Shape};

use super::inner::{Real, Vec3};
use super::MARGIN;

/// A face carries the contact when its normal is within about 11 degrees of the contact's: the
/// axis of least overlap of two nearly flat boxes is often a cross of their edges a hair away
/// from the face normal, and the pair must not fall back to one point for it.
const FACE: Real = 0.98; // fixed: a cosine; under the angle at which a box visibly stands on an edge

/// The slope below which a face counts as flat when the first point is chosen.
const LEAN: Real = 0.01; // fixed: far over the tilt of a body at rest, far under a visible one

/// The most points a contact keeps.
pub(super) const POINTS: usize = 4; // fixed: four corners hold a face; more add cost, not support

/// A shape where it is.
#[derive(Clone, Copy)]
pub(super) struct Placed {
    pub(super) shape: Shape<3>,
    pub(super) position: Vec3,
    pub(super) rotation: Rotation<3>,
}

/// One point of a contact.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Spot {
    /// The middle of the gap (or overlap), from the centre of the first body.
    pub(super) offset: Vec3,
    /// The gap along the normal, negative when the shapes overlap.
    pub(super) separation: Real,
}

/// The points of a contact.
#[derive(Clone, Copy, Debug)]
pub(super) struct Manifold {
    /// Unit, from the first body towards the second.
    pub(super) normal: Vec3,
    spots: Few,
}

impl Manifold {
    pub(super) fn spots(&self) -> &[Spot] {
        self.spots.as_slice()
    }
}

/// Up to eight points: a rectangle cut by the four sides of another has no more corners.
#[derive(Clone, Copy, Debug, Default)]
struct Few {
    spots: [Spot; 8],
    len: usize,
}

impl Few {
    fn push(&mut self, spot: Spot) {
        if let Some(free) = self.spots.get_mut(self.len) {
            *free = spot;
            self.len += 1;
        }
    }

    fn as_slice(&self) -> &[Spot] {
        &self.spots[..self.len]
    }

    /// The points on the side `sign * x[axis] <= limit`, the polygon cut along that plane.
    fn cut(&self, axis: usize, sign: Real, limit: Real) -> Self {
        let mut out = Self::default();
        let points = self.as_slice();
        for (i, now) in points.iter().enumerate() {
            let before = points[(i + points.len() - 1) % points.len()];
            let over = |spot: &Spot| sign * spot.offset[axis] - limit;
            let (from, to) = (over(&before), over(now));
            if (from > 0.0) != (to > 0.0) {
                let offset = before.offset.lerp(now.offset, from / (from - to));
                out.push(Spot { offset, ..*now });
            }
            if to <= 0.0 {
                out.push(*now);
            }
        }
        out
    }

    /// At most [`POINTS`] of them: the deepest, the one farthest from it, and the ones farthest
    /// to either side of the line between those two. Of points about as deep as each other the
    /// first is the one farthest one way, so two faces at rest keep their points from step to
    /// step instead of trading them for a rounding error.
    fn thin(&self, normal: Vec3) -> Self {
        if self.len <= POINTS {
            return *self;
        }
        let best = |score: &dyn Fn(&Spot) -> Real| {
            let mut best = self.spots[0];
            for spot in self.as_slice() {
                if score(spot) > score(&best) {
                    best = *spot;
                }
            }
            best
        };
        let (u, v) = normal.any_orthonormal_pair();
        let way = LEAN * (u + 0.3 * v);
        let first = best(&|s| way.dot(s.offset) - s.separation);
        let far = best(&|s| s.offset.distance_squared(first.offset));
        let across = normal.cross(far.offset - first.offset);
        let side = |s: &Spot| (s.offset - first.offset).dot(across);
        let mut out = Self::default();
        for spot in [first, far, best(&side), best(&|s| -side(s))] {
            if !out.as_slice().contains(&spot) {
                out.push(spot);
            }
        }
        out
    }
}

fn vec(v: [Real; 3]) -> Vec3 {
    Vec3::from_array(v)
}

/// The polygon a body shows to a face looking along `side * axis` of the frame of `face`, in
/// that frame, with the radius around it: the face of a box that looks back, or the segment of
/// a capsule as two points. `None` for a ball, which one point holds.
fn shown(face: &Placed, other: &Placed, axis: usize, side: Real) -> Option<(Few, Real)> {
    let centre = face
        .rotation
        .apply_inverse((other.position - face.position).to_array());
    let centre = vec(centre);
    let local = |j: usize| vec(face.rotation.apply_inverse(other.rotation.axis(j)));
    let corner = |offset| Spot {
        offset,
        separation: 0.0,
    };
    let mut out = Few::default();
    match other.shape {
        Shape::Ball { .. } => None,
        Shape::Capsule {
            half_height,
            radius,
        } => {
            out.push(corner(centre - half_height * local(1)));
            out.push(corner(centre + half_height * local(1)));
            Some((out, radius))
        }
        Shape::Box { half } => {
            let own = [local(0), local(1), local(2)];
            let mut back = 0;
            for j in 1..3 {
                if own[j][axis].abs() > own[back][axis].abs() {
                    back = j;
                }
            }
            let towards = -side * own[back][axis].signum();
            let middle = centre + towards * half[back] * own[back];
            let u = half[(back + 1) % 3] * own[(back + 1) % 3];
            let v = half[(back + 2) % 3] * own[(back + 2) % 3];
            for offset in [u + v, v - u, -u - v, u - v] {
                out.push(corner(middle + offset));
            }
            Some((out, 0.0))
        }
    }
}

/// The part of a segment (two points) with `|x[axis]| <= limit`; nothing when it is outside.
fn cut_segment(segment: &Few, axis: usize, limit: Real) -> Few {
    let [a, b, ..] = segment.spots;
    let (from, along) = (a.offset, b.offset - a.offset);
    let (mut low, mut high): (Real, Real) = (0.0, 1.0);
    if along[axis] != 0.0 {
        let at = |x: Real| (x - from[axis]) / along[axis];
        let (p, q) = (at(-limit), at(limit));
        low = low.max(p.min(q));
        high = high.min(p.max(q));
    } else if from[axis].abs() > limit {
        return Few::default();
    }
    let mut out = Few::default();
    if low <= high {
        for t in [low, high] {
            let offset = from + t * along;
            out.push(Spot { offset, ..a });
        }
    }
    out
}

/// The points where `other` rests on the face of the box `face` that looks along `towards` (a
/// unit vector from the box to the other shape), as offsets from the centre of the box, with
/// the normal of that face. `None` when no face looks that way or nothing is near it.
fn on_face(face: &Placed, half: [Real; 3], other: &Placed, towards: Vec3) -> Option<(Vec3, Few)> {
    let local = vec(face.rotation.apply_inverse(towards.to_array()));
    let axis = (0..3).find(|&k| local[k].abs() >= FACE)?;
    let side = local[axis].signum();
    let (mut points, radius) = shown(face, other, axis, side)?;
    let sides = [(axis + 1) % 3, (axis + 2) % 3];
    let segment = matches!(other.shape, Shape::Capsule { .. });
    for k in sides {
        points = if segment {
            cut_segment(&points, k, half[k])
        } else {
            points.cut(k, 1.0, half[k]).cut(k, -1.0, half[k])
        };
        if points.len == 0 {
            return None;
        }
    }
    let mut near = Few::default();
    for spot in points.as_slice() {
        let separation = side * spot.offset[axis] - radius - half[axis];
        if separation < MARGIN {
            let mut offset = spot.offset;
            offset[axis] = side * (half[axis] + 0.5 * separation);
            let offset = vec(face.rotation.apply(offset.to_array()));
            near.push(Spot { offset, separation });
        }
    }
    let normal = side * vec(face.rotation.axis(axis));
    (near.len > 0).then(|| (normal, near.thin(normal)))
}

/// How far inflating a box by half the margin on every side widens it along `normal`.
fn slack(placed: &Placed, normal: Vec3) -> Real {
    let reach = |j| vec(placed.rotation.axis(j)).dot(normal).abs();
    0.5 * MARGIN * (reach(0) + reach(1) + reach(2))
}

/// The radius of the round side of a shape; a box has none.
pub(super) fn radius(shape: &Shape<3>) -> Real {
    match *shape {
        Shape::Box { .. } => 0.0,
        Shape::Ball { radius } | Shape::Capsule { radius, .. } => radius,
    }
}

/// The shape a collider has in the collision world: half the margin larger on every side, so a
/// pair is found before it touches.
pub(super) fn inflated(shape: &Shape<3>, by: Real) -> Shape<3> {
    match *shape {
        Shape::Ball { radius } => Shape::Ball {
            radius: radius + by,
        },
        Shape::Box { half } => Shape::Box {
            half: half.map(|h| h + by),
        },
        Shape::Capsule {
            half_height,
            radius,
        } => Shape::Capsule {
            half_height,
            radius: radius + by,
        },
    }
}

/// The contact of a ball or capsule with a box: asked again with the box as it is and the round
/// shape larger by the margin, since a box larger on every side has its edges elsewhere.
fn round_on_box(a: &Placed, b: &Placed) -> Option<Contact<3>> {
    let grown = |placed: &Placed| match placed.shape {
        Shape::Box { .. } => (placed.shape, 0.0),
        round => (inflated(&round, MARGIN), 0.5 * MARGIN),
    };
    let ((larger_a, back), (larger_b, forth)) = (grown(a), grown(b));
    let mut contact = contact_posed(
        &larger_a,
        a.position.to_array(),
        &a.rotation,
        &larger_b,
        b.position.to_array(),
        &b.rotation,
    )?;
    // Halfway to a surface that is nearer than it is: back to the middle of the true gap.
    for (x, n) in contact.point.iter_mut().zip(contact.normal) {
        *x += (forth - back) * n;
    }
    Some(contact)
}

/// The points that hold the pair `a` and `b`, which the collision world found touching with
/// their inflated shapes as `found`; `None` when they are apart by more than the margin.
pub(super) fn of(a: &Placed, b: &Placed, found: &Contact<3>) -> Option<Manifold> {
    let boxes = [a, b].map(|p| match p.shape {
        Shape::Box { half } => Some(half),
        _ => None,
    });
    let (found, separation) = match boxes {
        [None, None] => (*found, MARGIN - found.depth),
        [Some(_), Some(_)] => {
            let normal = vec(found.normal);
            (*found, slack(a, normal) + slack(b, normal) - found.depth)
        }
        _ => {
            let exact = round_on_box(a, b)?;
            (exact, MARGIN - exact.depth)
        }
    };
    let normal = vec(found.normal);
    if let Some((normal, spots)) = boxes[0].and_then(|half| on_face(a, half, b, normal)) {
        return Some(Manifold { normal, spots });
    }
    if let Some((out, mut spots)) = boxes[1].and_then(|half| on_face(b, half, a, -normal)) {
        for spot in &mut spots.spots {
            spot.offset += b.position - a.position;
        }
        return Some(Manifold {
            normal: -out,
            spots,
        });
    }
    let mut spots = Few::default();
    spots.push(Spot {
        offset: vec(found.point) - a.position,
        separation,
    });
    Some(Manifold { normal, spots })
}
