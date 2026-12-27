//! Rounded convex polygons in the plane: one to eight corners and a radius around them. A circle
//! has one corner and a capsule two, so one description, one mass and one contact test
//! ([`crate::flat_manifold`]) serve every solid of a 2D world.

use atlas_core::{err, AtlasError, Result};
use atlas_math::{det, Real, Vec2};
use atlas_spatial::BoxN;

use crate::errors::INVALID_POLYGON;
use crate::geometry::{ball_span, closest_on_segment};
use crate::precision::wide;
use crate::{Rotation, Shape};

/// The smallest polygon, and the smallest radius of a solid that has no area without it.
// fixed: a micrometre; its fourth power is still a normal number in f32
const SMALLEST: Real = 1e-6;

/// The farthest a corner may be from the origin, on each axis, and the largest radius.
// fixed: 1 000 000 km; its fourth power, which the inertia needs, is still finite in f32
const LARGEST: Real = 1e9;

/// How far every corner must be from every side, as a part of the size of the polygon.
// fixed: well over the rounding of the corners in each precision, well under any real plate
const FLAT: Real = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
    1e-6
} else {
    1e-4
};

/// A convex polygon with a radius around it, in its own frame. It is checked when made and never
/// changes after, so whoever holds one need not check it again.
///
/// Every question takes the place and the turn of its frame. The turn is a rotation: a matrix
/// that mirrors would turn the outline inside out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Polygon {
    /// Counter-clockwise; those past `count` are zero.
    points: [Vec2; Self::CORNERS],
    /// Out of the side from a corner to the next, of length one. One corner has no side; two
    /// have two, there and back.
    normals: [Vec2; Self::CORNERS],
    count: usize,
    radius: Real,
    /// No corner is farther from the origin.
    reach: Real,
    /// How far from the first corner the others are; nothing for a circle.
    width: Real,
}

/// The mass of a solid in the plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlatMass {
    /// The density times the area.
    pub mass: Real,
    /// The centre of the mass, in the frame of the solid.
    pub center: Vec2,
    /// The moment of inertia about that centre.
    pub inertia: Real,
}

impl Polygon {
    /// The most corners a polygon has.
    pub const CORNERS: usize = 8; // fixed: a contact compares every side with every corner; an outline with more is cut in pieces

    /// The polygon with these corners, in order one way round or the other, and `radius` around
    /// it. [`Self::corners`] gives them counter-clockwise from the same first one.
    ///
    /// # Errors
    /// `ATL-COLL-0010`, with the corner, when the outline is not convex, crosses itself or is too
    /// thin; when there are not one to eight corners; when a number is not finite or too large;
    /// and when one or two corners have no radius, since they would have no area.
    pub fn new(corners: &[[Real; 2]], radius: Real) -> Result<Self> {
        let refuse = |problem: String| err!(INVALID_POLYGON, problem = problem);
        let count = corners.len();
        if !(1..=Self::CORNERS).contains(&count) {
            return Err(refuse(format!("has {count} corners")));
        }
        for (i, corner) in corners.iter().enumerate() {
            if !corner.iter().all(|x| x.is_finite()) {
                return Err(refuse(format!("has corner {i} that is not a number")));
            }
            if !corner.iter().all(|x| x.abs() <= LARGEST) {
                return Err(refuse(format!("has corner {i} too far from its origin")));
            }
        }
        let least = if count > 2 { 0.0 } else { SMALLEST };
        if !(least..=LARGEST).contains(&radius) {
            return Err(refuse(format!("has a radius of {radius}")));
        }
        let mut points = [Vec2::ZERO; Self::CORNERS];
        for (point, corner) in points.iter_mut().zip(corners) {
            *point = Vec2::from_array(*corner);
        }
        let outline = &mut points[..count];
        if count > 1 && is_clockwise(outline).map_err(refuse)? {
            outline[1..].reverse();
        }
        let mut normals = [Vec2::ZERO; Self::CORNERS];
        if count > 1 {
            for i in 0..count {
                // Divided, so that a side along an axis has the axis itself across it.
                let side = points[(i + 1) % count] - points[i];
                normals[i] = -(side / side.length()).perp();
            }
        }
        Ok(Self {
            points,
            normals,
            count,
            radius,
            reach: points.iter().map(|p| p.length()).fold(0.0, Real::max),
            width: points[..count]
                .iter()
                .map(|p| p.distance(points[0]))
                .fold(0.0, Real::max),
        })
    }

    /// The corners, counter-clockwise.
    #[must_use]
    pub fn corners(&self) -> &[Vec2] {
        &self.points[..self.count]
    }

    /// The radius around the corners and the sides.
    #[must_use]
    pub fn radius(&self) -> Real {
        self.radius
    }

    /// Out of each side, the first from corner 0 to corner 1; none for a circle.
    pub(crate) fn normals(&self) -> &[Vec2] {
        &self.normals[..if self.count > 1 { self.count } else { 0 }]
    }

