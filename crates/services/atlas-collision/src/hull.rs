//! The convex hull of a cloud of points, with whole faces, edges and their neighbours.
//!
//! A [`Builder`] grows a solid of triangles from the farthest points of the cloud, by exact tests
//! of side; [`whole_faces`] joins the triangles that lie on one plane but for a hair.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};
use std::sync::Arc;

use atlas_core::{err, Result};
use atlas_math::precise::DoubleDouble;
use atlas_math::robust::{orient3d, Sign, P3 as P};
use atlas_math::Real;
use atlas_spatial::BoxN;

use crate::errors::INVALID_HULL;
use crate::precision::wide;
use crate::shape_data::{bounds_of, SMALLEST};

/// The thickness of a hull, as a part of its length, under which it counts as flat.
// fixed: well over the rounding of its points in each precision, well under any real plate
pub(crate) const FLAT: Real = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
    1e-6
} else {
    1e-4
};

/// The most points of a cloud.
// fixed: far over any model; an index of 32 bits holds every triangle the search makes
pub(crate) const MOST_POINTS: usize = 1 << 24;

/// A convex hull: the smallest convex solid that holds some points, but for a gap it tells. A
/// clone shares everything.
#[derive(Clone, Debug, PartialEq)]
pub struct ConvexHull {
    form: Arc<Form>,
}

#[derive(Debug, PartialEq)]
struct Form {
    points: Vec<[Real; 3]>,
    faces: Vec<HullFace>,
    edges: Vec<HullEdge>,
    bounds: BoxN<3>,
    gap: Real,
}

/// A flat side of a hull. Its plane goes through the corner its first edge starts from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HullFace {
    /// Out of the hull, of length one.
    pub normal: [Real; 3],
    /// The place of its first edge in [`ConvexHull::edges`]; the others follow it.
    pub first: u32,
    /// How many edges (and corners) it has.
    pub count: u32,
}

/// An edge as one of its two faces has it, against the clock seen from outside. It ends where the
/// next one of the face starts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HullEdge {
    /// The place in [`ConvexHull::points`] of the corner it starts from.
    pub corner: u32,
    /// The place in [`ConvexHull::edges`] of the same edge the other way, as the neighbour has it.
    pub twin: u32,
    /// The place of its face in [`ConvexHull::faces`].
    pub face: u32,
}

impl ConvexHull {
    /// The hull of `points`: the same bits for the same points, in any order and told any number
    /// of times. A point that would stand out by less than a hair (a part in four million of the
    /// size; one in 40 000 in `f32`) is left out, and [`Self::gap`] tells by how much.
    ///
    /// # Errors
    /// `ATL-COLL-0006` with fewer than four points, one that is not finite or too far from the
    /// origin, more than 16 777 216 of them, or points on one plane (or line, or place): such a
    /// hull has no volume.
    pub fn new(points: &[[Real; 3]]) -> Result<Self> {
        Self::at_most(points, usize::MAX)
    }

    /// The hull of `points` with at most `corners` corners. The points that stand out farthest
    /// are taken first; past the limit the others stay outside, by [`Self::gap`] at most.
    ///
    /// # Errors
    /// As [`Self::new`], and with a limit under four.
    pub fn at_most(points: &[[Real; 3]], corners: usize) -> Result<Self> {
        let refuse = |problem: String| err!(INVALID_HULL, problem = problem);
        if corners < 4 {
            return Err(refuse("needs a limit of at least four corners".to_owned()));
        }
        if points.len() < 4 {
            return Err(refuse("needs at least four points".to_owned()));
        }
        if points.len() > MOST_POINTS {
            return Err(refuse(format!("has more than {MOST_POINTS} points")));
        }
        let bounds = bounds_of(points).map_err(refuse)?;
        let size = (0..3).map(|i| bounds.max[i] - bounds.min[i]);
        let size = size.fold(0.0, Real::max);
        if size < SMALLEST {
            return Err(refuse("is too small".to_owned()));
        }
        let far = bounds.min.iter().chain(&bounds.max);
        let far = far.fold(0.0, |far: Real, x| far.max(x.abs()));
        // Far from the origin the points themselves are rounded, and that is no shape.
        let hair = wide(hair_of(size).max(2.0 * Real::EPSILON * far));
        let flat = || refuse("is flat: it has no volume".to_owned());
        Self::build(&in_order(points), hair, corners).ok_or_else(flat)
    }

