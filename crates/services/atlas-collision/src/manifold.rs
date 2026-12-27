//! The points that hold two shapes in contact, in three dimensions. A [`Contact`] has one point
//! and a box cannot rest on one, so a box face that meets a face or the side of a capsule gets up
//! to four. Everything is told from the centre of the first shape: no place in the world is used.

use atlas_math::{Real, Vec3};

use crate::{contact_between, Contact, Rotation, Shape};

/// A face carries the contact when its normal is within about 11 degrees of the contact's: the
/// axis of least overlap of two nearly flat boxes is often a cross of their edges a hair away
/// from the face normal, and the pair must not fall back to one point for it.
const FACE: Real = 0.98; // fixed: a cosine; under the angle at which a box visibly stands on an edge

/// The slope below which a face counts as flat when the first point is chosen.
const LEAN: Real = 0.01; // fixed: far over the tilt of a body at rest, far under a visible one

/// How much more a point counts that lies one way, as a part, so that of two just as far the same
/// one is kept whatever a rounding says.
const EVEN: Real = 1e-4; // fixed: far over rounding (in f32 too), far under what holds a face

/// Two points nearer than this, as a part of the size of the smaller shape, are one: a side that
/// goes through a corner leaves one there or two.
const HAIR: Real = 1e-5; // fixed: over the rounding of a place, under any width that holds a body

/// A shape and how it is turned.
type Turned<'a> = (&'a Shape<3>, &'a Rotation<3>);

/// One point of a [`Manifold`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    /// The middle of the gap (or overlap), from the centre of the first shape.
    pub offset: Vec3,
    /// The gap along the normal, negative when the shapes overlap.
    pub separation: Real,
}

/// The points of a contact.
#[derive(Clone, Copy, Debug)]
pub struct Manifold {
    /// Unit, from the first shape towards the second.
    pub normal: Vec3,
    spots: Few,
}

impl Manifold {
    /// The most points a contact keeps.
    pub const POINTS: usize = 4; // fixed: four corners hold a face; more add cost, not support

