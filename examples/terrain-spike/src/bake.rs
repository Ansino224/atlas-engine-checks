//! Tiles of baked triangles with a bounded error: greedy insertion (Garland and Heckbert, 1995)
//! into a Delaunay triangulation. The point of the ground that is farthest from the triangles
//! goes in next, so every coarser level is a prefix of the same list of vertices.

use std::collections::BinaryHeap;

use crate::field::{Field, STEP};
use crate::grid::grid_indices;

/// Cells along the side of a tile (a block size of the field).
// fixed: a corner fits in 8 bits, so a vertex is 4 bytes
pub const TILE: usize = 128;
/// The largest error of each level at a sample, in metres. The first is
/// the ground itself.
// fixed: from two height steps, doubled from one level to the next
pub const ERRORS: [f64; 10] = [
    0.0,
    1.0 / 64.0,
    1.0 / 32.0,
    1.0 / 16.0,
    0.125,
    0.25,
    0.5,
    1.0,
    2.0,
    4.0,
];
/// No triangle on the other side of an edge.
const NONE: u32 = u32::MAX; // fixed: no index gets there

/// Height steps a skirt hangs under the side of a tile: the widest gap two levels can leave.
pub fn drop_of() -> u16 {
    (2.0 * ERRORS[ERRORS.len() - 1] / STEP) as u16
}

/// The indices of one level: the ground first, the skirt after it.
pub struct Level {
    /// Three per triangle.
    pub indices: Vec<u32>,
    /// How many of them are ground.
    #[cfg(test)]
    pub ground: usize,
}

/// A baked tile.
pub struct Mesh {
    /// `x`, `z` (8 bits each, in cells from the corner of the tile) and height step (16 bits).
    pub vertices: Vec<u32>,
    /// From the smallest error to the largest.
    pub levels: Vec<Level>,
}

impl Mesh {
    /// `x`, `z` and height step of a vertex.
    pub fn unpack(vertex: u32) -> [u16; 3] {
        [vertex & 0xff, (vertex >> 8) & 0xff, vertex >> 16].map(|v| v as u16)
    }

    /// The indices of a level without its skirt.
    #[cfg(test)]
    pub fn ground(&self, level: usize) -> &[u32] {
        let level = &self.levels[level];
        &level.indices[..level.ground]
    }
}

/// Bakes tile (`tile[0]`, `tile[1]`) with the levels of [`ERRORS`] from `first` on.
///
/// Level 0 is every sample row by row, with the same indices in every tile; the other levels
/// then use the same vertices. Without level 0 only the vertices of level `first` are kept.
pub fn bake(field: &Field, tile: [usize; 2], first: usize, skirts: bool) -> Mesh {
    let origin = tile.map(|t| t * TILE);
    let mut work = Delaunay::new(field, origin);
    let mut found = Vec::new();
    for error in ERRORS[first.max(1)..].iter().rev() {
        work.refine((error / STEP) as f32);
        while work.settle() {
            work.look_again();
            work.refine((error / STEP) as f32);
        }
        found.push((work.corners.clone(), work.border()));
    }
    let mut vertices = work.vertices;
    if first == 0 {
        let row = TILE as u32 + 1;
        for (corners, border) in &mut found {
            for i in corners.iter_mut().chain(border.as_flattened_mut()) {
                let [x, z, _] = Mesh::unpack(vertices[*i as usize]);
                *i = u32::from(z) * row + u32::from(x);
            }
        }
        let samples = (0..row * row).map(|i| ((i % row) as usize, (i / row) as usize));
        vertices = samples
            .map(|(x, z)| pack(x, z, field.sample(origin[0] + x, origin[1] + z)))
            .collect();
        let (side, last) = (TILE as u32, row * TILE as u32);
        // Round the tile with the ground on the left: x = 0, z = last, x = last, z = 0.
        let border = (0..side).flat_map(|i| {
            [
                [i * row, (i + 1) * row],
                [last + i, last + i + 1],
                [(i + 1) * row + side, i * row + side],
                [i + 1, i],
            ]
        });
        found.push((grid_indices(TILE), border.collect()));
    }
    found.reverse();
    // The skirt: a second, lower copy of each vertex on the side of the tile.
    let mut below = vec![NONE; vertices.len()];
    for (i, below) in below.iter_mut().enumerate() {
        let [x, z, h] = Mesh::unpack(vertices[i]);
        let on_side = |v: u16| v == 0 || usize::from(v) == TILE;
        if skirts && (on_side(x) || on_side(z)) {
            *below = vertices.len() as u32;
            vertices.push(pack(x.into(), z.into(), h.saturating_sub(drop_of())));
        }
    }
    let levels = found.into_iter().map(|(mut indices, border)| {
        #[cfg(test)]
        let ground = indices.len();
        for [a, b] in border.into_iter().filter(|_| skirts) {
            let (c, d) = (below[a as usize], below[b as usize]);
            indices.extend([b, a, c, b, c, d]);
        }
        Level {
            indices,
            #[cfg(test)]
            ground,
        }
    });
    Mesh {
        levels: levels.collect(),
        vertices,
    }
}

