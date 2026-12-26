//! The kernels. Each one is a loop over blocks of eight lanes without indexing slices or
//! branching inside the block, so the compiler vectorises it; its definition (including the
//! order of the operations) is written in [`reference`](super::reference).
//!
//! Each public function only unpacks its containers into slices of blocks and calls a private
//! function that zips those slices directly. That shape matters: the same loop written over an
//! iterator built from the container (`.zip().map()`) was measured to be about three times
//! slower, because the compiler no longer proved the three columns have the same length.

// Lane loops index fixed-size blocks (no bounds checks) and combine comparisons with `&` on
// purpose: both keep the loop branch-free so it vectorises. Short names follow the notation.
#![expect(
    clippy::needless_range_loop,
    reason = "Lane loops index fixed-size blocks (no bounds checks) and combine comparisons with `&` on purpose: both keep the loop branch-free so it vectorises. Short names follow the notation"
)]

use super::{Block, Lane, SoaVec3, LANES};

/// An affine transform `p' = c0 * x + c1 * y + c2 * z + c3`, columns in order. The operation
/// order of each component is `((c0 * x + c1 * y) + c2 * z) + c3`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine<T: Lane> {
    /// The three basis columns and the translation.
    pub columns: [[T; 3]; 4],
}

/// Writes the transformed points into `dst` (resized to the length of `src`, memory reused).
pub fn transform_points<T: Lane>(m: &Affine<T>, src: &SoaVec3<T>, dst: &mut SoaVec3<T>) {
    dst.resize_zeroed(src.len());
    transform(
        &m.columns,
        [&src.x, &src.y, &src.z],
        [&mut dst.x, &mut dst.y, &mut dst.z],
    );
}

fn transform<T: Lane>(c: &[[T; 3]; 4], src: [&[Block<T>]; 3], dst: [&mut [Block<T>]; 3]) {
    let [sx, sy, sz] = src;
    let [dx, dy, dz] = dst;
    let out = dx.iter_mut().zip(dy.iter_mut()).zip(dz.iter_mut());
    for (((bx, by), bz), ((ox, oy), oz)) in sx.iter().zip(sy).zip(sz).zip(out) {
        // Results go through locals and are stored as whole blocks.
        let (mut rx, mut ry, mut rz) = ([T::ZERO; LANES], [T::ZERO; LANES], [T::ZERO; LANES]);
        for l in 0..LANES {
            let (x, y, z) = (bx.0[l], by.0[l], bz.0[l]);
            rx[l] = ((c[0][0] * x + c[1][0] * y) + c[2][0] * z) + c[3][0];
            ry[l] = ((c[0][1] * x + c[1][1] * y) + c[2][1] * z) + c[3][1];
            rz[l] = ((c[0][2] * x + c[1][2] * y) + c[2][2] * z) + c[3][2];
        }
        (ox.0, oy.0, oz.0) = (rx, ry, rz);
    }
}

/// Fills `out` (cleared first) with the index of every point whose squared distance to
/// `center` is at most `radius2`, in increasing order. The squared distance is
/// `((dx*dx)+(dy*dy))+(dz*dz)`.
pub fn dist2_filter<T: Lane>(
    points: &SoaVec3<T>,
    center: [T; 3],
    radius2: T,
    out: &mut Vec<usize>,
) {
    let len = points.len();
    let full = len / LANES;
    out.clear();
    let (x, y, z) = (&points.x, &points.y, &points.z);
    for (i, ((bx, by), bz)) in x[..full].iter().zip(&y[..full]).zip(&z[..full]).enumerate() {
        emit_all(sphere_hits(bx, by, bz, center, radius2), i * LANES, out);
    }
    if !len.is_multiple_of(LANES) {
        let hit = sphere_hits(&x[full], &y[full], &z[full], center, radius2);
        emit_tail(hit, full * LANES, len, out);
    }
}

#[inline(always)]
#[expect(
    clippy::inline_always,
    reason = "measured: with plain `inline` the loop is 2-3 times slower"
)]
fn sphere_hits<T: Lane>(
    bx: &Block<T>,
    by: &Block<T>,
    bz: &Block<T>,
    c: [T; 3],
    r2: T,
) -> [u8; LANES] {
    let mut hit = [0_u8; LANES];
    for l in 0..LANES {
        let (dx, dy, dz) = (bx.0[l] - c[0], by.0[l] - c[1], bz.0[l] - c[2]);
        hit[l] = u8::from(((dx * dx + dy * dy) + dz * dz) <= r2);
    }
    hit
}

