//! Small geometric kernels shared by the shapes, the contacts and the queries: dot products,
//! closest points on and between segments, the distance from a segment to a box, and where a
//! line crosses a ball or a capsule. All of them are exact closed forms (no iteration), so the
//! result is a function of the inputs alone.

#![expect(
    clippy::many_single_char_names,
    reason = "the closed forms keep the names of the literature (a, b, c, e, f, d, o, r)"
)]

use atlas_math::Real;

/// Relative size below which two segment directions count as parallel (`a·e − b²` against
/// `a·e`).
// fixed: far above the rounding of the cross term, far below any visible angle
const PARALLEL: Real = 1e-12;

pub(crate) fn dot<const D: usize>(a: &[Real; D], b: &[Real; D]) -> Real {
    let mut s = 0.0;
    for i in 0..D {
        s += a[i] * b[i];
    }
    s
}

pub(crate) fn sub<const D: usize>(a: &[Real; D], b: &[Real; D]) -> [Real; D] {
    let mut out = [0.0; D];
    for i in 0..D {
        out[i] = a[i] - b[i];
    }
    out
}

/// `a + s * b`.
pub(crate) fn add_scaled<const D: usize>(a: &[Real; D], s: Real, b: &[Real; D]) -> [Real; D] {
    let mut out = *a;
    for i in 0..D {
        out[i] += s * b[i];
    }
    out
}

/// The parameter in `[0, 1]` of the point of segment `p + t·d` closest to `q`.
pub(crate) fn closest_on_segment<const D: usize>(
    p: &[Real; D],
    d: &[Real; D],
    q: &[Real; D],
) -> Real {
    let len_sq = dot(d, d);
    if len_sq <= Real::MIN_POSITIVE {
        return 0.0;
    }
    (dot(&sub(q, p), d) / len_sq).clamp(0.0, 1.0)
}

/// The parameters `(s, t)` of the closest points of segments `p1 + s·d1` and `p2 + t·d2`
/// (closed-form, after Ericson, *Real-Time Collision Detection*, 5.1.9). When the segments are
/// parallel, `s` is the middle of the range where they overlap (or the end of the first segment
/// nearest to the second), so the answer does not jump to an end.
pub(crate) fn closest_between_segments<const D: usize>(
    p1: &[Real; D],
    d1: &[Real; D],
    p2: &[Real; D],
    d2: &[Real; D],
) -> (Real, Real) {
    let r = sub(p1, p2);
    let a = dot(d1, d1);
    let e = dot(d2, d2);
    let f = dot(d2, &r);
    let tiny = Real::MIN_POSITIVE;
    if a <= tiny && e <= tiny {
        return (0.0, 0.0);
    }
    if a <= tiny {
        return (0.0, (f / e).clamp(0.0, 1.0));
    }
    let c = dot(d1, &r);
    if e <= tiny {
        return ((-c / a).clamp(0.0, 1.0), 0.0);
    }
    let b = dot(d1, d2);
    let denom = a * e - b * b;
    let s = if denom > PARALLEL * a * e {
        ((b * f - c * e) / denom).clamp(0.0, 1.0)
    } else {
        // Parallel: the ends of the second segment projected on the first.
        let t0 = -c / a;
        let t1 = dot(d1, &sub(&add_scaled(p2, 1.0, d2), p1)) / a;
        let (lo, hi) = (t0.min(t1).max(0.0), t0.max(t1).min(1.0));
        if lo <= hi {
            0.5 * (lo + hi)
        } else if t0.max(t1) < 0.0 {
            0.0
        } else {
            1.0
        }
    };
    let mut t = (b * s + f) / e;
    let s = if t < 0.0 {
        t = 0.0;
        (-c / a).clamp(0.0, 1.0)
    } else if t > 1.0 {
        t = 1.0;
        ((b - c) / a).clamp(0.0, 1.0)
    } else {
        s
    };
    (s, t)
}