    /// The hull of points in order, none told twice, or nothing when they are flat.
    pub(crate) fn build(points: &[P], hair: f64, limit: usize) -> Option<Self> {
        let mut points = points.to_vec();
        let mut allowed = vec![true; points.len()];
        loop {
            let solid = Builder::grow(&points, |p| allowed[p as usize], hair, limit)?;
            let (faces, needed) = whole_faces(&solid);
            let corners = solid.corners();
            if needed.len() == corners.len() {
                return Some(Self::of(&points, &corners, &faces, solid.gap));
            }
            // A corner that ended inside a face, or on an edge but for a hair, is none. The solid
            // is made again without it, so every face is again one of a convex solid. Only what is
            // not inside this one can be outside of the next.
            let mut kept = solid.outside();
            kept.extend(corners);
            kept.sort_unstable();
            allowed = kept
                .iter()
                .map(|p| needed.binary_search(p).is_ok())
                .collect();
            points = kept.iter().map(|p| points[*p as usize]).collect();
        }
    }

    /// The hull of these corners (places in `points`, in order) and faces, each its normal and
    /// its corners around it.
    fn of(points: &[P], corners: &[u32], rings: &[(P, Vec<u32>)], gap: f64) -> Self {
        let narrow = |p: P| p.map(|x| x as Real);
        let place = |corner: u32| corners.partition_point(|c| *c < corner) as u32;
        let mut faces = Vec::with_capacity(rings.len());
        let mut edges = Vec::new();
        let mut ends = Vec::new();
        for (f, (normal, ring)) in rings.iter().enumerate() {
            faces.push(HullFace {
                normal: narrow(*normal),
                first: edges.len() as u32,
                count: ring.len() as u32,
            });
            for (i, corner) in ring.iter().enumerate() {
                let (from, to) = (place(*corner), place(ring[(i + 1) % ring.len()]));
                ends.push((from, to, edges.len() as u32));
                edges.push(HullEdge {
                    corner: from,
                    twin: to,
                    face: f as u32,
                });
            }
        }
        ends.sort_unstable();
        for edge in &mut edges {
            // Until here `twin` held the corner the edge goes to.
            let back = (edge.twin, edge.corner, 0);
            let twin = ends.partition_point(|end| *end < back);
            edge.twin = ends[twin].2;
        }
        let points: Vec<_> = corners
            .iter()
            .map(|c| narrow(points[*c as usize]))
            .collect();
        let bounds = points.iter().map(|p| BoxN::from_point(*p));
        let bounds = bounds.reduce(|a, b| a.union(&b));
        Self {
            form: Arc::new(Form {
                bounds: bounds.unwrap_or(BoxN::from_point([0.0; 3])),
                points,
                faces,
                edges,
                gap: gap as Real,
            }),
        }
    }

    /// Its corners, in the order of x, then y, then z.
    #[must_use]
    pub fn points(&self) -> &[[Real; 3]] {
        &self.form.points
    }

    /// Its faces. No two that touch lie on one plane, but for a hair.
    #[must_use]
    pub fn faces(&self) -> &[HullFace] {
        &self.form.faces
    }

    /// The edges of all faces, face after face: each edge of the solid twice, once each way.
    #[must_use]
    pub fn edges(&self) -> &[HullEdge] {
        &self.form.edges
    }

    /// The edges of one of its faces, around it; none for the face of another hull that has more.
    #[must_use]
    pub fn edges_of(&self, face: &HullFace) -> &[HullEdge] {
        let first = face.first as usize;
        let edges = self.form.edges.get(first..first + face.count as usize);
        edges.unwrap_or_default()
    }

