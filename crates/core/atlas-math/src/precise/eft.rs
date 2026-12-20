//! Error-free transformations: the building blocks of every exact or compensated algorithm.
//!
//! Each function returns the rounded result of an operation together with the exact rounding
//! error, so `result + error` equals the true value exactly. All are plain `f64` additions,
//! subtractions and multiplications in a fixed order.
//!
//! **No fused multiply-add.** [`two_product`] splits its operands (Dekker/Veltkamp) instead of
//! using `f64::mul_add`. `mul_add` is always the correctly rounded fused result (the standard
//! library falls back to a software routine on CPUs without the instruction), so it would be
//! exact too, but on such CPUs it costs tens of times more and its speed would depend on the
//! CPU tier. The splitting version is five multiplications and additions on every machine, and
//! Rust never contracts `a * b + c` into a fused operation on its own, so the bits are the same
//! on every tier (checked by `tests/tier_determinism.rs`).
//!
//! # Domain
//! Exact for finite operands whose results do not overflow. [`two_product`] additionally needs
//! `|a|, |b| < 2^995` (the split multiplies by `2^27 + 1`) and a product that does not
//! underflow below `2^-969` (the error term would be subnormal and lose bits). Outside that
//! range the pair is still finite or NaN, never a panic, but is no longer exact.

/// Splitter for 53-bit doubles: `2^27 + 1`.
const SPLITTER: f64 = 134_217_729.0; // fixed: 2^27 + 1, the Veltkamp splitter for a 53-bit significand

/// `(s, e)` with `s = fl(a + b)` and `s + e = a + b` exactly (Knuth, no ordering needed).
#[must_use]
pub fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let bv = s - a;
    let av = s - bv;
    (s, (a - av) + (b - bv))
}

/// Like [`two_sum`] but requires `|a| >= |b|` (or `a == 0`); three operations instead of six.
#[must_use]
pub fn fast_two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    (s, b - (s - a))
}

/// `(d, e)` with `d = fl(a - b)` and `d + e = a - b` exactly.
#[must_use]
pub fn two_diff(a: f64, b: f64) -> (f64, f64) {
    let d = a - b;
    let bv = a - d;
    let av = d + bv;
    (d, (a - av) + (bv - b))
}

/// Splits `a` into `(hi, lo)` with `hi + lo = a` exactly, each with at most 26 significant bits
/// (so products of parts are exact).
#[must_use]
pub fn split(a: f64) -> (f64, f64) {
    let c = SPLITTER * a;
    let hi = c - (c - a);
    (hi, a - hi)
}

/// `(p, e)` with `p = fl(a * b)` and `p + e = a * b` exactly (Dekker), without fused
/// multiply-add (see the module documentation for the domain).
#[must_use]
pub fn two_product(a: f64, b: f64) -> (f64, f64) {
    let p = a * b;
    let (ah, al) = split(a);
    let (bh, bl) = split(b);
    let e = al * bl - (((p - ah * bh) - al * bh) - ah * bl);
    (p, e)
}

/// `(p, e)` for `a * a`.
#[must_use]
pub fn two_square(a: f64) -> (f64, f64) {
    let p = a * a;
    let (ah, al) = split(a);
    let e = al * al - ((p - ah * ah) - 2.0 * (ah * al));
    (p, e)
}
