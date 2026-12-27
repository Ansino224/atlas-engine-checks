//! Primitives fitted to a cloud of points: the ball, box, capsule or cylinder that holds every
//! point, for a collider that costs less than the hull.

use atlas_core::{err, Result};
use atlas_math::robust::P3 as P;
use atlas_math::Real;

use crate::errors::INVALID_CLOUD;
use crate::hull::{cross, dot, hair_of, in_order, length, sub, unit};
use crate::precision::wide;
use crate::shape_data::{bounds_of, SMALLEST};
use crate::{ConvexHull, Cylinder, Rotation, Shape};

/// The most corners of the hull whose sides are tried as the sides of a box.
// fixed: 64 corners have up to 23 000 pairs of a side and an edge, some milliseconds of work
const CORNERS: usize = 64;

/// How much smaller a solid must be to take the place of one tried before it.
// fixed: over the rounding of a volume, so equal boxes give the first one; under any use
const LESS: f64 = 1.0 - 1e-6;

/// The sine between an edge and the normal of a face under which the edge has no direction there.
// fixed: a thousandth; what is left is square to the normal to 13 digits
const STEEP: f64 = 1e-3;

/// How wide a cloud must be for a second direction, as a part of its length.
// fixed: a millionth, where a hull is flat too; what is left is square to the first to 10 digits
const NARROW: f64 = 1e-6;

/// How a primitive may lie.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fit {
    /// Along the axes of the points.
    Aligned,
    /// Also turned, when it is smaller so.
    Oriented,
}

/// A solid and where it is, in the frame of the points it was fitted to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fitted<S> {
    /// The solid, in its own frame.
    pub solid: S,
    /// Its centre.
    pub position: [Real; 3],
    /// How it is turned.
    pub rotation: Rotation<3>,
}

/// Three axes square to each other, each the next two crossed.
type Frame = [P; 3];

/// The axes of the points themselves.
// fixed: the identity
const ALIGNED: Frame = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// The least ball that holds `points`, but for rounding. No solid here has a side (a half extent,
/// a radius) under a micrometre: points on one plane, line or place get the thinnest one.
///
/// # Errors
/// `ATL-COLL-0011` without a point, or with one that is not finite or too far from the origin.
pub fn fit_ball(points: &[[Real; 3]]) -> Result<Fitted<Shape<3>>> {
    let cloud = Cloud::new(points)?;
    let (centre, radius) = least_ball(&cloud.points);
    Ok(cloud.place(Shape::ball(thick(radius)), centre, &ALIGNED))
}

/// A box that holds `points`: the least one along the axes, or the least of those with a side on
/// a side of their hull and an edge along one of its edges (the hull of at most 64 corners),
/// which is the least or near it. A box thinner than a hair is not smaller for it.
///
/// # Errors
/// As [`fit_ball`].
pub fn fit_box(points: &[[Real; 3]], fit: Fit) -> Result<Fitted<Shape<3>>> {
    let cloud = Cloud::new(points)?;
    let frames = cloud.frames(fit);
    let (frame, middle, half) = least_box(&cloud.points, &frames, cloud.thin);
    Ok(cloud.place(Shape::cuboid(half.map(thick)), middle, &frame))
}