/// Fills `out` (cleared first) with the index of every point inside the box `[min, max]`
/// (bounds included), in increasing order.
pub fn points_in_aabb<T: Lane>(
    points: &SoaVec3<T>,
    min: [T; 3],
    max: [T; 3],
    out: &mut Vec<usize>,
) {
    let len = points.len();
    let full = len / LANES;
    out.clear();
    let (x, y, z) = (&points.x, &points.y, &points.z);
    for (i, ((bx, by), bz)) in x[..full].iter().zip(&y[..full]).zip(&z[..full]).enumerate() {
        emit_all(inside_hits(bx, by, bz, min, max), i * LANES, out);
    }
    if !len.is_multiple_of(LANES) {
        let hit = inside_hits(&x[full], &y[full], &z[full], min, max);
        emit_tail(hit, full * LANES, len, out);
    }
}

#[inline(always)]
#[expect(clippy::inline_always, reason = "measured, see `sphere_hits`")]
fn inside_hits<T: Lane>(
    bx: &Block<T>,
    by: &Block<T>,
    bz: &Block<T>,
    min: [T; 3],
    max: [T; 3],
) -> [u8; LANES] {
    let ([x0, y0, z0], [x1, y1, z1]) = (min, max);
    let mut hit = [0_u8; LANES];
    for l in 0..LANES {
        hit[l] = u8::from(bx.0[l] >= x0)
            & u8::from(bx.0[l] <= x1)
            & u8::from(by.0[l] >= y0)
            & u8::from(by.0[l] <= y1)
            & u8::from(bz.0[l] >= z0)
            & u8::from(bz.0[l] <= z1);
    }
    hit
}

/// Fills `out` (cleared first) with the index of every box `[mins[i], maxs[i]]` that overlaps
/// the query box (touching counts), in increasing order. When `mins` and `maxs` differ in
/// length, the extra boxes of the longer one are ignored.
pub fn aabb_overlap<T: Lane>(
    mins: &SoaVec3<T>,
    maxs: &SoaVec3<T>,
    query_min: [T; 3],
    query_max: [T; 3],
    out: &mut Vec<usize>,
) {
    let len = mins.len().min(maxs.len());
    let full = len / LANES;
    out.clear();
    let (lx, ly, lz) = (&mins.x, &mins.y, &mins.z);
    let (hx, hy, hz) = (&maxs.x, &maxs.y, &maxs.z);
    let low = lx[..full].iter().zip(&ly[..full]).zip(&lz[..full]);
    let high = hx[..full].iter().zip(&hy[..full]).zip(&hz[..full]);
    for (i, (((ax, ay), az), ((bx, by), bz))) in low.zip(high).enumerate() {
        let hit = overlap_hits([ax, ay, az], [bx, by, bz], query_min, query_max);
        emit_all(hit, i * LANES, out);
    }
    if !len.is_multiple_of(LANES) {
        let hit = overlap_hits(
            [&lx[full], &ly[full], &lz[full]],
            [&hx[full], &hy[full], &hz[full]],
            query_min,
            query_max,
        );
        emit_tail(hit, full * LANES, len, out);
    }
}

#[inline(always)]
#[expect(clippy::inline_always, reason = "measured, see `sphere_hits`")]
fn overlap_hits<T: Lane>(
    lo: [&Block<T>; 3],
    hi: [&Block<T>; 3],
    query_min: [T; 3],
    query_max: [T; 3],
) -> [u8; LANES] {
    let ([ax, ay, az], [bx, by, bz]) = (lo, hi);
    let mut hit = [0_u8; LANES];
    for l in 0..LANES {
        hit[l] = u8::from(ax.0[l] <= query_max[0])
            & u8::from(bx.0[l] >= query_min[0])
            & u8::from(ay.0[l] <= query_max[1])
            & u8::from(by.0[l] >= query_min[1])
            & u8::from(az.0[l] <= query_max[2])
            & u8::from(bz.0[l] >= query_min[2]);
    }
    hit
}

/// Appends the indices of the lanes of `hit` that are 1 (lane `l` is point `base + l`). A block
/// with no hit costs one comparison of eight bytes, so the cost follows the number of hits.
/// The length check of the last, partial block is not here: it lives in [`emit_tail`], because
/// keeping it in the hot loop was measured to stop the compiler from vectorising the
/// comparisons of the box filters (2.5 times slower).
#[inline(always)]
#[expect(clippy::inline_always, reason = "measured, see `sphere_hits`")]
fn emit_all(hit: [u8; LANES], base: usize, out: &mut Vec<usize>) {
    if u64::from_ne_bytes(hit) == 0 {
        return;
    }
    for (l, h) in hit.iter().enumerate() {
        if *h != 0 {
            out.push(base + l);
        }
    }
}

