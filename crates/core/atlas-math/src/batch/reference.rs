//! Scalar reference implementations: the **definition** of each kernel. They are simple loops
//! over plain slices, written for clarity, and the batch kernels must agree with them bit for
//! bit. They are also the baseline the benchmarks compare against.

// Lane loops index fixed-size blocks (no bounds checks) and combine comparisons with `&` on
// purpose: both keep the loop branch-free so it vectorises. Short names follow the notation.

use super::kernels::Affine;
use super::{Lane, LANES};

/// Reference of [`transform_points`](super::transform_points).
pub fn transform_points<T: Lane>(m: &Affine<T>, src: &[[T; 3]], dst: &mut Vec<[T; 3]>) {
    let c = &m.columns;
    dst.clear();
    dst.extend(src.iter().map(|&[x, y, z]| {
        [
            ((c[0][0] * x + c[1][0] * y) + c[2][0] * z) + c[3][0],
            ((c[0][1] * x + c[1][1] * y) + c[2][1] * z) + c[3][1],
            ((c[0][2] * x + c[1][2] * y) + c[2][2] * z) + c[3][2],
        ]
    }));
}

/// Reference of [`dist2_filter`](super::dist2_filter).
pub fn dist2_filter<T: Lane>(points: &[[T; 3]], center: [T; 3], radius2: T, out: &mut Vec<usize>) {
    out.clear();
    for (i, p) in points.iter().enumerate() {
        let (dx, dy, dz) = (p[0] - center[0], p[1] - center[1], p[2] - center[2]);
        if ((dx * dx + dy * dy) + dz * dz) <= radius2 {
            out.push(i);
        }
    }
}

/// Reference of [`points_in_aabb`](super::points_in_aabb).
pub fn points_in_aabb<T: Lane>(points: &[[T; 3]], min: [T; 3], max: [T; 3], out: &mut Vec<usize>) {
    out.clear();
    for (i, p) in points.iter().enumerate() {
        if (0..3).all(|a| p[a] >= min[a] && p[a] <= max[a]) {
            out.push(i);
        }
    }
}

/// Reference of [`aabb_overlap`](super::aabb_overlap).
pub fn aabb_overlap<T: Lane>(
    mins: &[[T; 3]],
    maxs: &[[T; 3]],
    query_min: [T; 3],
    query_max: [T; 3],
    out: &mut Vec<usize>,
) {
    out.clear();
    for (i, (lo, hi)) in mins.iter().zip(maxs).enumerate() {
        if (0..3).all(|a| lo[a] <= query_max[a] && hi[a] >= query_min[a]) {
            out.push(i);
        }
    }
}

/// Reference of [`dot_sum`](super::dot_sum).
#[must_use]
pub fn dot_sum<T: Lane>(a: &[[T; 3]], b: &[[T; 3]]) -> T {
    let mut acc = [T::ZERO; LANES];
    for (i, (p, q)) in a.iter().zip(b).enumerate() {
        acc[i % LANES] = acc[i % LANES] + ((p[0] * q[0] + p[1] * q[1]) + p[2] * q[2]);
    }
    sum_lanes(acc)
}

/// Reference of [`bounds`](super::bounds): per-lane extremes (point `i` goes to lane
/// `i % 8`, every lane starts from the first point), then lanes combined in order.
#[must_use]
pub fn bounds<T: Lane>(points: &[[T; 3]]) -> Option<([T; 3], [T; 3])> {
    let first = *points.first()?;
    let mut lo = [first; LANES];
    let mut hi = [first; LANES];
    for (i, p) in points.iter().enumerate() {
        for a in 0..3 {
            if p[a] < lo[i % LANES][a] {
                lo[i % LANES][a] = p[a];
            }
            if p[a] > hi[i % LANES][a] {
                hi[i % LANES][a] = p[a];
            }
        }
    }
    let (mut min, mut max) = (lo[0], hi[0]);
    for l in 1..LANES {
        for a in 0..3 {
            if lo[l][a] < min[a] {
                min[a] = lo[l][a];
            }
            if hi[l][a] > max[a] {
                max[a] = hi[l][a];
            }
        }
    }
    Some((min, max))
}

/// The fixed combination of eight lanes, written out on its own (not shared with the kernels):
/// pairs `(0,1)`, `(2,3)`, `(4,5)`, `(6,7)`, then those results in pairs, then the two halves.
fn sum_lanes<T: Lane>(l: [T; LANES]) -> T {
    let pairs = [l[0] + l[1], l[2] + l[3], l[4] + l[5], l[6] + l[7]];
    let halves = [pairs[0] + pairs[1], pairs[2] + pairs[3]];
    halves[0] + halves[1]
}