    /// How far outside the farthest point it was made from is: nearly nothing, unless a limit
    /// kept corners out.
    #[must_use]
    pub fn gap(&self) -> Real {
        self.form.gap
    }

    /// The box that holds its corners, in its own frame.
    #[must_use]
    pub fn bounds(&self) -> BoxN<3> {
        self.form.bounds
    }
}

/// How far a point may stand out of a hull of this size and be no corner.
pub(crate) fn hair_of(size: Real) -> Real {
    0.25 * FLAT * size
}

/// The points in the order of x, then y, then z, each once: what the hull is made from, so the
/// order they came in is gone.
pub(crate) fn in_order(points: &[[Real; 3]]) -> Vec<P> {
    /// Under this a coordinate is zero: the exact tests are not exact with smaller ones.
    // fixed: 2^-100, the least the predicates of `atlas_math::robust` take; far under any size
    const NOTHING: f64 = 1.0 / (1_u128 << 100) as f64;
    let clean = |x: Real| {
        let x = wide(x);
        // A zero of either sign too.
        if x.abs() < NOTHING {
            0.0
        } else {
            x
        }
    };
    let mut points: Vec<P> = points.iter().map(|p| p.map(clean)).collect();
    points.sort_unstable_by(|a, b| {
        let axis = |i: usize| a[i].total_cmp(&b[i]);
        axis(0).then(axis(1)).then(axis(2))
    });
    points.dedup();
    points
}

/// A side of the solid while it grows, against the clock seen from outside.
struct Triangle {
    corners: [u32; 3],
    /// The triangle over each edge; edge `i` goes from corner `i` to the next.
    across: [u32; 3],
    normal: P,
    area: f64,
    /// The points above it that no other triangle has.
    outside: Vec<u32>,
    alive: bool,
    /// The last search that came by.
    seen: u64,
}

/// An edge between what a point sees of the solid and the rest: from, to, and the triangle beyond.
type Rim = (u32, u32, u32);

/// A solid of triangles that grows from the farthest points (quickhull: Barber, Dobkin and
/// Huhdanpaa 1996). Which side of a triangle a point is on is always the exact answer, so the
/// solid is convex and closed after every step, whatever the points; heights and distances are
/// rounded, and only choose which point comes next and which are near enough to stay out.
struct Builder<'a> {
    at: &'a [P],
    hair: f64,
    triangles: Vec<Triangle>,
    alive: usize,
    searches: u64,
    /// The farthest point of each triangle that has one over a hair: how far, as bits, which
    /// order as the number does; then the point; then the triangle.
    queue: BinaryHeap<(u64, Reverse<u32>, u32)>,
    gap: f64,
}

impl<'a> Builder<'a> {
    /// The solid of `at` with at most `limit` corners, all of them points that `allowed` says;
    /// nothing when those are flat.
    fn grow(at: &'a [P], allowed: impl Fn(u32) -> bool, hair: f64, limit: usize) -> Option<Self> {
        let mut solid = Self {
            at,
            hair,
            triangles: Vec::new(),
            alive: 0,
            searches: 0,
            queue: BinaryHeap::new(),
            gap: 0.0,
        };
        solid.start(&allowed)?;
        loop {
            while !solid.is_full(limit) {
                let Some((_, Reverse(point), triangle)) = solid.queue.pop() else {
                    break;
                };
                if solid.triangles[triangle as usize].alive {
                    solid.add(point, triangle, &allowed);
                }
            }
            // The height over one triangle may be less than the distance: past an edge.
            solid.look_again(&allowed);
            if solid.queue.is_empty() || solid.is_full(limit) {
                return Some(solid);
            }
        }
    }

    /// Whether it has as many corners as it may: a closed solid of triangles has two more than
    /// half of them (Euler).
    fn is_full(&self, limit: usize) -> bool {
        self.alive / 2 + 2 >= limit
    }