    /// No corner is farther from the origin of its frame.
    pub(crate) fn reach(&self) -> Real {
        self.reach
    }

    /// How far from the first corner the others are; nothing for a circle.
    pub(crate) fn width(&self) -> Real {
        self.width
    }

    /// The corner after corner `i`.
    pub(crate) fn next(&self, i: usize) -> usize {
        (i + 1) % self.count
    }

    /// The same polygon seen from a frame where its own has these axes and this place.
    pub(crate) fn seen(&self, x: Vec2, y: Vec2, place: Vec2) -> Self {
        let mut out = *self;
        for i in 0..self.count {
            let (point, normal) = (self.points[i], self.normals[i]);
            out.points[i] = place + point.x * x + point.y * y;
            out.normals[i] = normal.x * x + normal.y * y;
        }
        out
    }

    /// The mass of the whole rounded outline with this mass for each unit of area.
    #[must_use]
    pub fn mass(&self, density: Real) -> FlatMass {
        // Three sums over pieces (the core, a strip on each side, a sector on each corner), from
        // the first corner so that a polygon far from its origin loses nothing: the area, the
        // area times the place, and the area times the square of the distance.
        let origin = self.points[0];
        let radius = self.radius;
        let square = radius * radius;
        let (mut area, mut first, mut second) = (0.0, Vec2::ZERO, 0.0);
        let mut before = self.normals().last().copied();
        for (i, corner) in self.corners().iter().enumerate() {
            let a = *corner - origin;
            let normal = self.normals[i];
            // The sector turns from the side before to the side after; around a lone corner it
            // is the whole circle, and what it leans to is nothing.
            let (angle, lean) =
                before.map_or((2.0 * std::f64::consts::PI as Real, Vec2::ZERO), |b| {
                    let turn = det::atan2(wide(b.perp_dot(normal)), wide(b.dot(normal)));
                    (turn.abs() as Real, -(normal - b).perp())
                });
            let sector = 0.5 * square * angle;
            let moment = square * radius / 3.0 * lean;
            area += sector;
            // What the sectors lean to adds up to nothing: their sides close.
            first += sector * a;
            second += sector * a.length_squared() + 2.0 * a.dot(moment) + 0.5 * square * sector;
            if before.is_some() {
                let b = self.points[self.next(i)] - origin;
                let core = 0.5 * a.perp_dot(b);
                area += core;
                first += core / 3.0 * (a + b);
                second += core / 6.0 * (a.length_squared() + a.dot(b) + b.length_squared());
                let (long, middle) = (a.distance(b), 0.5 * (a + b) + 0.5 * radius * normal);
                let strip = long * radius;
                area += strip;
                first += strip * middle;
                second += strip * (middle.length_squared() + (long * long + square) / 12.0);
            }
            before = before.map(|_| normal);
        }
        let center = first / area;
        FlatMass {
            mass: density * area,
            center: origin + center,
            inertia: density * (second - area * center.length_squared()),
        }
    }

    /// The box that holds it with its frame at `position`, turned by `rotation`.
    #[must_use]
    pub fn aabb_posed(&self, position: [Real; 2], rotation: &Rotation<2>) -> BoxN<2> {
        let place = |c: &Vec2| Vec2::from_array(rotation.apply(c.to_array()));
        let first = place(&self.points[0]);
        let (low, high) = self
            .corners()
            .iter()
            .map(place)
            .fold((first, first), |(l, h), p| (l.min(p), h.max(p)));
        let (position, radius) = (Vec2::from_array(position), Vec2::splat(self.radius));
        BoxN::new(
            (position + (low - radius)).to_array(),
            (position + (high + radius)).to_array(),
        )
    }

    /// Whether `point` is inside or on the outline, with its frame at `position`, turned by
    /// `rotation`.
    #[must_use]
    pub fn contains_point_posed(
        &self,
        position: [Real; 2],
        rotation: &Rotation<2>,
        point: [Real; 2],
    ) -> bool {
        self.holds(local(position, rotation, point))
    }