fn pack(x: usize, z: usize, height: u16) -> u32 {
    x as u32 | (z as u32) << 8 | u32::from(height) << 16
}

/// The triangulation being refined. Edge `3 * t + i` goes from corner `i` of triangle `t` to the
/// next one. A point is (`z`, `x`), so that a triangle that turns left faces up.
struct Delaunay<'a> {
    field: &'a Field,
    origin: [usize; 2],
    points: Vec<[i64; 2]>,
    vertices: Vec<u32>,
    corners: Vec<u32>,
    /// The same edge seen from the triangle on the other side.
    twins: Vec<u32>,
    /// The worst point of each triangle, and how often the triangle has changed.
    worst: Vec<([i64; 2], u32)>,
    changed: Vec<u32>,
    /// Error in height steps (the bits of a positive float sort as it does), triangle, change.
    queue: BinaryHeap<(u32, u32, u32)>,
}

impl<'a> Delaunay<'a> {
    fn new(field: &'a Field, origin: [usize; 2]) -> Self {
        let mut work = Self {
            field,
            origin,
            points: Vec::new(),
            vertices: Vec::new(),
            corners: Vec::new(),
            twins: Vec::new(),
            worst: Vec::new(),
            changed: Vec::new(),
            queue: BinaryHeap::new(),
        };
        let side = TILE as i64;
        for p in [[0, 0], [side, 0], [side, side], [0, side]] {
            work.add_point(p);
        }
        work.set(0, [0, 1, 2], [NONE; 3]);
        work.set(1, [0, 2, 3], [2, NONE, NONE]);
        work.look_again();
        work
    }

    fn height(&self, p: [i64; 2]) -> i64 {
        let [x, z] = [
            self.origin[0] + p[1] as usize,
            self.origin[1] + p[0] as usize,
        ];
        self.field.sample(x, z).into()
    }

    fn add_point(&mut self, p: [i64; 2]) -> u32 {
        let height = self.height(p) as u16;
        self.points.push(p);
        self.vertices
            .push(pack(p[1] as usize, p[0] as usize, height));
        self.points.len() as u32 - 1
    }

    /// Writes a triangle and tells its neighbours.
    fn set(&mut self, t: u32, corners: [u32; 3], twins: [u32; 3]) {
        let at = 3 * t as usize;
        if self.corners.len() <= at {
            self.corners.resize(at + 3, 0);
            self.twins.resize(at + 3, NONE);
            self.worst.resize(t as usize + 1, ([0, 0], 0));
        }
        self.corners[at..at + 3].copy_from_slice(&corners);
        self.twins[at..at + 3].copy_from_slice(&twins);
        for (edge, twin) in (3 * t..).zip(twins) {
            if twin != NONE {
                self.twins[twin as usize] = edge;
            }
        }
        self.worst[t as usize].1 += 1;
        self.changed.push(t);
    }

