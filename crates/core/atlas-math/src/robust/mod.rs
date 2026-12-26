//! Robust geometric predicates: `orient2d`, `orient3d`, `incircle`, `insphere` (Shewchuk 1997,
//! public domain; [design](../../../../../docs/design/foundations/math-design.md) section 5).
//!
//! Each predicate is the sign of a determinant of the input coordinates and returns that sign
//! **exactly**, never a rounded guess: the determinant is first evaluated in `f64` with a
//! forward error bound (the *filter*, about as cheap as the naive test); only when the bound
//! cannot prove the sign is the determinant recomputed exactly with floating-point expansions
//! (the *exact stage*). Callers get a [`Sign`], so no epsilon can leak into a geometric
//! algorithm.
//!
//! # `f64` only
//! The predicates take `f64` coordinates in every build, including `precision-f32`, where the
//! engine scalar [`Real`](crate::Real) is `f32` (convert with `f64::from`: every `f32` is an
//! exact `f64`, and the predicate is then exact for the `f32` input). A native `f32`
//! predicate would need a different filter and exact stage, and nothing needs one.
//!
//! # Domain and guarantees
//! - Exact for finite coordinates that are zero or have a magnitude in `[2^-100, 2^100]`
//!   (no intermediate overflow or underflow; `insphere` has degree 5, so `2^500` and `2^-500`
//!   are the true limits of the arithmetic). Outside that range: on the large side an
//!   overflow leaves the filter undecided and the exact stage answers [`Sign::Zero`]; on the small
//!   side a product that underflows is covered by no stage (as in Shewchuk's code), so even the
//!   filter can be wrong there (limitation L-math-03).
//! - **Non-finite input** (`NaN` or an infinity in any coordinate) returns [`Sign::Zero`],
//!   the "degenerate" answer, without evaluating anything. The `*_exact` functions and an
//!   exact-stage overflow behave the same way. Callers that must tell the two apart check
//!   `is_finite` on their data once, when it enters the system.
//! - Never panics, never allocates on the filter path; the adaptive stages of `orient2d` and `orient3d` and their exact stages run on the stack; `incircle` and `insphere` exact stages allocate small vectors.
//! - Deterministic on every CPU tier: only `+ - *` and comparisons, no fused multiply-add.
//!
//! # Sign conventions (the same as Shewchuk's)
//! - [`orient2d`]`(a, b, c)` is [`Sign::Pos`] when `a, b, c` are counter-clockwise.
//! - [`orient3d`]`(a, b, c, d)` is [`Sign::Pos`] when `d` lies below the plane through `a, b, c`,
//!   with `a, b, c` counter-clockwise seen from above; it is the sign of the determinant with
//!   rows `a - d`, `b - d`, `c - d`.
//! - [`incircle`]`(a, b, c, d)` is [`Sign::Pos`] when `d` is inside the circle through
//!   counter-clockwise `a, b, c`.
//! - [`insphere`]`(a, b, c, d, e)` is [`Sign::Pos`] when `e` is inside the sphere through
//!   `a, b, c, d`, which must have `orient3d(a, b, c, d) == Pos` (otherwise the sign flips).

#![expect(
    clippy::many_single_char_names,
    clippy::similar_names,
    reason = "Names follow Shewchuk's published formulas (adx, bdx, aexbey, ...) and the paper's one-letter error-free transformations, so they can be compared line by line"
)]

mod adaptive;
mod exact;
mod expansion;
mod filter;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_adaptive;
#[cfg(test)]
mod tests_adversarial;
#[cfg(test)]
mod tests_filter;
#[cfg(test)]
mod tests_underflow;

use std::ops::Neg;

/// The sign of an exactly evaluated quantity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sign {
    /// Negative.
    Neg,
    /// Exactly zero (or non-finite input, see the module documentation).
    Zero,
    /// Positive.
    Pos,
}

