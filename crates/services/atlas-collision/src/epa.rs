//! How deep the origin is in a convex solid, by its support alone: the expanding polytope of van
//! den Bergen, "Proximity queries and penetration depth computation on 3D game objects", 2001.
//! A solid of a few corners grows by the corner farthest along its face nearest the origin, until
//! that face is one of the solid itself.

use atlas_math::{Real, Vec3};

use crate::gjk::{Simplex, ENOUGH, SAME};
use crate::solid::{Answer, Cores, Corner, SETTLED};

/// The size under which the solid counts as flat, and the way across it as the way out.
// fixed: over the rounding of a corner, under any thickness a solid may have
const FLAT: Real = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
    1e-10
} else {
    1e-5
};

/// The size over which a corner at hand is good enough to start from.
// fixed: a start this wide has faces with a sure normal
const WIDE: Real = 1e-2;

/// A face of the growing solid: its corners, its unit normal and how far its plane is.
#[derive(Clone, Copy)]
struct Face {
    corners: [usize; 3],
    normal: Vec3,
    height: Real,
}

impl Face {
    /// The face of three corners that turn left seen from outside. One without an area can hold
    /// no answer: it only keeps the solid closed.
    fn new(all: &[Corner], corners: [usize; 3]) -> Self {
        let [a, b, c] = corners.map(|i| all[i].at);
        let (along, across) = (b - a, c - a);
        let normal = along.cross(across);
        let length = normal.length();
        let sure = length > SAME * along.length() * across.length();
        let normal = if sure { normal / length } else { Vec3::ZERO };
        Self {
            corners,
            normal,
            height: if sure { normal.dot(a) } else { Real::INFINITY },
        }
    }

    /// Its edges, each the way round it is turned.
    fn edges(&self) -> [[usize; 2]; 3] {
        let [i, j, k] = self.corners;
        [[i, j], [j, k], [k, i]]
    }
}

/// The best way out so far.
struct Best {
    gap: Real,
    normal: Vec3,
}

impl Best {
    fn take(&mut self, gap: Real, normal: Vec3) {
        if gap > self.gap {
            (self.gap, self.normal) = (gap, normal);
        }
    }

    fn answer(&self, most: Real, simplex: &Simplex) -> Answer {
        Answer {
            normal: self.normal,
            gap: self.gap,
            most: most.max(self.gap),
            simplex: *simplex,
        }
    }
}

/// The shortest way out of the solid of the differences for the origin, which `start` holds.
pub(crate) fn deepest(cores: &Cores<'_>, start: &Simplex, rounds: usize) -> Answer {
    let mut best = Best {
        gap: Real::NEG_INFINITY,
        normal: Vec3::X,
    };
    let mut corners = match widest(cores, start.corners()) {
        Ok(corners) => corners,
        Err(ways) => {
            // Flat: across it the origin is out at once.
            for normal in ways {
                let gap = -cores.support(normal).at.dot(normal);
                best.take(gap, normal);
            }
            return best.answer(best.gap, start);
        }
    };
    let mut faces = first_faces(&corners);
    let mut edges = Vec::new();
    // The way out is at least as long as to the nearest face, in each round: the longest counts.
    let mut most = Real::INFINITY;
    for _ in 0..rounds {
        let Some(face) = lowest(&faces) else { break };
        let Face { normal, height, .. } = faces[face];
        let corner = cores.support(normal);
        let reach = corner.at.dot(normal);
        best.take(-reach, normal);
        most = most.min(-height);
        let known = corners.iter().any(|c| c.at == corner.at);
        let left = most - best.gap;
        // Asked again for a corner it has, the solid cannot grow: what is left is rounding.
        if left <= ENOUGH || known {
            break;
        }
        grow(&mut faces, &mut edges, face, corner.at);
        corners.push(corner);
        let last = corners.len() - 1;
        for [i, j] in edges.drain(..) {
            faces.push(Face::new(&corners, [i, j, last]));
        }
    }
    if most - best.gap > SETTLED {
        for axis in cores.axes() {
            for normal in [axis, -axis] {
                best.take(-cores.support(normal).at.dot(normal), normal);
            }
        }
    }
    let points = nearest(&faces, &corners, best.normal * -best.gap);
    best.answer(most, &points)
}