/// The squared distance from the segment `s0 + t·e` (`t` in `[0, 1]`) to the box `[-half,
/// half]`, both in the box's frame, and the `t` where it is reached (the smallest such `t` on a
/// tie). The squared distance is convex and quadratic between the `t` where the segment crosses
/// a face plane, so each piece is minimised in closed form; no sorting or allocation.
pub(crate) fn segment_box_distance_sq<const D: usize>(
    s0: &[Real; D],
    e: &[Real; D],
    half: &[Real; D],
) -> (Real, Real) {
    let point_at = |t: Real| add_scaled(s0, t, e);
    let dist_sq = |p: &[Real; D]| {
        let mut sq = 0.0;
        for i in 0..D {
            let over = (p[i] - half[i]).max(0.0) + (-half[i] - p[i]).max(0.0);
            sq += over * over;
        }
        sq
    };
    // Candidate breakpoints: 0 and every crossing of a face plane inside (0, 1).
    let breakpoint = |k: usize| -> Option<Real> {
        if k == 0 {
            return Some(0.0);
        }
        let (axis, sign) = ((k - 1) / 2, if k % 2 == 1 { 1.0 } else { -1.0 });
        if e[axis] == 0.0 {
            return None;
        }
        let t = (sign * half[axis] - s0[axis]) / e[axis];
        (t > 0.0 && t < 1.0).then_some(t)
    };
    let count = 2 * D + 1;
    let (mut best_sq, mut best_t) = (Real::INFINITY, 0.0);
    for k in 0..count {
        let Some(lo) = breakpoint(k) else { continue };
        let mut hi: Real = 1.0;
        for j in 0..count {
            if let Some(t) = breakpoint(j) {
                if t > lo && t < hi {
                    hi = t;
                }
            }
        }
        // On (lo, hi) each axis is either inside its slab or beyond one face.
        let mid = point_at(0.5 * (lo + hi));
        let (mut num, mut den) = (0.0, 0.0);
        for i in 0..D {
            let face = if mid[i] > half[i] {
                half[i]
            } else if mid[i] < -half[i] {
                -half[i]
            } else {
                continue;
            };
            num += e[i] * (s0[i] - face);
            den += e[i] * e[i];
        }
        let t = if den > 0.0 {
            (-num / den).clamp(lo, hi)
        } else {
            lo
        };
        // The middle counts too: a piece inside every slab is at distance 0 there, while its
        // ends lie on face planes where rounding can leave a tiny positive distance.
        for candidate in [lo, t, 0.5 * (lo + hi), hi] {
            let sq = dist_sq(&point_at(candidate));
            if sq < best_sq || (sq <= best_sq && candidate < best_t) {
                best_sq = sq;
                best_t = candidate;
            }
        }
    }
    (best_sq, best_t)
}

/// Where the line `o + t·d` is inside the ball `(center, radius)`: `(enter, exit)` with no
/// clamping, or `None` if it misses it or `d` is zero. It is measured from the point of the line
/// nearest the centre: the textbook `b² − a·c` takes the radius from the square of the distance to
/// `o`, which rounds a small ball far away to nothing or to a wrong size.
pub(crate) fn ball_span<const D: usize>(
    center: &[Real; D],
    radius: Real,
    o: &[Real; D],
    d: &[Real; D],
) -> Option<(Real, Real)> {
    let oc = sub(o, center);
    let a = dot(d, d);
    if a <= Real::MIN_POSITIVE {
        return None;
    }
    let middle = -dot(d, &oc) / a;
    let nearest = add_scaled(&oc, middle, d);
    let inside = radius * radius - dot(&nearest, &nearest);
    if inside < 0.0 {
        return None;
    }
    let reach = (inside / a).sqrt();
    Some((middle - reach, middle + reach))
}

/// Where the line `o + t·d` is inside the capsule around the segment `p0 + s·axis` (`s` in
/// `[0, 1]`) with `radius`: the union of its two end balls and its cylinder, which is one span
/// because the capsule is convex. `None` if it misses it or `d` is zero.
pub(crate) fn capsule_span<const D: usize>(
    p0: &[Real; D],
    axis: &[Real; D],
    radius: Real,
    o: &[Real; D],
    d: &[Real; D],
) -> Option<(Real, Real)> {
    let p1 = add_scaled(p0, 1.0, axis);
    let mut span: Option<(Real, Real)> = None;
    let mut merge = |s: Option<(Real, Real)>| {
        if let Some((lo, hi)) = s {
            span = Some(span.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
        }
    };
    merge(ball_span(p0, radius, o, d));
    merge(ball_span(&p1, radius, o, d));
    merge(cylinder_span(p0, axis, radius, o, d));
    span
}

/// Where the line is inside the finite cylinder (no caps) around `p0 + s·axis`.
fn cylinder_span<const D: usize>(
    p0: &[Real; D],
    axis: &[Real; D],
    radius: Real,
    o: &[Real; D],
    d: &[Real; D],
) -> Option<(Real, Real)> {
    let dd = dot(axis, axis);
    if dd <= Real::MIN_POSITIVE || dot(d, d) <= Real::MIN_POSITIVE {
        return None;
    }
    let m = sub(o, p0);
    let (md, nd) = (dot(&m, axis), dot(d, axis));
    // Between the two end planes: 0 <= md + t·nd <= dd.
    let (slab_lo, slab_hi) = if nd == 0.0 {
        if md < 0.0 || md > dd {
            return None;
        }
        (Real::NEG_INFINITY, Real::INFINITY)
    } else {
        let (t0, t1) = (-md / nd, (dd - md) / nd);
        (t0.min(t1), t0.max(t1))
    };
    // Inside the infinite cylinder: seen along the axis, the line is inside a ball.
    let (m, across) = (
        add_scaled(&m, -md / dd, axis),
        add_scaled(d, -nd / dd, axis),
    );
    let (lo, hi) = if dot(&across, &across) <= PARALLEL * dot(d, d) {
        // Along the axis: inside the whole line or nowhere.
        if dot(&m, &m) > radius * radius {
            return None;
        }
        (Real::NEG_INFINITY, Real::INFINITY)
    } else {
        ball_span(&[0.0; D], radius, &m, &across)?
    };
    let (lo, hi) = (lo.max(slab_lo), hi.min(slab_hi));
    (lo <= hi).then_some((lo, hi))
}