impl Sign {
    /// -1, 0 or 1.
    #[must_use]
    pub const fn as_i8(self) -> i8 {
        match self {
            Self::Neg => -1,
            Self::Zero => 0,
            Self::Pos => 1,
        }
    }

    /// The sign of a double: `NaN` and zeros of either sign give [`Sign::Zero`].
    #[must_use]
    pub fn of(x: f64) -> Self {
        if x > 0.0 {
            Self::Pos
        } else if x < 0.0 {
            Self::Neg
        } else {
            Self::Zero
        }
    }

    pub(crate) fn from_i8(s: i8) -> Self {
        match s {
            1 => Self::Pos,
            -1 => Self::Neg,
            _ => Self::Zero,
        }
    }
}

impl Neg for Sign {
    type Output = Self;
    fn neg(self) -> Self {
        match self {
            Self::Neg => Self::Pos,
            Self::Zero => Self::Zero,
            Self::Pos => Self::Neg,
        }
    }
}

/// A 2D point.
pub type P2 = [f64; 2];
/// A 3D point.
pub type P3 = [f64; 3];

/// Cases the batch filters take at a time, on every CPU.
const LANES: usize = 64; // fixed: the results do not depend on it, only the speed (8 to 128 measured)

/// Fills `out` (cleared first) with one sign per case of the columns: `filter` on whole blocks,
/// then `single` on the cases it did not prove, in input order, and on those after the last
/// whole block. `filter` gives what `filter::Block` describes.
#[inline]
fn batch<const C: usize>(
    columns: [&[f64]; C],
    out: &mut Vec<Sign>,
    filter: impl Fn([&[f64; LANES]; C], &mut [f64; LANES]) -> (f64, f64),
    single: impl Fn([f64; C]) -> Sign,
) {
    let len = columns.iter().map(|c| c.len()).min().unwrap_or(0);
    out.clear();
    out.resize(len, Sign::Zero);
    let (blocks, tail) = out.as_chunks_mut::<LANES>();
    let lanes = columns.map(|c| c[..len].as_chunks::<LANES>().0);
    let mut det = [0.0; LANES];
    for (i, signs) in blocks.iter_mut().enumerate() {
        let cases = lanes.map(|c| &c[i]);
        let (least, err) = filter(cases, &mut det);
        if least > err {
            write_signs(&det, signs);
            continue;
        }
        for (l, sign) in signs.iter_mut().enumerate() {
            *sign = if det[l].abs() > err {
                Sign::of(det[l])
            } else {
                single(cases.map(|c| c[l]))
            };
        }
    }
    for (l, sign) in (len - tail.len()..len).zip(tail) {
        *sign = single(columns.map(|c| c[l]));
    }
}

/// The signs of nonzero determinants, sixteen at a time (one vector of bytes).
#[inline]
fn write_signs(det: &[f64; LANES], signs: &mut [Sign; LANES]) {
    let det = det.as_chunks::<16>().0;
    for (signs, det) in signs.as_chunks_mut::<16>().0.iter_mut().zip(det) {
        *signs = det.map(|d| if d > 0.0 { Sign::Pos } else { Sign::Neg });
    }
}

/// The points multiplied by a power of two (exact, signs of the determinants are unchanged by a
/// common positive scale) when the largest coordinate is below `2^-100`, so that the products
/// of the exact stages stay far from the underflow range. The largest coordinate becomes about
/// 1; other nonzero coordinates must then stay above `2^-100` for the exact stages to be exact
/// (a spread beyond that is outside the domain, see the module documentation). Everything
/// else, including large magnitudes, is returned unchanged.
fn scaled_up<const N: usize, const D: usize>(mut pts: [[f64; D]; N]) -> [[f64; D]; N] {
    let max = pts.iter().flatten().fold(0.0_f64, |m, x| m.max(x.abs()));
    let field = (max.to_bits() >> 52) & 0x7ff;
    // Binary exponent of `max` (for a subnormal, from its leading bit).
    let exp = if field == 0 {
        63 - i64::from(max.to_bits().leading_zeros()) - 1074
    } else {
        i64::try_from(field).unwrap_or(0) - 1023
    };
    if max == 0.0 || !max.is_finite() || exp >= -100 {
        return pts;
    }
    let mut k = -exp;
    while k > 0 {
        let step = k.min(1000); // fixed: largest power of two step well inside the exponent range
        let factor = f64::from_bits(u64::try_from(1023 + step).unwrap_or(0) << 52);
        for x in pts.iter_mut().flatten() {
            *x *= factor;
        }
        k -= step;
    }
    pts
}