/// The least capsule that holds `points` along one of the axes [`fit_box`] finds for them. One
/// without a length is a ball.
///
/// # Errors
/// As [`fit_ball`].
pub fn fit_capsule(points: &[[Real; 3]], fit: Fit) -> Result<Fitted<Shape<3>>> {
    let cloud = Cloud::new(points)?;
    let size = |half_height: f64, radius: f64| radius * radius * (half_height + 2.0 / 3.0 * radius);
    let (centre, radius) = least_ball(&cloud.points);
    let mut best = (size(0.0, radius), ALIGNED, centre, 0.0, radius);
    for frame in cloud.lying(fit) {
        let (local, middle, radius) = around(&cloud.points, &frame);
        // Where the round ends must reach for each point, from both sides.
        let (mut top, mut bottom) = (f64::NEG_INFINITY, f64::INFINITY);
        for p in local {
            let aside = [p[0] - middle[0], p[2] - middle[2]];
            let aside = aside[0] * aside[0] + aside[1] * aside[1];
            let round = (radius * radius - aside).max(0.0).sqrt();
            top = top.max(p[1] - round);
            bottom = bottom.min(p[1] + round);
        }
        let half_height = (0.5 * (top - bottom)).max(0.0);
        let size = size(half_height, radius);
        if size < best.0 * LESS {
            let middle = [middle[0], 0.5 * (top + bottom), middle[2]];
            best = (size, frame, out_of(&frame, middle), half_height, radius);
        }
    }
    let (_, frame, centre, half_height, radius) = best;
    let solid = Shape::capsule(half_height as Real, thick(radius));
    Ok(cloud.place(solid, centre, &frame))
}

/// The least cylinder that holds `points` along one of the axes [`fit_box`] finds for them.
///
/// # Errors
/// As [`fit_ball`]; `ATL-COLL-0009` when it would be larger than a cylinder may be.
pub fn fit_cylinder(points: &[[Real; 3]], fit: Fit) -> Result<Fitted<Cylinder>> {
    let cloud = Cloud::new(points)?;
    let mut best = (f64::INFINITY, ALIGNED, [0.0; 3], 0.0, 0.0);
    for frame in cloud.lying(fit) {
        let (local, middle, radius) = around(&cloud.points, &frame);
        let (low, high) = ends(local.iter().map(|p| p[1]));
        let half_height = 0.5 * (high - low);
        let size = radius.max(cloud.thin) * radius.max(cloud.thin) * half_height.max(cloud.thin);
        if size < best.0 * LESS {
            let middle = [middle[0], 0.5 * (low + high), middle[2]];
            best = (size, frame, out_of(&frame, middle), half_height, radius);
        }
    }
    let (_, frame, centre, half_height, radius) = best;
    let solid = Cylinder::new(thick(half_height), thick(radius))?;
    Ok(cloud.place(solid, centre, &frame))
}

/// The points of a cloud, each once and in order, from the first of them: so a cloud far away is
/// the one at the origin.
struct Cloud {
    origin: P,
    points: Vec<P>,
    /// Sides under this count as this when solids are compared: a hair of the size. Else the
    /// rounding of points on one plane decides which of two boxes is the smaller.
    thin: f64,
}

impl Cloud {
    fn new(points: &[[Real; 3]]) -> Result<Self> {
        let refuse = |problem: String| err!(INVALID_CLOUD, problem = problem);
        let bounds = bounds_of(points).map_err(refuse)?;
        let size = (0..3).map(|i| bounds.max[i] - bounds.min[i]);
        let thin = wide(thick(wide(hair_of(size.fold(0.0, Real::max)))));
        let mut points = in_order(points);
        let Some(origin) = points.first().copied() else {
            return Err(refuse("has no point".to_owned()));
        };
        for p in &mut points {
            *p = sub(*p, origin);
        }
        Ok(Self {
            origin,
            points,
            thin,
        })
    }

    fn place<S>(&self, solid: S, centre: P, frame: &Frame) -> Fitted<S> {
        let at = |i: usize| (self.origin[i] + centre[i]) as Real;
        let row = |i: usize| [0, 1, 2].map(|axis| frame[axis][i] as Real);
        Fitted {
            solid,
            position: [at(0), at(1), at(2)],
            rotation: Rotation::from_matrix([row(0), row(1), row(2)]),
        }
    }