    /// The first four corners: a wide triangle and the point farthest from it.
    fn start(&mut self, allowed: &impl Fn(u32) -> bool) -> Option<()> {
        let count = self.at.len() as u32;
        let first = (0..count).find(|p| allowed(*p))?;
        let from = |p: u32| sub(self.at[p as usize], self.at[first as usize]);
        let farthest = |measure: &dyn Fn(P) -> f64| {
            let mut far = (0.0, first);
            for p in (0..count).filter(|p| allowed(*p)) {
                let measured = measure(from(p));
                if measured > far.0 {
                    far = (measured, p);
                }
            }
            far
        };
        let flat = 4.0 * self.hair;
        let (_, second) = farthest(&|p| dot(p, p));
        let along = unit(from(second));
        let (_, third) = farthest(&|p| length(cross(along, p)));
        let normal = unit(cross(along, from(third)));
        // On one line there is no normal, and so no height.
        let (height, fourth) = farthest(&|p| dot(normal, p).abs());
        if height < flat {
            return None;
        }
        let [a, b, c, d] = if dot(normal, from(fourth)) < 0.0 {
            [first, second, third, fourth]
        } else {
            [first, third, second, fourth]
        };
        self.push([a, b, c], [1, 2, 3]);
        self.push([a, d, b], [3, 2, 0]);
        self.push([b, d, c], [1, 3, 0]);
        self.push([c, d, a], [2, 1, 0]);
        self.share(0, (0..count).collect(), allowed);
        Some(())
    }

    fn push(&mut self, corners: [u32; 3], across: [u32; 3]) {
        let [a, b, c] = corners.map(|c| self.at[c as usize]);
        let (normal, area) = normal_of([a, b, c]);
        self.triangles.push(Triangle {
            corners,
            across,
            normal,
            area,
            outside: Vec::new(),
            alive: true,
            seen: 0,
        });
        self.alive += 1;
    }

    /// How high a point is over the plane of a triangle.
    fn height(&self, triangle: u32, point: u32) -> f64 {
        let t = &self.triangles[triangle as usize];
        let corner = self.at[t.corners[0] as usize];
        dot(t.normal, sub(self.at[point as usize], corner))
    }

    /// The side of a triangle a point is on: `Neg` is above it, outside. Exact.
    fn side(&self, triangle: u32, point: u32) -> Sign {
        let [a, b, c] = self.triangles[triangle as usize]
            .corners
            .map(|c| self.at[c as usize]);
        orient3d(a, b, c, self.at[point as usize])
    }

    /// Gives each of `points` to the triangle from `first` on that it is highest over, if any.
    fn share(&mut self, first: usize, points: Vec<u32>, allowed: &impl Fn(u32) -> bool) {
        let new = first as u32..self.triangles.len() as u32;
        for point in points {
            let mut best = (f64::NEG_INFINITY, None);
            for t in new.clone() {
                let height = self.height(t, point);
                if height > best.0 && self.side(t, point) == Sign::Neg {
                    best = (height, Some(t));
                }
            }
            if let Some(t) = best.1 {
                self.triangles[t as usize].outside.push(point);
            }
        }
        for t in new {
            self.ask_for(t, allowed, |solid, point| solid.height(t, point));
        }
    }

    /// Asks for the allowed point outside `triangle` that is farthest by `measure`, the first of
    /// equals, if it is over a hair.
    fn ask_for(
        &mut self,
        triangle: u32,
        allowed: &impl Fn(u32) -> bool,
        mut measure: impl FnMut(&mut Self, u32) -> f64,
    ) {
        let outside = std::mem::take(&mut self.triangles[triangle as usize].outside);
        let mut far = (self.hair, None);
        for point in &outside {
            let measured = measure(self, *point);
            if measured > far.0 && allowed(*point) {
                far = (measured, Some(*point));
            }
        }
        self.triangles[triangle as usize].outside = outside;
        if let (far, Some(point)) = far {
            self.queue.push((far.to_bits(), Reverse(point), triangle));
        }
    }