    /// The distance along the ray, in units of `dir`, until it touches the polygon with its frame
    /// at `position`, turned by `rotation`: 0 from inside, `None` if it does not touch it before
    /// `max_t`. A zero direction never hits.
    #[must_use]
    pub fn ray_cast_posed(
        &self,
        position: [Real; 2],
        rotation: &Rotation<2>,
        origin: [Real; 2],
        dir: [Real; 2],
        max_t: Real,
    ) -> Option<Real> {
        let from = local(position, rotation, origin);
        let way = Vec2::from_array(rotation.apply_inverse(dir));
        let moves =
            from.is_finite() && way.is_finite() && way.length_squared() > Real::MIN_POSITIVE;
        if !moves || max_t.is_nan() {
            return None;
        }
        if self.holds(from) {
            return Some(0.0);
        }
        // Between the sides, each moved out by the radius: all of the polygon, and at each corner
        // the tip that its round end leaves free.
        let (mut enter, mut exit, mut through) = (0.0, max_t, None);
        for (i, normal) in self.normals().iter().enumerate() {
            let height = normal.dot(from - self.points[i]) - self.radius;
            let speed = normal.dot(way);
            if speed < 0.0 {
                let t = height / -speed;
                if t > enter {
                    (enter, through) = (t, Some(i));
                }
            } else if speed > 0.0 {
                exit = exit.min(-height / speed);
            } else if height > 0.0 {
                return None;
            }
        }
        if enter > exit {
            return None;
        }
        let at = from + enter * way;
        if let Some(i) = through {
            let (start, end) = (self.points[i], self.points[self.next(i)]);
            let along = end - start;
            let flat = 0.0 <= along.dot(at - start) && along.dot(at - end) <= 0.0;
            if flat || self.radius == 0.0 {
                return Some(enter);
            }
        }
        // In the tip of the nearest corner: its round end, if anything.
        let nearer = |a: Vec2, b: &Vec2| {
            if at.distance_squared(*b) < at.distance_squared(a) {
                *b
            } else {
                a
            }
        };
        let corner = self.corners().iter().fold(self.points[0], nearer);
        let (near, far) = ball_span(
            &corner.to_array(),
            self.radius,
            &from.to_array(),
            &way.to_array(),
        )?;
        (far >= 0.0 && near <= max_t).then_some(near.max(0.0))
    }

    /// Whether a point of its own frame is inside or on the outline.
    fn holds(&self, point: Vec2) -> bool {
        let sides = || self.normals().iter().zip(&self.points);
        let inside = self.count > 2 && sides().all(|(n, start)| n.dot(point - *start) <= 0.0);
        inside
            || (0..self.count).any(|i| {
                let start = self.points[i];
                let along = self.points[self.next(i)] - start;
                let [p, d, q] = [start, along, point].map(|v| v.to_array());
                let nearest = start + closest_on_segment(&p, &d, &q) * along;
                point.distance_squared(nearest) <= self.radius * self.radius
            })
    }
}

/// A place in the frame at `position`, turned by `rotation`.
fn local(position: [Real; 2], rotation: &Rotation<2>, place: [Real; 2]) -> Vec2 {
    let from = Vec2::from_array(place) - Vec2::from_array(position);
    Vec2::from_array(rotation.apply_inverse(from.to_array()))
}

impl TryFrom<Shape<2>> for Polygon {
    type Error = AtlasError;

    /// The same solid: a circle has one corner, a capsule two and a box four.
    fn try_from(shape: Shape<2>) -> Result<Self> {
        match shape {
            Shape::Ball { radius }
            | Shape::Capsule {
                half_height: 0.0,
                radius,
            } => Self::new(&[[0.0; 2]], radius),
            Shape::Box { half: [x, y] } => Self::new(&[[-x, -y], [x, -y], [x, y], [-x, y]], 0.0),
            Shape::Capsule {
                half_height,
                radius,
            } => Self::new(&[[0.0, -half_height], [0.0, half_height]], radius),
        }
    }
}

/// Whether two or more corners go round clockwise, or what is wrong with the outline.
fn is_clockwise(points: &[Vec2]) -> std::result::Result<bool, String> {
    let count = points.len();
    // Measured from the first corner and in sizes, so nothing overflows and nothing is lost.
    let from_first = |i: usize| points[i % count] - points[0];
    let size = (0..count).fold(0.0, |far: Real, i| far.max(from_first(i).length()));
    if size < SMALLEST {
        return Err("is too small".to_owned());
    }
    let at = |i: usize| from_first(i) / size;
    let edge = |i: usize| at(i + 1) - at(i);
    if let Some(i) = (0..count).find(|i| edge(*i).length() < FLAT) {
        return Err(format!(
            "has corner {} where corner {i} is",
            (i + 1) % count
        ));
    }
    if count == 2 {
        return Ok(false);
    }
    let area: Real = (0..count).map(|i| at(i).perp_dot(at(i + 1))).sum();
    let way = area.signum();
    // How far corner `j` is inside the side that begins at corner `i`.
    let height_of = |i: usize, j: usize| way * edge(i).normalize().perp_dot(at(j) - at(i));
    let wrong = |i: usize, height: Real| {
        let problem = if height < -FLAT {
            "not convex"
        } else {
            "too thin"
        };
        format!("is {problem} at corner {}", i % count)
    };
    // First the turn at each corner, which names the one that is wrong; then every corner
    // against every side, since a star turns the same way at all of them.
    for i in 0..count {
        let height = height_of(i, i + 2);
        if height < FLAT {
            return Err(wrong(i + 1, height));
        }
    }
    for i in 0..count {
        for j in i + 2..i + count {
            let height = height_of(i, j);
            if height < FLAT {
                return Err(wrong(j, height));
            }
        }
    }
    Ok(way < 0.0)
}

#[cfg(test)]
#[path = "polygon_tests.rs"]
pub(crate) mod tests;