    /// Adds points until every sample is at most `error` height steps off.
    fn refine(&mut self, error: f32) {
        while let Some(&(bits, t, change)) = self.queue.peek() {
            let (point, current) = self.worst[t as usize];
            if change == current {
                if f32::from_bits(bits) <= error {
                    return;
                }
                self.insert(t, point);
                self.look_again();
            } else {
                self.queue.pop();
            }
        }
    }

    fn insert(&mut self, t: u32, point: [i64; 2]) {
        let p = self.add_point(point);
        let at = 3 * t as usize;
        let on = (0..3).find(|i| {
            let (a, b) = (self.corners[at + i], self.corners[at + (i + 1) % 3]);
            turn(self.points[a as usize], self.points[b as usize], point) == 0
        });
        let new = (self.corners.len() / 3) as u32;
        let Some(i) = on else {
            let [a, b, c] = [0, 1, 2].map(|i| self.corners[at + i]);
            let [ab, bc, ca] = [0, 1, 2].map(|i| self.twins[at + i]);
            let (u, v) = (new, new + 1);
            self.set(v, [c, a, p], [ca, NONE, NONE]);
            self.set(u, [b, c, p], [bc, 3 * v + 2, NONE]);
            self.set(t, [a, b, p], [ab, 3 * u + 2, 3 * v + 1]);
            for e in [3 * t, 3 * u, 3 * v] {
                self.legalise(e);
            }
            return;
        };
        // The point is on edge a to b: both triangles beside it become two.
        let [a, b, c] = [0, 1, 2].map(|k| self.corners[at + (i + k) % 3]);
        let [ab, bc, ca] = [0, 1, 2].map(|k| self.twins[at + (i + k) % 3]);
        self.set(new, [c, p, b], [NONE, NONE, bc]);
        self.set(t, [c, a, p], [ca, NONE, 3 * new]);
        let mut check = vec![3 * t, 3 * new + 2];
        if ab != NONE {
            let (u, k) = (ab / 3, ab % 3);
            let [d, bd, da] = {
                let edge = |k: u32| (3 * u + k % 3) as usize;
                [
                    self.corners[edge(k + 2)],
                    self.twins[edge(k + 2)],
                    self.twins[edge(k + 1)],
                ]
            };
            // Edge b to a of `u`, then a to d (`da`), then d to b (`bd`).
            let other = new + 1;
            self.set(other, [d, p, a], [NONE, 3 * t + 1, da]);
            self.set(u, [d, b, p], [bd, 3 * new + 1, 3 * other]);
            check.extend([3 * u, 3 * other + 2]);
        }
        for e in check {
            self.legalise(e);
        }
    }

    /// Turns an edge whose circle holds the corner on the other side, and then the two edges
    /// that this uncovers. The new point is the corner of `edge`'s triangle that is not on it.
    fn legalise(&mut self, edge: u32) {
        let mut open = vec![edge];
        while let Some(e) = open.pop() {
            if self.turn_edge(e, |[a, b, c, d]| in_circle(a, b, c, d) > 0) {
                open.extend([e / 3 * 3, self.twins[e as usize / 3 * 3 + 1] / 3 * 3]);
            }
        }
    }

    /// Gives every square of four points (where either diagonal is right for Delaunay) the
    /// diagonal of the ground, so that a tile with every sample is the ground itself. Returns
    /// whether anything changed.
    fn settle(&mut self) -> bool {
        let mut any = false;
        let uphill = |a: [i64; 2], b: [i64; 2]| (a[0] - b[0]) * (a[1] - b[1]) > 0;
        for e in 0..self.twins.len() as u32 {
            any |= self.turn_edge(e, |[a, b, c, d]| {
                in_circle(a, b, c, d) == 0 && uphill(c, d) && !uphill(a, b)
            });
        }
        any
    }

