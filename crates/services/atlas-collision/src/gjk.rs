//! The point of a convex solid nearest the origin, found by its support alone: Gilbert, Johnson
//! and Keerthi, "A fast procedure for computing the distance between complex objects in
//! three-dimensional space", 1988. A few corners of the solid (a simplex) hold the nearest point
//! so far; each round adds the corner farthest towards the origin and drops those that do not
//! help. Which corners help is read from the signs of areas and volumes.

use atlas_math::{Real, Vec3};

use crate::solid::{Answer, Cores, Corner};

/// How near, in sizes of the pair, two numbers are the same.
// fixed: a few roundings of a sum of three products of numbers near one
pub(crate) const SAME: Real = 16.0 * Real::EPSILON;

/// What is not worth another round, or a worse answer beside it.
// fixed: a flat side ends with nothing beyond; past this the faces of a round one are so narrow
// that rounding turns them
pub(crate) const ENOUGH: Real = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
    1e-12
} else {
    1e-5
};

/// The volume under which four corners are on one plane.
// fixed: over the rounding of a volume near one, whose sign says nothing
const NO_VOLUME: Real = 64.0 * Real::EPSILON;

/// Up to four corners and the part of each in the point nearest the origin.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Simplex {
    corners: [Corner; 4],
    parts: [Real; 4],
    len: usize,
}

impl Simplex {
    /// The simplex of these corners (four at most), at its point nearest the origin.
    pub(crate) fn new(corners: &[Corner]) -> Self {
        let mut simplex = Self::default();
        for (slot, corner) in simplex.corners.iter_mut().zip(corners) {
            *slot = *corner;
            simplex.len += 1;
        }
        simplex.settle();
        simplex
    }

    /// The simplex of these corners at its point nearest `target`, and how far that is.
    pub(crate) fn towards(corners: &[Corner; 3], target: Vec3) -> (Real, Self) {
        let moved = corners.map(|c| Corner {
            at: c.at - target,
            ..c
        });
        let mut simplex = Self::new(&moved);
        let far = simplex.place().length();
        for corner in &mut simplex.corners {
            corner.at = corner.on_a - corner.on_b;
        }
        (far, simplex)
    }

    /// The corners in use.
    pub(crate) fn corners(&self) -> &[Corner] {
        self.corners.get(..self.len).unwrap_or_default()
    }

    /// The two points whose difference is the nearest point.
    pub(crate) fn points(&self) -> (Vec3, Vec3) {
        let parts = || self.corners.iter().zip(self.parts);
        (
            parts().map(|(c, part)| c.on_a * part).sum(),
            parts().map(|(c, part)| c.on_b * part).sum(),
        )
    }

    /// The nearest point.
    pub(crate) fn place(&self) -> Vec3 {
        weigh(&self.corners.map(|c| c.at), &self.parts)
    }

    /// The unit normal of a face, on the side of the origin.
    fn across(&self) -> Option<Vec3> {
        let [a, b, c] = self.corners() else {
            return None;
        };
        let normal = (b.at - a.at).cross(c.at - a.at).normalize_or_zero();
        Some(if normal.dot(a.at) > 0.0 {
            -normal
        } else {
            normal
        })
    }

    /// Finds the nearest point and drops the corners that have no part in it. Returns whether
    /// the origin is inside.
    fn settle(&mut self) -> bool {
        let at = self.corners.map(|c| c.at);
        let (parts, inside) = match self.len {
            0 | 1 => ([1.0, 0.0, 0.0, 0.0], false),
            2 => (on_edge(&at, [0, 1]), false),
            3 => (on_face(&at, [0, 1, 2]), false),
            _ => in_volume(&at),
        };
        let mut kept = Self::default();
        for (corner, part) in self.corners.iter().zip(parts) {
            if part > 0.0 {
                kept.corners[kept.len] = *corner;
                kept.parts[kept.len] = part;
                kept.len += 1;
            }
        }
        *self = kept;
        inside
    }
}

/// What the search found.
pub(crate) enum Found {
    /// The cores are apart.
    Apart(Answer),
    /// They touch or overlap; the origin is in this simplex.
    Meet(Simplex),
}

