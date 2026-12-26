//! Compensated and pairwise summation and dot products.
//!
//! Plain summation of `n` doubles has an error that grows like `n * eps * sum(|x|)`; the
//! compensated versions behave as if computed in twice the precision and then rounded once
//! (Neumaier 1974; Ogita, Rump, Oishi 2005). All keep a fixed operation order, so the results
//! are bit-identical on every machine and CPU tier.
//!
//! # Non-finite input
//! `NaN` propagates; an infinity gives that infinity (the compensation is skipped for
//! non-finite partial sums, and a `NaN` produced only by the compensation falls back to the
//! plain result, which follows IEEE).

#![expect(
    clippy::many_single_char_names,
    reason = "Names follow the published algorithms (Ogita, Rump, Oishi): p, s, c, h, q, r"
)]

use super::eft::{two_product, two_sum};

/// Leaf size of [`pairwise_sum`]: runs of up to this many values are added left to right.
const PAIRWISE_LEAF: usize = 8; // fixed: part of the definition of the summation tree

/// Plain left-to-right sum (the baseline the others are compared with).
#[must_use]
pub fn naive_sum(xs: &[f64]) -> f64 {
    xs.iter().fold(0.0, |s, &x| s + x)
}

/// Kahan's compensated sum. Loses the compensation when a term is much larger than the running
/// sum; prefer [`neumaier_sum`].
#[must_use]
pub fn kahan_sum(xs: &[f64]) -> f64 {
    let mut s = 0.0_f64;
    let mut c = 0.0_f64;
    for &x in xs {
        let y = x - c;
        let t = s + y;
        c = (t - s) - y;
        s = t;
    }
    if s.is_nan() {
        naive_sum(xs)
    } else {
        s
    }
}

/// Neumaier's improved Kahan sum: also exact when a term exceeds the running sum.
#[must_use]
pub fn neumaier_sum(xs: &[f64]) -> f64 {
    let mut acc = Accumulator::new();
    for &x in xs {
        acc.add(x);
    }
    acc.value()
}

/// Pairwise (cascade) sum with a fixed tree: halves split at `len / 2`, runs of
/// `PAIRWISE_LEAF` or fewer added left to right. Error grows like `log n` instead of `n`, with
/// no extra memory.
#[must_use]
pub fn pairwise_sum(xs: &[f64]) -> f64 {
    if xs.len() <= PAIRWISE_LEAF {
        return naive_sum(xs);
    }
    let (left, right) = xs.split_at(xs.len() / 2);
    pairwise_sum(left) + pairwise_sum(right)
}

/// Sum with the error terms of every addition accumulated (`Sum2` of Ogita, Rump and Oishi):
/// as accurate as a sum in doubled precision rounded to `f64`.
#[must_use]
pub fn sum2(xs: &[f64]) -> f64 {
    let mut p = 0.0_f64;
    let mut c = 0.0_f64;
    for &x in xs {
        let (s, e) = two_sum(p, x);
        p = s;
        c += e;
    }
    finish(p, c, || naive_sum(xs))
}

/// Dot product as accurate as one in doubled precision rounded to `f64` (`Dot2`); uses the
/// shorter of the two slices.
#[must_use]
pub fn dot2(xs: &[f64], ys: &[f64]) -> f64 {
    let mut p = 0.0_f64;
    let mut c = 0.0_f64;
    for (&x, &y) in xs.iter().zip(ys) {
        let (h, r) = two_product(x, y);
        let (s, q) = two_sum(p, h);
        p = s;
        c += q + r;
    }
    finish(p, c, || naive_dot(xs, ys))
}

/// Plain dot product (the baseline).
#[must_use]
pub fn naive_dot(xs: &[f64], ys: &[f64]) -> f64 {
    xs.iter().zip(ys).fold(0.0, |s, (&x, &y)| s + x * y)
}

/// `p + c`, or the plain result when the compensation itself went wrong (non-finite).
fn finish(p: f64, c: f64, plain: impl FnOnce() -> f64) -> f64 {
    let r = p + c;
    if r.is_nan() || !p.is_finite() {
        plain()
    } else {
        r
    }
}

/// A running Neumaier sum: add values one at a time, read the compensated total.
#[derive(Clone, Copy, Debug, Default)]
pub struct Accumulator {
    sum: f64,
    comp: f64,
}

impl Accumulator {
    /// An empty accumulator (value 0).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            sum: 0.0,
            comp: 0.0,
        }
    }

    /// Adds `x`.
    pub fn add(&mut self, x: f64) {
        let t = self.sum + x;
        if t.is_finite() {
            if self.sum.abs() >= x.abs() {
                self.comp += (self.sum - t) + x;
            } else {
                self.comp += (x - t) + self.sum;
            }
        }
        self.sum = t;
    }

    /// The compensated total.
    #[must_use]
    pub fn value(&self) -> f64 {
        let r = self.sum + self.comp;
        if r.is_nan() && !self.sum.is_nan() {
            self.sum
        } else {
            r
        }
    }
}