/// Like [`emit_all`] for the partial block at the end: lanes at or after `len` are padding.
fn emit_tail(hit: [u8; LANES], base: usize, len: usize, out: &mut Vec<usize>) {
    for (l, h) in hit.iter().enumerate() {
        if *h != 0 && base + l < len {
            out.push(base + l);
        }
    }
}

/// The sum over `i` of `dot(a[i], b[i])` with a fixed shape: lane `k` of eight accumulators
/// adds the products of the points `i` with `i % 8 == k` in order, and the lanes are then
/// combined as `((l0+l1)+(l2+l3))+((l4+l5)+(l6+l7))`. Each product is
/// `(ax*bx + ay*by) + az*bz`. The shape does not depend on the CPU, so the result is the same
/// bits everywhere.
#[must_use]
pub fn dot_sum<T: Lane>(a: &SoaVec3<T>, b: &SoaVec3<T>) -> T {
    let len = a.len().min(b.len());
    let full = len / LANES;
    let mut acc = [T::ZERO; LANES];
    let (ax, ay, az) = (&a.x[..full], &a.y[..full], &a.z[..full]);
    let (bx, by, bz) = (&b.x[..full], &b.y[..full], &b.z[..full]);
    let left = ax.iter().zip(ay).zip(az);
    let right = bx.iter().zip(by).zip(bz);
    for (((px, py), pz), ((qx, qy), qz)) in left.zip(right) {
        for l in 0..LANES {
            acc[l] = acc[l] + ((px.0[l] * qx.0[l] + py.0[l] * qy.0[l]) + pz.0[l] * qz.0[l]);
        }
    }
    let tail = len % LANES;
    if tail > 0 {
        let (px, py, pz) = (&a.x[full], &a.y[full], &a.z[full]);
        let (qx, qy, qz) = (&b.x[full], &b.y[full], &b.z[full]);
        for l in 0..tail {
            acc[l] = acc[l] + ((px.0[l] * qx.0[l] + py.0[l] * qy.0[l]) + pz.0[l] * qz.0[l]);
        }
    }
    tree(acc)
}

/// Combines eight lanes as `((l0+l1)+(l2+l3))+((l4+l5)+(l6+l7))`.
pub(crate) fn tree<T: Lane>(l: [T; LANES]) -> T {
    ((l[0] + l[1]) + (l[2] + l[3])) + ((l[4] + l[5]) + (l[6] + l[7]))
}

fn update<T: Lane>(lo: &mut [[T; LANES]; 3], hi: &mut [[T; LANES]; 3], l: usize, v: [T; 3]) {
    for axis in 0..3 {
        if v[axis] < lo[axis][l] {
            lo[axis][l] = v[axis];
        }
        if v[axis] > hi[axis][l] {
            hi[axis][l] = v[axis];
        }
    }
}

/// The smallest box containing every point, or `None` for no points. Point `i` updates lane
/// `i % 8` (a value replaces the extreme only if strictly smaller or larger), every lane starts
/// from the first point, and the lanes are combined in order: the same bits on every CPU.
#[must_use]
pub fn bounds<T: Lane>(points: &SoaVec3<T>) -> Option<([T; 3], [T; 3])> {
    let first = points.get(0)?;
    let mut lo = [[first[0]; LANES], [first[1]; LANES], [first[2]; LANES]];
    let mut hi = lo;
    let full = points.full_blocks();
    let (xs, ys, zs) = (&points.x[..full], &points.y[..full], &points.z[..full]);
    for ((x, y), z) in xs.iter().zip(ys).zip(zs) {
        for l in 0..LANES {
            update(&mut lo, &mut hi, l, [x.0[l], y.0[l], z.0[l]]);
        }
    }
    if points.tail() > 0 {
        let (x, y, z) = (&points.x[full], &points.y[full], &points.z[full]);
        for l in 0..points.tail() {
            update(&mut lo, &mut hi, l, [x.0[l], y.0[l], z.0[l]]);
        }
    }
    let combine = |lanes: &[T; LANES], less: bool| {
        let mut m = lanes[0];
        for v in &lanes[1..] {
            if (less && *v < m) || (!less && *v > m) {
                m = *v;
            }
        }
        m
    };
    Some((
        [
            combine(&lo[0], true),
            combine(&lo[1], true),
            combine(&lo[2], true),
        ],
        [
            combine(&hi[0], false),
            combine(&hi[1], false),
            combine(&hi[2], false),
        ],
    ))
}