    /// The points, from one to [`Self::POINTS`].
    #[must_use]
    pub fn spots(&self) -> &[Spot] {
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

    /// At most [`Manifold::POINTS`] corners of a cut face, told in the frame of the face, whose
    /// other two axes are `u` and `v`: the deepest, the one farthest from it, and the ones
    /// farthest to either side of the line between those two. They keep their order around the
    /// face and start at the one farthest one way. Nothing hangs on where the cut began or on
    /// which of two even points a rounding prefers, so faces at rest keep their points and the
    /// order a solver visits them in.
    fn held(&self, (u, v): (Vec3, Vec3), hair: Real) -> Self {
        let points = self.as_slice();
        let best = |score: &dyn Fn(Vec3, Real) -> Real| {
            let of = |i: usize| score(points[i].offset, points[i].separation);
            let more = |best: usize, i: usize| if of(i) > of(best) { i } else { best };
            (0..points.len()).fold(0, more)
        };
        let way = u + 0.3 * v;
        let mut kept = [true; 8];
        if self.len > Manifold::POINTS {
            let first = best(&|p, separation| LEAN * way.dot(p) - separation);
            let from = points[first].offset;
            let far = best(&|p, _| {
                let off = p - from;
                off.length_squared() + EVEN * way.dot(off) * way.dot(off)
            });
            let line = points[far].offset - from;
            let across = u.cross(v).cross(line);
            let uneven = EVEN / line.length();
            let side = |p: Vec3| across.dot(p - from) * (1.0 + uneven * way.dot(p - from));
            let four = [first, far, best(&|p, _| side(p)), best(&|p, _| -side(p))];
            kept = std::array::from_fn(|i| four.contains(&i));
        }
        let start = best(&|p, _| way.dot(p));
        let mut out = Self::default();
        for i in (start..self.len).chain(0..start) {
            let apart = |q: &Spot| q.offset.distance_squared(points[i].offset) > hair * hair;
            if kept[i] && out.as_slice().iter().all(apart) {
                out.push(points[i]);
            }
        }
        out
    }
}

fn vec(v: [Real; 3]) -> Vec3 {
    Vec3::from_array(v)
}

/// The polygon a shape at `offset` shows to a face looking along `side * axis` of the frame
/// `face`, in that frame, with the radius around it: the face of a box that looks back, or the
/// segment of a capsule as two points. `None` for a ball, which one point holds.
fn shown(
    face: &Rotation<3>,
    (other, turn): Turned<'_>,
    offset: Vec3,
    axis: usize,
    side: Real,
) -> Option<(Few, Real)> {
    let centre = vec(face.apply_inverse(offset.to_array()));
    let local = |j: usize| vec(face.apply_inverse(turn.axis(j)));
    let corner = |offset| Spot {
        offset,
        separation: 0.0,
    };
    let mut out = Few::default();
    match *other {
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

/// The points where `other`, at `offset`, rests on the face of a box that looks along `towards`
/// (a unit vector from the box to the other shape), from the centre of the box, with the normal
/// of that face. `None` when no face looks that way or nothing is within `margin` of it.
fn on_face(
    (half, face): (&[Real; 3], &Rotation<3>),
    other: Turned<'_>,
    offset: Vec3,
    towards: Vec3,
    margin: Real,
) -> Option<(Vec3, Few)> {
    let local = vec(face.apply_inverse(towards.to_array()));
    let axis = (0..3).find(|&k| local[k].abs() >= FACE)?;
    let side = local[axis].signum();
    let (mut points, radius) = shown(face, other, offset, axis, side)?;
    let sides = [(axis + 1) % 3, (axis + 2) % 3];
    let segment = matches!(other.0, Shape::Capsule { .. });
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
        if separation < margin {
            let mut offset = spot.offset;
            offset[axis] = side * (half[axis] + 0.5 * separation);
            near.push(Spot { offset, separation });
        }
    }
    if near.len == 0 {
        return None;
    }
    // The two ends of a segment are always in its own order.
    if !segment {
        let reach = half.iter().copied().fold(0.0, Real::max);
        let hair = HAIR * reach.min(other.0.max_half_extent());
        near = near.held((Vec3::AXES[sides[0]], Vec3::AXES[sides[1]]), hair);
    }
    for spot in &mut near.spots {
        spot.offset = vec(face.apply(spot.offset.to_array()));
    }
    Some((side * vec(face.axis(axis)), near))
}

/// How far growing a box by `by` on every side widens it along `normal`.
fn slack(rotation: &Rotation<3>, normal: Vec3, by: Real) -> Real {
    let reach = |j| vec(rotation.axis(j)).dot(normal).abs();
    by * (reach(0) + reach(1) + reach(2))
}

impl Shape<3> {
    /// The shape larger by `by` on every side; a capsule keeps its segment.
    #[must_use]
    pub fn grown(&self, by: Real) -> Self {
        match *self {
            Self::Ball { radius } => Self::Ball {
                radius: radius + by,
            },
            Self::Box { half } => Self::Box {
                half: half.map(|h| h + by),
            },
            Self::Capsule {
                half_height,
                radius,
            } => Self::Capsule {
                half_height,
                radius: radius + by,
            },
        }
    }
}

/// The one contact of a pair no farther apart than `margin`, with the true gap: of the shapes
/// each larger by half of it, or, for a round shape and a box, of the round one larger by all of
/// it, since a box larger on every side has its edges elsewhere.
fn within(a: Turned<'_>, b: Turned<'_>, offset: Vec3, margin: Real) -> Option<(Contact<3>, Real)> {
    let is_box = [a, b].map(|(shape, _)| matches!(shape, Shape::Box { .. }));
    let half = 0.5 * margin;
    let by = if is_box[0] == is_box[1] {
        [half; 2]
    } else {
        is_box.map(|is_box| if is_box { 0.0 } else { margin })
    };
    let larger = (&a.0.grown(by[0]), &b.0.grown(by[1]));
    let mut found = contact_between((larger.0, a.1), (larger.1, b.1), offset.to_array())?;
    let normal = vec(found.normal);
    // Halfway to a surface that is nearer than it is: back to the middle of the true gap.
    found.point = (vec(found.point) + 0.5 * (by[1] - by[0]) * normal).to_array();
    let widened = if is_box == [true; 2] {
        slack(a.1, normal, half) + slack(b.1, normal, half)
    } else {
        margin
    };
    Some((found, widened - found.depth))
}

/// The points that hold shape `b`, at `offset` from the centre of shape `a`, each with its
/// rotation; `None` when they are apart by more than `margin`.
///
/// `towards` is the normal of a contact already found for the pair within a hair of this place,
/// if there is one: two boxes that rest on a face need no other test. It chooses the face, so it
/// must come from differences alone when the points have to be the same everywhere.
#[must_use]
pub fn manifold(
    a: (&Shape<3>, &Rotation<3>),
    b: (&Shape<3>, &Rotation<3>),
    offset: Vec3,
    margin: Real,
    towards: Option<Vec3>,
) -> Option<Manifold> {
    let faces = |normal: Vec3| {
        if let Shape::Box { half } = a.0 {
            if let Some((normal, spots)) = on_face((half, a.1), b, offset, normal, margin) {
                return Some(Manifold { normal, spots });
            }
        }
        let Shape::Box { half } = b.0 else {
            return None;
        };
        let (out, mut spots) = on_face((half, b.1), a, -offset, -normal, margin)?;
        for spot in &mut spots.spots {
            spot.offset += offset;
        }
        Some(Manifold {
            normal: -out,
            spots,
        })
    };
    let boxes = matches!((a.0, b.0), (Shape::Box { .. }, Shape::Box { .. }));
    let known = towards.filter(|_| boxes).and_then(faces);
    known.or_else(|| {
        let (found, separation) = within(a, b, offset, margin)?;
        let normal = vec(found.normal);
        faces(normal).or_else(|| {
            let mut spots = Few::default();
            spots.push(Spot {
                offset: vec(found.point),
                separation,
            });
            Some(Manifold { normal, spots })
        })
    })
}

#[cfg(test)]
#[path = "manifold_tests.rs"]
mod tests;