    /// The triangles that `point` is above or level with, from one of them on, and their rim.
    fn seen_from(&mut self, point: u32, first: u32) -> (Vec<u32>, Vec<Rim>) {
        self.searches += 1;
        let search = self.searches;
        self.triangles[first as usize].seen = search;
        let (mut found, mut rim) = (vec![first], Vec::new());
        let mut next = 0;
        while let Some(t) = found.get(next).copied() {
            next += 1;
            let Triangle {
                corners, across, ..
            } = self.triangles[t as usize];
            for (i, beyond) in across.into_iter().enumerate() {
                if self.triangles[beyond as usize].seen == search {
                    continue;
                }
                // Level counts as seen: a flat triangle would come of the edge otherwise.
                if self.side(beyond, point) == Sign::Pos {
                    rim.push((corners[i], corners[(i + 1) % 3], beyond));
                } else {
                    self.triangles[beyond as usize].seen = search;
                    found.push(beyond);
                }
            }
        }
        (found, rim)
    }

    /// Makes `point`, above `triangle`, a corner: what it sees goes, and a triangle from each
    /// edge of the rim to it comes.
    fn add(&mut self, point: u32, triangle: u32, allowed: &impl Fn(u32) -> bool) {
        let (gone, mut rim) = self.seen_from(point, triangle);
        let mut left = Vec::new();
        for t in &gone {
            let t = &mut self.triangles[*t as usize];
            t.alive = false;
            left.append(&mut std::mem::take(&mut t.outside));
        }
        left.retain(|p| *p != point);
        self.alive -= gone.len();
        // Around the point the rim is one ring: the edge after this one starts where it ends.
        rim.sort_unstable();
        let first = self.triangles.len();
        let new = |i: usize| (first + i) as u32;
        let mut before = vec![0; rim.len()];
        let mut after = before.clone();
        for (i, (_, to, _)) in rim.iter().enumerate() {
            let next = rim.partition_point(|edge| edge.0 < *to);
            after[i] = new(next);
            before[next] = new(i);
        }
        for (i, (from, to, beyond)) in rim.into_iter().enumerate() {
            self.push([from, to, point], [beyond, after[i], before[i]]);
            let beyond = &mut self.triangles[beyond as usize];
            for k in 0..3 {
                if beyond.corners[k] == to {
                    beyond.across[k] = new(i);
                }
            }
        }
        self.share(first, left, allowed);
    }

    /// Measures how far each point left out is from the solid, and asks for those over a hair.
    fn look_again(&mut self, allowed: &impl Fn(u32) -> bool) {
        let mut gap = 0.0;
        for t in 0..self.triangles.len() as u32 {
            if self.triangles[t as usize].alive {
                self.ask_for(t, allowed, |solid, point| {
                    let distance = solid.distance(point, t);
                    gap = distance.max(gap);
                    distance
                });
            }
        }
        self.gap = gap;
    }

    /// How far `point`, above `triangle`, is from the solid: the nearest place is on a side it
    /// sees.
    fn distance(&mut self, point: u32, triangle: u32) -> f64 {
        let (seen, _) = self.seen_from(point, triangle);
        let q = self.at[point as usize];
        let mut least = f64::INFINITY;
        for t in seen {
            let triangle = &self.triangles[t as usize];
            let corners = triangle.corners.map(|c| self.at[c as usize]);
            let mut over = true;
            for i in 0..3 {
                let (a, b) = (corners[i], corners[(i + 1) % 3]);
                over &= dot(cross(triangle.normal, sub(b, a)), sub(q, a)) >= 0.0;
                least = least.min(to_segment(q, a, b));
            }
            if over {
                least = least.min(self.height(t, point));
            }
        }
        least
    }