    /// Replaces an edge by the other diagonal of the two triangles beside it if `wanted` says so
    /// for its ends and the corners opposite: its triangle's own, then the one of its twin.
    fn turn_edge(&mut self, e: u32, wanted: impl Fn([[i64; 2]; 4]) -> bool) -> bool {
        let twin = self.twins[e as usize];
        if twin == NONE {
            return false;
        }
        let (t, u) = (e / 3, twin / 3);
        let next = |e: u32, k: u32| (e / 3 * 3 + (e % 3 + k) % 3) as usize;
        let [x, y, p] = [0, 1, 2].map(|k| self.corners[next(e, k)]);
        let q = self.corners[next(twin, 2)];
        if !wanted([x, y, p, q].map(|i| self.points[i as usize])) {
            return false;
        }
        let (yp, px) = (self.twins[next(e, 1)], self.twins[next(e, 2)]);
        let (xq, qy) = (self.twins[next(twin, 1)], self.twins[next(twin, 2)]);
        self.set(t, [x, q, p], [xq, NONE, px]);
        self.set(u, [q, y, p], [qy, yp, 3 * t + 1]);
        true
    }

    /// Finds the worst sample of each triangle that changed.
    fn look_again(&mut self) {
        let mut changed = std::mem::take(&mut self.changed);
        changed.sort_unstable();
        changed.dedup();
        for t in changed.drain(..) {
            let (error, point) = self.scan(t as usize);
            self.worst[t as usize].0 = point;
            if error > 0.0 {
                let change = self.worst[t as usize].1;
                self.queue.push((error.to_bits(), t, change));
            }
        }
        self.changed = changed;
    }

    fn scan(&self, t: usize) -> (f32, [i64; 2]) {
        let [a, b, c] = [0, 1, 2].map(|i| self.points[self.corners[3 * t + i] as usize]);
        let [ha, hb, hc] = [a, b, c].map(|p| self.height(p));
        let area = turn(a, b, c);
        let (mut worst, mut point) = (0, a);
        let low = |i: usize| a[i].min(b[i]).min(c[i]);
        let high = |i: usize| a[i].max(b[i]).max(c[i]);
        for z in low(0)..=high(0) {
            let mut inside = false;
            for x in low(1)..=high(1) {
                let p = [z, x];
                let (wa, wb, wc) = (turn(b, c, p), turn(c, a, p), turn(a, b, p));
                if wa >= 0 && wb >= 0 && wc >= 0 {
                    inside = true;
                    let off = (self.height(p) * area - wa * ha - wb * hb - wc * hc).abs();
                    if off > worst {
                        (worst, point) = (off, p);
                    }
                } else if inside {
                    break;
                }
            }
        }
        (worst as f32 / area as f32, point)
    }

    /// The edges on the side of the tile, with the ground on their left.
    fn border(&self) -> Vec<[u32; 2]> {
        let edges = 0..self.corners.len();
        edges
            .filter(|e| self.twins[*e] == NONE)
            .map(|e| [self.corners[e], self.corners[e / 3 * 3 + (e % 3 + 1) % 3]])
            .collect()
    }
}

/// Twice the area of a triangle; positive when it turns left.
fn turn(a: [i64; 2], b: [i64; 2], c: [i64; 2]) -> i64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Positive if `d` is inside the circle through `a`, `b` and `c`, which turn left; 0 on it.
fn in_circle(a: [i64; 2], b: [i64; 2], c: [i64; 2], d: [i64; 2]) -> i64 {
    let [a, b, c] = [a, b, c].map(|p| {
        let (x, y) = (p[0] - d[0], p[1] - d[1]);
        [x, y, x * x + y * y]
    });
    a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
        + a[2] * (b[0] * c[1] - b[1] * c[0])
}