/// The face whose plane is nearest the origin; the first of equals.
fn lowest(faces: &[Face]) -> Option<usize> {
    let mut low = (Real::INFINITY, None);
    for (i, face) in faces.iter().enumerate() {
        if face.height < low.0 {
            low = (face.height, Some(i));
        }
    }
    low.1
}

/// The corners around the point of the solid nearest `target`, with the part of each. Every face
/// is asked: a flat side is many, a round one many narrow ones, and the way out of the origin may
/// go through another than the one that told how long it is.
fn nearest(faces: &[Face], corners: &[Corner], target: Vec3) -> Simplex {
    let mut near = (Real::INFINITY, Simplex::default());
    for face in faces {
        if (face.normal.dot(target) - face.height).abs() < near.0 {
            let (far, simplex) = Simplex::towards(&face.corners.map(|i| corners[i]), target);
            if far < near.0 {
                near = (far, simplex);
            }
        }
    }
    near.1
}

/// Takes out the faces that `point` is above, from the one at `from` outwards, and leaves in
/// `edges` the rim of the hole. Only faces that touch are taken, so the hole is one; a face
/// without an area goes with those around it, or the solid would fold over it.
fn grow(faces: &mut Vec<Face>, edges: &mut Vec<[usize; 2]>, from: usize, point: Vec3) {
    let mut taken = vec![faces.swap_remove(from)];
    while let Some(face) = taken.pop() {
        for [a, b] in face.edges() {
            let beyond = faces.iter().position(|f| f.edges().contains(&[b, a]));
            // An edge with nothing beyond it is between two of the faces taken.
            let Some(beyond) = beyond else { continue };
            let next = &faces[beyond];
            if next.normal == Vec3::ZERO || next.normal.dot(point) - next.height > SAME {
                taken.push(faces.swap_remove(beyond));
            } else {
                edges.push([a, b]);
            }
        }
    }
}

fn first_faces(corners: &[Corner]) -> Vec<Face> {
    let middle = corners.iter().map(|c| c.at).sum::<Vec3>() * 0.25;
    [[0, 1, 2], [0, 3, 1], [0, 2, 3], [1, 3, 2]]
        .into_iter()
        .map(|[i, j, k]| {
            let face = Face::new(corners, [i, j, k]);
            if face.normal.dot(middle) > face.height {
                Face::new(corners, [i, k, j])
            } else {
                face
            }
        })
        .collect()
}

/// Four corners with a volume, from those at hand and from the solid; or, when it is flat, the
/// ways across it.
fn widest(cores: &Cores<'_>, known: &[Corner]) -> Result<Vec<Corner>, Vec<Vec3>> {
    let both = |ways: &[Vec3]| -> Vec<Vec3> { ways.iter().flat_map(|n| [*n, -*n]).collect() };
    // The farthest by some measure: of the corners at hand, or along the ways given.
    let far = |ways: &[Vec3], measure: &dyn Fn(Vec3) -> Real| {
        let mut best = (0.0, Corner::default());
        let mut take = |corner: Corner| {
            let far = measure(corner.at);
            if far > best.0 {
                best = (far, corner);
            }
            best.0
        };
        let at_hand = known.iter().fold(0.0, |_, corner| take(*corner));
        if at_hand < WIDE {
            for way in ways {
                take(cores.support(*way));
            }
        }
        (best.0 > FLAT).then_some(best.1)
    };
    let first = match known {
        [first, ..] => *first,
        [] => cores.support(Vec3::X),
    };
    let from_first = |p: Vec3| p - first.at;
    let axes = both(&Vec3::AXES);
    let Some(second) = far(&axes, &|p| from_first(p).length()) else {
        return Err(vec![Vec3::X]);
    };
    let along = from_first(second.at).normalize_or_zero();
    let side = along.any_orthonormal_vector();
    let around = both(&[side, along.cross(side)]);
    let Some(third) = far(&around, &|p| along.cross(from_first(p)).length()) else {
        return Err(around);
    };
    let normal = along.cross(from_first(third.at)).normalize_or_zero();
    let across = both(&[normal]);
    let Some(fourth) = far(&across, &|p| normal.dot(from_first(p)).abs()) else {
        return Err(across);
    };
    Ok(vec![first, second, third, fourth])
}

#[cfg(test)]
#[path = "epa_tests.rs"]
mod tests;