    fn living(&self) -> impl Iterator<Item = (u32, &Triangle)> {
        (0..).zip(&self.triangles).filter(|(_, t)| t.alive)
    }

    /// The points that are corners, in order.
    fn corners(&self) -> Vec<u32> {
        let mut corners: Vec<u32> = self.living().flat_map(|(_, t)| t.corners).collect();
        corners.sort_unstable();
        corners.dedup();
        corners
    }

    /// The points left outside, in no order.
    fn outside(&self) -> Vec<u32> {
        let outside = self.living().flat_map(|(_, t)| &t.outside);
        outside.copied().collect()
    }
}

/// The triangles joined into flat faces, each its normal and its corners around it, and the
/// corners these need, in order.
///
/// A face is what lies within a hair of the plane of one triangle, the largest one left. The
/// solid is convex, so that plane has all of it on one side.
fn whole_faces(solid: &Builder<'_>) -> (Vec<Ring>, Vec<u32>) {
    let mut order: Vec<(Reverse<u64>, u32)> = solid
        .living()
        .map(|(t, triangle)| (Reverse(triangle.area.to_bits()), t))
        .collect();
    order.sort_unstable();
    let mut taken = vec![false; solid.triangles.len()];
    let mut faces: Vec<Ring> = Vec::new();
    for (_, first) in order {
        if taken[first as usize] {
            continue;
        }
        let mut face = Face::grow(solid, &taken, first, false);
        if !face.is_convex(solid) {
            // Faces before it took a bite: only what keeps it convex then.
            face = Face::grow(solid, &taken, first, true);
        }
        for t in &face.triangles {
            taken[*t as usize] = true;
        }
        let mut ring: Vec<u32> = face.ring.iter().map(|(corner, _)| *corner).collect();
        // From a corner of the triangle that gave the plane.
        let own = solid.triangles[first as usize].corners;
        let start = ring.iter().position(|c| own.contains(c));
        ring.rotate_left(start.unwrap_or(0));
        faces.push((solid.triangles[first as usize].normal, ring));
    }
    let needed = needed_corners(solid, &faces);
    (faces, needed)
}

/// The corners of `faces` but those that only two faces share and that lie on a straight edge but
/// for a hair. Of two such beside each other one stays, so what goes is always near what stays.
fn needed_corners(solid: &Builder<'_>, faces: &[Ring]) -> Vec<u32> {
    let mut uses: BTreeMap<u32, u32> = BTreeMap::new();
    for corner in faces.iter().flat_map(|(_, ring)| ring) {
        *uses.entry(*corner).or_default() += 1;
    }
    for (_, ring) in faces {
        let count = ring.len();
        for i in 0..count {
            let three = [i, i + 1, i + 2].map(|k| ring[k % count]);
            let [before, at, after] = three.map(|c| solid.at[c as usize]);
            let straight = to_segment(at, before, after) <= solid.hair;
            let [before, own, after] = three.map(|c| uses[&c]);
            if straight && own == 2 && before > 0 && after > 0 {
                uses.insert(three[1], 0);
            }
        }
    }
    uses.retain(|_, count| *count > 0);
    uses.into_keys().collect()
}

/// A normal, and the corners around a face.
type Ring = (P, Vec<u32>);

/// A face while it grows.
struct Face {
    /// The first triangle, whose plane it has.
    first: u32,
    triangles: Vec<u32>,
    /// Its corners around it, each with the triangle beyond the edge that starts there.
    ring: Vec<(u32, u32)>,
}