fn finite(p: &[f64]) -> bool {
    p.iter().all(|x| x.is_finite())
}

/// Orientation of the triangle `a, b, c`: [`Sign::Pos`] counter-clockwise, [`Sign::Neg`]
/// clockwise, [`Sign::Zero`] collinear. Exact.
#[must_use]
#[inline]
pub fn orient2d(a: P2, b: P2, c: P2) -> Sign {
    match filter::orient2d(a, b, c) {
        Some(s) => s,
        None => orient2d_adaptive(a, b, c),
    }
}

/// Stages B to D of [`orient2d`], out of line so the filter path stays small.
#[cold]
#[inline(never)]
fn orient2d_adaptive(a: P2, b: P2, c: P2) -> Sign {
    if !(finite(&a) && finite(&b) && finite(&c)) {
        return Sign::Zero;
    }
    let [a, b, c] = scaled_up([a, b, c]);
    adaptive::orient2d(a, b, c).0
}

/// [`orient2d`] of many triangles at once: fills `out` (cleared first) with the sign of each
/// case, the same as the single call gives. Points come as columns, `[x, y]`; when the columns
/// differ in length the shortest counts. On ordinary input a case costs about half of a single
/// call, because the filter proves 64 signs with one comparison; a case it cannot prove costs a
/// single call more. Cases of very different sizes next to each other share the bound of the
/// largest, so keep those of one mesh together.
pub fn orient2d_batch(a: [&[f64]; 2], b: [&[f64]; 2], c: [&[f64]; 2], out: &mut Vec<Sign>) {
    batch(
        [a[0], a[1], b[0], b[1], c[0], c[1]],
        out,
        filter::orient2d_block,
        |[ax, ay, bx, by, cx, cy]| orient2d([ax, ay], [bx, by], [cx, cy]),
    );
}

/// The filter of [`orient2d`] alone: the sign if the error bound proves it, `None` otherwise
/// (also for non-finite input).
#[must_use]
#[inline]
pub fn orient2d_fast(a: P2, b: P2, c: P2) -> Option<Sign> {
    filter::orient2d(a, b, c)
}

/// [`orient2d`] by the exact stage only (reference and benchmarks).
#[must_use]
pub fn orient2d_exact(a: P2, b: P2, c: P2) -> Sign {
    if !(finite(&a) && finite(&b) && finite(&c)) {
        return Sign::Zero;
    }
    let [a, b, c] = scaled_up([a, b, c]);
    exact::orient2d(a, b, c)
}

/// Orientation of `d` against the plane through `a, b, c` (see the module conventions). Exact.
#[must_use]
#[inline]
pub fn orient3d(a: P3, b: P3, c: P3, d: P3) -> Sign {
    match filter::orient3d(a, b, c, d) {
        Some(s) => s,
        None => orient3d_adaptive(a, b, c, d),
    }
}

/// Stages B to D of [`orient3d`], out of line so the filter path stays small.
#[cold]
#[inline(never)]
fn orient3d_adaptive(a: P3, b: P3, c: P3, d: P3) -> Sign {
    if !(finite(&a) && finite(&b) && finite(&c) && finite(&d)) {
        return Sign::Zero;
    }
    let [a, b, c, d] = scaled_up([a, b, c, d]);
    adaptive::orient3d(a, b, c, d).0
}