    /// The frames a box is tried in: the axes first, then the best of those of the hull.
    fn frames(&self, fit: Fit) -> Vec<Frame> {
        if fit == Fit::Aligned || self.points.len() == 1 {
            return vec![ALIGNED];
        }
        let (wide_frame, size) = widest(&self.points);
        let hair = wide(hair_of(size as Real));
        let hull = ConvexHull::build(&self.points, hair, CORNERS).or_else(|| {
            // Flat: the hull of a plate around it has its outline.
            let off = wide_frame[2].map(|x| 0.01 * size * x);
            let both = |p: &P| [add(*p, off), sub(*p, off)];
            let plate: Vec<P> = self.points.iter().flat_map(both).collect();
            ConvexHull::build(&plate, hair, CORNERS)
        });
        let mut frames = vec![ALIGNED, wide_frame];
        if let Some(hull) = hull {
            let corners: Vec<P> = hull.points().iter().map(|p| p.map(wide)).collect();
            frames.push(least_box(&corners, &frames_of(&hull, &corners), self.thin).0);
        }
        frames
    }

    /// The frames a long solid is tried in: each axis of the best box as its y.
    fn lying(&self, fit: Fit) -> Vec<Frame> {
        let frames = self.frames(fit);
        let along = |f: Frame| [[f[0], f[1], f[2]], [f[2], f[0], f[1]], [f[1], f[2], f[0]]];
        frames.into_iter().flat_map(along).collect()
    }
}

/// A frame for each face of a hull and each direction of its edges, seen along that face.
fn frames_of(hull: &ConvexHull, corners: &[P]) -> Vec<Frame> {
    let mut directions = Vec::new();
    for edge in hull.edges() {
        let twin = hull.edges()[edge.twin as usize];
        if edge.corner < twin.corner {
            directions.push(sub(
                corners[twin.corner as usize],
                corners[edge.corner as usize],
            ));
        }
    }
    let mut frames = Vec::new();
    for face in hull.faces() {
        let normal = unit(face.normal.map(wide));
        for along in &directions {
            let across = cross(normal, *along);
            // An edge that leaves the face straight has no direction on it.
            if length(across) > STEEP * length(*along) {
                let across = unit(across);
                frames.push([cross(across, normal), across, normal]);
            }
        }
    }
    frames
}

/// The least box around `points` along the axes of one of `frames`: the frame, the centre and
/// the half extents. The first of those as small; a side under `thin` counts as that.
fn least_box(points: &[P], frames: &[Frame], thin: f64) -> (Frame, P, P) {
    let mut best = (f64::INFINITY, (ALIGNED, [0.0; 3], [0.0; 3]));
    for frame in frames {
        let spans = frame.map(|axis| ends(points.iter().map(|p| dot(*p, axis))));
        let half = spans.map(|(low, high)| 0.5 * (high - low));
        let size: f64 = half.iter().map(|h| h.max(thin)).product();
        if size < best.0 * LESS {
            let middle = spans.map(|(low, high)| 0.5 * (low + high));
            best = (size, (*frame, out_of(frame, middle), half));
        }
    }
    best.1
}

/// Two wide directions of `points`, told from the first of them, and the one square to both; and
/// how long they are along the first. There are two points or more.
fn widest(points: &[P]) -> (Frame, f64) {
    let farthest = |off: &dyn Fn(P) -> P| {
        points.iter().fold([0.0; 3], |far, p| {
            let p = off(*p);
            if length(p) > length(far) {
                p
            } else {
                far
            }
        })
    };
    let along = farthest(&|p| p);
    let size = length(along);
    let along = unit(along);
    let off_line = |p: P| {
        let part = dot(p, along);
        sub(p, along.map(|x| x * part))
    };
    let mut across = farthest(&off_line);
    if length(across) < NARROW * size {
        // A line has no second direction: the axis it is least along gives one.
        let least = ALIGNED.into_iter().fold(ALIGNED[0], |least, axis| {
            if dot(axis, along).abs() < dot(least, along).abs() {
                axis
            } else {
                least
            }
        });
        across = off_line(least);
    }
    let normal = unit(cross(along, across));
    ([along, cross(normal, along), normal], size)
}

/// `points` in a frame, and the least circle around them seen along its y.
fn around(points: &[P], frame: &Frame) -> (Vec<P>, P, f64) {
    let local: Vec<P> = points
        .iter()
        .map(|p| frame.map(|axis| dot(*p, axis)))
        .collect();
    let seen: Vec<P> = local.iter().map(|p| [p[0], 0.0, p[2]]).collect();
    let (middle, radius) = least_ball(&seen);
    (local, middle, radius)
}