impl Face {
    /// The free triangles around `first` whose corners are within a hair of its plane. Each one
    /// keeps the ring a ring that does not touch itself, and with `convex` one that is convex.
    fn grow(solid: &Builder<'_>, taken: &[bool], first: u32, convex: bool) -> Self {
        let Triangle {
            corners, across, ..
        } = solid.triangles[first as usize];
        let mut face = Self {
            first,
            triangles: vec![first],
            ring: corners.into_iter().zip(across).collect(),
        };
        let (mut i, mut tried) = (0, 0);
        while tried < face.ring.len() {
            i %= face.ring.len();
            let beyond = face.ring[i].1;
            let free = !taken[beyond as usize] && !face.triangles.contains(&beyond);
            let ring = if free { face.with(solid, i) } else { None };
            if let Some(ring) = ring {
                let before = std::mem::replace(&mut face.ring, ring);
                if convex && !face.is_convex(solid) {
                    face.ring = before;
                } else {
                    face.triangles.push(beyond);
                    tried = 0;
                    continue;
                }
            }
            tried += 1;
            i += 1;
        }
        face
    }

    /// The ring with the triangle beyond edge `i`, if that is near the plane and leaves one ring.
    fn with(&self, solid: &Builder<'_>, i: usize) -> Option<Vec<(u32, u32)>> {
        let count = self.ring.len();
        let (from, beyond) = self.ring[i];
        let triangle = &solid.triangles[beyond as usize];
        // It has the edge the other way: from its corner `k + 1`, which is `from`, back to `k`.
        let k = (0..3).find(|k| triangle.corners[(k + 1) % 3] == from)?;
        let far = triangle.corners[(k + 2) % 3];
        let (there, back) = (triangle.across[(k + 1) % 3], triangle.across[(k + 2) % 3]);
        // A sharp edge folds back under the plane: a corner on it is not inside this face.
        let normal = solid.triangles[self.first as usize].normal;
        if solid.height(self.first, far) < -solid.hair || dot(normal, triangle.normal) <= 0.0 {
            return None;
        }
        let mut ring = self.ring.clone();
        if self.ring[(i + 2) % count].0 == far {
            // The next edge of the ring is its own too, so the corner between them is inside.
            // Beside the edge before this one it waits for the turn of that edge.
            ring[i].1 = there;
            ring.remove((i + 1) % count);
        } else if self.ring.iter().any(|(corner, _)| *corner == far) {
            return None;
        } else {
            ring[i].1 = there;
            ring.insert(i + 1, (far, back));
        }
        Some(ring)
    }

    /// Whether no corner is farther than a hair inside the line of those beside it.
    fn is_convex(&self, solid: &Builder<'_>) -> bool {
        let count = self.ring.len();
        let normal = solid.triangles[self.first as usize].normal;
        (0..count).all(|i| {
            let corner = |k: usize| solid.at[self.ring[(i + k) % count].0 as usize];
            let inward = unit(cross(normal, sub(corner(2), corner(0))));
            dot(inward, sub(corner(1), corner(0))) <= solid.hair
        })
    }
}

pub(crate) fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn length(a: P) -> f64 {
    dot(a, a).sqrt()
}

/// `a` with a length of one, or nothing at all when it has none.
pub(crate) fn unit(a: P) -> P {
    let length = length(a);
    if length > 0.0 {
        a.map(|x| x / length)
    } else {
        [0.0; 3]
    }
}

/// How far `q` is from the segment from `a` to `b`, which are two places.
fn to_segment(q: P, a: P, b: P) -> f64 {
    let (along, from) = (sub(b, a), sub(q, a));
    let part = (dot(from, along) / dot(along, along)).clamp(0.0, 1.0);
    length(sub(from, along.map(|x| x * part)))
}

/// The normal of a triangle, of length one, and twice its area. Its products are held to twice
/// the digits: the normal of a sliver is what is left when nearly all of them cancel.
fn normal_of(corners: [P; 3]) -> (P, f64) {
    let along = |k: usize| [0, 1, 2].map(|i| DoubleDouble::from_sum(corners[k][i], -corners[0][i]));
    let (u, v) = (along(1), along(2));
    let normal = [(1, 2), (2, 0), (0, 1)].map(|(i, j)| (u[i] * v[j] - u[j] * v[i]).to_f64());
    (unit(normal), length(normal))
}

#[cfg(test)]
#[path = "hull_tests.rs"]
mod tests;