/// The way between two cores that are apart, or a simplex that holds the origin.
pub(crate) fn nearest(cores: &Cores<'_>, rounds: usize) -> Found {
    let mut simplex = Simplex::new(&[cores.support(cores.offset())]);
    let mut place = simplex.place();
    let mut length = place.length();
    let mut best = (Real::NEG_INFINITY, Vec3::X);
    let mut own = best;
    for _ in 0..rounds {
        if length <= SAME {
            return Found::Meet(simplex);
        }
        let normal = place / -length;
        let corner = cores.support(normal);
        let gap = -corner.at.dot(normal);
        if gap >= best.0 {
            best = (gap, normal);
        }
        own = (gap, normal);
        if length - gap <= SAME {
            break;
        }
        let mut next = simplex;
        next.corners[next.len] = corner;
        next.len += 1;
        if next.settle() {
            return Found::Meet(next);
        }
        let there = next.place();
        // Asked again for a corner it has, or no nearer: what is left is rounding.
        let known = simplex.corners().iter().any(|c| c.at == corner.at);
        if known || there.length() > length + SAME {
            break;
        }
        (simplex, place, length) = (next, there, there.length());
    }
    // The way to a point very near has lost its digits; that of the face it is on has not.
    if let (true, Some(normal)) = (length - best.0 > SAME, simplex.across()) {
        let gap = -cores.support(normal).at.dot(normal);
        if gap >= best.0 {
            best = (gap, normal);
        }
    }
    // Of two ways as good but for rounding, the one between the points found: a way a hair off
    // it is no shorter, but ends beside them.
    if own.0 >= best.0 - ENOUGH {
        best = own;
    }
    Found::Apart(Answer {
        normal: best.1,
        gap: best.0,
        most: length,
        simplex,
    })
}

fn weigh(at: &[Vec3; 4], parts: &[Real; 4]) -> Vec3 {
    at.iter().zip(parts).map(|(p, part)| *p * *part).sum()
}

/// The nearer to the origin of some choices.
fn nearer(at: &[Vec3; 4], choices: impl Iterator<Item = [Real; 4]>) -> [Real; 4] {
    let mut best = (Real::INFINITY, [1.0, 0.0, 0.0, 0.0]);
    for parts in choices {
        let far = weigh(at, &parts).length_squared();
        if far < best.0 {
            best = (far, parts);
        }
    }
    best.1
}

/// The parts of the ends of an edge in its point nearest the origin.
fn on_edge(at: &[Vec3; 4], [i, j]: [usize; 2]) -> [Real; 4] {
    let (a, b) = (at[i], at[j]);
    let along = b - a;
    let square = along.length_squared();
    let (from_a, from_b) = (-a.dot(along), b.dot(along));
    let mut parts = [0.0; 4];
    if from_a <= 0.0 {
        parts[i] = 1.0;
    } else if from_b <= 0.0 {
        parts[j] = 1.0;
    } else {
        parts[i] = from_b / square;
        parts[j] = from_a / square;
    }
    parts
}

/// The same for a face. Outside it, the nearest point is on an edge that the origin is beyond.
fn on_face(at: &[Vec3; 4], face: [usize; 3]) -> [Real; 4] {
    let [a, b, c] = face.map(|i| at[i]);
    let normal = (b - a).cross(c - a);
    let area = |p: Vec3, q: Vec3| p.cross(q - p).dot(normal);
    let areas = [area(b, c), area(c, a), area(a, b)];
    if areas.iter().all(|x| *x > 0.0) {
        let whole = areas[0] + areas[1] + areas[2];
        let mut parts = [0.0; 4];
        for (corner, area) in face.into_iter().zip(areas) {
            parts[corner] = area / whole;
        }
        return parts;
    }
    let edges = [[1, 2], [2, 0], [0, 1]]
        .map(|edge| edge.map(|i: usize| face[i]))
        .into_iter()
        .zip(areas);
    let beyond = edges.filter(|(_, area)| *area <= 0.0);
    nearer(at, beyond.map(|(edge, _)| on_edge(at, edge)))
}

/// The same for four corners, and whether the origin is inside.
fn in_volume(at: &[Vec3; 4]) -> ([Real; 4], bool) {
    let [a, b, c, d] = *at;
    let volume = |p: Vec3, q: Vec3, r: Vec3| p.cross(q).dot(r);
    let whole = volume(b - a, c - a, d - a);
    let parts = if whole.abs() > NO_VOLUME {
        let parts = [
            volume(b, c, d),
            -volume(a, c, d),
            volume(a, b, d),
            -volume(a, b, c),
        ];
        parts.map(|part| part / whole)
    } else {
        // On one plane there is no inside, and any face may hold the point.
        [0.0; 4]
    };
    if parts.iter().all(|x| *x > 0.0) {
        return (parts, true);
    }
    let faces = [[1, 2, 3], [0, 2, 3], [0, 1, 3], [0, 1, 2]].into_iter();
    let beyond = faces.zip(parts).filter(|(_, part)| *part <= 0.0);
    (nearer(at, beyond.map(|(face, _)| on_face(at, face))), false)
}

#[cfg(test)]
#[path = "gjk_tests.rs"]
mod tests;
