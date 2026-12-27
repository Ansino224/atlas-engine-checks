//! Double-double arithmetic: an unevaluated sum `hi + lo` of two doubles, about 106 bits of
//! significand (31 decimal digits), for the rare accumulator or intermediate that needs more
//! than `f64` without a big-number type.
//!
//! The algorithms are the standard ones (Dekker 1971; Bailey's QD library): addition and
//! multiplication from the error-free transformations, division by long division, square root
//! by one Newton step. Relative error is about `2^-104` for add, mul and div and `2^-102` for
//! sqrt (tested against exact integer arithmetic). No fused multiply-add; the order of
//! operations is fixed, so results are bit-identical on every CPU tier.
//!
//! Range: the same as `two_product` (magnitudes between about `2^-480` and `2^995`);
//! overflow gives infinity or `NaN` in `hi`, never a panic.

use std::cmp::Ordering;
use std::ops::{Add, Div, Mul, Neg, Sub};

use super::eft::{fast_two_sum, two_product, two_sum};

/// A value `hi + lo` with `|lo| <= ulp(hi) / 2` (normalised by every operation).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DoubleDouble {
    /// The leading part: the value rounded to `f64`.
    pub hi: f64,
    /// The remainder, at most half a unit in the last place of `hi`.
    pub lo: f64,
}

impl DoubleDouble {
    /// Zero.
    pub const ZERO: Self = Self { hi: 0.0, lo: 0.0 };
    /// One.
    pub const ONE: Self = Self { hi: 1.0, lo: 0.0 };

    /// The exact value `x`.
    #[must_use]
    pub const fn from_f64(x: f64) -> Self {
        Self { hi: x, lo: 0.0 }
    }

    /// The exact sum `a + b` of two doubles.
    #[must_use]
    pub fn from_sum(a: f64, b: f64) -> Self {
        let (hi, lo) = two_sum(a, b);
        Self { hi, lo }
    }

    /// The exact product `a * b` of two doubles.
    #[must_use]
    pub fn from_product(a: f64, b: f64) -> Self {
        let (hi, lo) = two_product(a, b);
        Self { hi, lo }
    }

    /// The value rounded to the nearest `f64`.
    #[must_use]
    pub fn to_f64(self) -> f64 {
        self.hi + self.lo
    }

    /// Whether both parts are finite.
    #[must_use]
    pub fn is_finite(self) -> bool {
        self.hi.is_finite() && self.lo.is_finite()
    }

    /// Absolute value.
    #[must_use]
    pub fn abs(self) -> Self {
        if self.hi < 0.0 {
            -self
        } else {
            self
        }
    }

    /// Square root; `NaN` for negative input, zero for zero.
    #[must_use]
    pub fn sqrt(self) -> Self {
        if self.hi < 0.0 || self.hi.is_nan() {
            return Self::from_f64(f64::NAN);
        }
        if self.hi == 0.0 || self.hi.is_infinite() {
            return Self::from_f64(self.hi);
        }
        let x = 1.0 / self.hi.sqrt();
        let ax = self.hi * x;
        let (sq, sqe) = two_product(ax, ax);
        let resid = (self - Self { hi: sq, lo: sqe }).hi;
        Self::from_sum(ax, resid * (x * 0.5))
    }
}

impl Neg for DoubleDouble {
    type Output = Self;
    fn neg(self) -> Self {
        Self {
            hi: -self.hi,
            lo: -self.lo,
        }
    }
}

impl Add for DoubleDouble {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        let (s1, s2) = two_sum(self.hi, o.hi);
        let (t1, t2) = two_sum(self.lo, o.lo);
        let (s1, s2) = fast_two_sum(s1, s2 + t1);
        let (hi, lo) = fast_two_sum(s1, s2 + t2);
        Self { hi, lo }
    }
}

impl Sub for DoubleDouble {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        self + (-o)
    }
}

impl Mul for DoubleDouble {
    type Output = Self;
    fn mul(self, o: Self) -> Self {
        let (p1, p2) = two_product(self.hi, o.hi);
        let (hi, lo) = fast_two_sum(p1, p2 + (self.hi * o.lo + self.lo * o.hi));
        Self { hi, lo }
    }
}

impl Div for DoubleDouble {
    type Output = Self;
    fn div(self, o: Self) -> Self {
        let q1 = self.hi / o.hi;
        let r = self - o * Self::from_f64(q1);
        let q2 = r.hi / o.hi;
        let r = r - o * Self::from_f64(q2);
        let q3 = r.hi / o.hi;
        let (q1, q2) = fast_two_sum(q1, q2);
        Self { hi: q1, lo: q2 } + Self::from_f64(q3)
    }
}

impl PartialOrd for DoubleDouble {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        match self.hi.partial_cmp(&o.hi)? {
            Ordering::Equal => self.lo.partial_cmp(&o.lo),
            other => Some(other),
        }
    }
}