/// [`orient3d`] of many cases at once, as [`orient2d_batch`]; points come as columns
/// `[x, y, z]`.
pub fn orient3d_batch(
    a: [&[f64]; 3],
    b: [&[f64]; 3],
    c: [&[f64]; 3],
    d: [&[f64]; 3],
    out: &mut Vec<Sign>,
) {
    batch(
        [
            a[0], a[1], a[2], b[0], b[1], b[2], c[0], c[1], c[2], d[0], d[1], d[2],
        ],
        out,
        filter::orient3d_block,
        |[ax, ay, az, bx, by, bz, cx, cy, cz, dx, dy, dz]| {
            orient3d([ax, ay, az], [bx, by, bz], [cx, cy, cz], [dx, dy, dz])
        },
    );
}

/// The filter of [`orient3d`] alone.
#[must_use]
#[inline]
pub fn orient3d_fast(a: P3, b: P3, c: P3, d: P3) -> Option<Sign> {
    filter::orient3d(a, b, c, d)
}

/// [`orient3d`] by the exact stage only.
#[must_use]
pub fn orient3d_exact(a: P3, b: P3, c: P3, d: P3) -> Sign {
    if !(finite(&a) && finite(&b) && finite(&c) && finite(&d)) {
        return Sign::Zero;
    }
    let [a, b, c, d] = scaled_up([a, b, c, d]);
    exact::orient3d(a, b, c, d)
}

/// Position of `d` against the circle through counter-clockwise `a, b, c`: [`Sign::Pos`]
/// inside, [`Sign::Neg`] outside, [`Sign::Zero`] on it. Exact.
#[must_use]
#[inline]
pub fn incircle(a: P2, b: P2, c: P2, d: P2) -> Sign {
    match filter::incircle(a, b, c, d) {
        Some(s) => s,
        None => incircle_cold(a, b, c, d),
    }
}

#[cold]
#[inline(never)]
fn incircle_cold(a: P2, b: P2, c: P2, d: P2) -> Sign {
    incircle_exact(a, b, c, d)
}

/// The filter of [`incircle`] alone.
#[must_use]
#[inline]
pub fn incircle_fast(a: P2, b: P2, c: P2, d: P2) -> Option<Sign> {
    filter::incircle(a, b, c, d)
}

/// [`incircle`] by the exact stage only.
#[must_use]
pub fn incircle_exact(a: P2, b: P2, c: P2, d: P2) -> Sign {
    if !(finite(&a) && finite(&b) && finite(&c) && finite(&d)) {
        return Sign::Zero;
    }
    let [a, b, c, d] = scaled_up([a, b, c, d]);
    exact::incircle(a, b, c, d)
}

/// Position of `e` against the sphere through `a, b, c, d` (positively oriented): [`Sign::Pos`]
/// inside, [`Sign::Neg`] outside, [`Sign::Zero`] on it. Exact.
#[must_use]
#[inline]
pub fn insphere(a: P3, b: P3, c: P3, d: P3, e: P3) -> Sign {
    match filter::insphere(a, b, c, d, e) {
        Some(s) => s,
        None => insphere_cold(a, b, c, d, e),
    }
}

#[cold]
#[inline(never)]
fn insphere_cold(a: P3, b: P3, c: P3, d: P3, e: P3) -> Sign {
    insphere_exact(a, b, c, d, e)
}

/// The filter of [`insphere`] alone.
#[must_use]
#[inline]
pub fn insphere_fast(a: P3, b: P3, c: P3, d: P3, e: P3) -> Option<Sign> {
    filter::insphere(a, b, c, d, e)
}

/// [`insphere`] by the exact stage only.
#[must_use]
pub fn insphere_exact(a: P3, b: P3, c: P3, d: P3, e: P3) -> Sign {
    if !(finite(&a) && finite(&b) && finite(&c) && finite(&d) && finite(&e)) {
        return Sign::Zero;
    }
    let [a, b, c, d, e] = scaled_up([a, b, c, d, e]);
    exact::insphere(a, b, c, d, e)
}