/// The least ball that holds `points`: its centre and its radius.
///
/// It starts at one point; while a point is outside, the farthest one joins those the ball is
/// held by (at most four of them), and the ball only grows (Gärtner 1999).
fn least_ball(points: &[P]) -> (P, f64) {
    let farthest = |centre: P| {
        points.iter().fold((0.0, centre), |far: (f64, P), p| {
            let away = length(sub(*p, centre));
            if away > far.0 {
                (away, *p)
            } else {
                far
            }
        })
    };
    let mut held: Vec<P> = points.first().copied().into_iter().collect();
    let mut centre = held.first().copied().unwrap_or_default();
    let mut radius = 0.0;
    loop {
        let (away, point) = farthest(centre);
        // Of a point inside already, or outside by a rounding, the ball does not grow.
        held.push(point);
        let (next, grown) = ball_of(&mut held);
        if grown <= radius {
            return (centre, away);
        }
        (centre, radius) = (next, grown);
    }
}

/// The least ball around at most five points. Those that do not hold it are taken out.
fn ball_of(points: &mut Vec<P>) -> (P, f64) {
    let mut best = ([0.0; 3], f64::INFINITY, 0);
    for some in 1_u32..1 << points.len() {
        if some.count_ones() > 4 {
            continue;
        }
        let chosen: Vec<P> = members(points, some).collect();
        let Some(centre) = through(&chosen) else {
            continue;
        };
        // The one through the right points is the least of all that hold every point.
        let away = points.iter().map(|p| length(sub(*p, centre)));
        let radius = away.fold(0.0, f64::max);
        if radius < best.1 {
            best = (centre, radius, some);
        }
    }
    *points = members(points, best.2).collect();
    (best.0, best.1)
}

/// The points whose bit is set.
fn members(points: &[P], some: u32) -> impl Iterator<Item = P> + '_ {
    let bits = (0..).map(move |i| some & (1 << i) != 0);
    points
        .iter()
        .zip(bits)
        .filter(|(_, set)| *set)
        .map(|(p, _)| *p)
}

/// The middle of the least ball through all of `points`, if there is one.
fn through(points: &[P]) -> Option<P> {
    let first = *points.first()?;
    let from = |i: usize| sub(points[i], first);
    let part = |a: P, by: f64| a.map(|x| x * by);
    let middle = match points.len() {
        1 => [0.0; 3],
        2 => part(from(1), 0.5),
        3 => {
            let (u, v) = (from(1), from(2));
            let normal = cross(u, v);
            let over = 0.5 / dot(normal, normal);
            add(
                part(cross(normal, u), dot(v, v) * over),
                part(cross(v, normal), dot(u, u) * over),
            )
        }
        _ => {
            let (u, v, w) = (from(1), from(2), from(3));
            let over = 0.5 / dot(u, cross(v, w));
            let two = add(
                part(cross(v, w), dot(u, u) * over),
                part(cross(w, u), dot(v, v) * over),
            );
            add(two, part(cross(u, v), dot(w, w) * over))
        }
    };
    let centre = add(first, middle);
    centre.iter().all(|x| x.is_finite()).then_some(centre)
}

fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// A place told along the axes of `frame`, as the points are told.
fn out_of(frame: &Frame, local: P) -> P {
    let along = |i: usize| frame[i].map(|x| x * local[i]);
    add(add(along(0), along(1)), along(2))
}

/// The least and the greatest of some numbers.
fn ends(numbers: impl Iterator<Item = f64>) -> (f64, f64) {
    numbers.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), x| {
        (low.min(x), high.max(x))
    })
}

/// A size as the shape has it: never under the smallest one.
fn thick(size: f64) -> Real {
    (size as Real).max(SMALLEST)
}

#[cfg(test)]
#[path = "fit_tests.rs"]
mod tests;
