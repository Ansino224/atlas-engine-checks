// fixed-constants: one over two pi
//! Approximate functions for **visual** code: particles, animation curves, rendering, UI.
//!
//! These are faster and less exact than the standard functions and, unlike [`det`](crate::det),
//! make **no promise about bits**: a different compiler or CPU may give a slightly different
//! result. They therefore must never be reached from the simulation (that would break
//! determinism); `scripts/check-api-style.ps1` (rule R5) refuses any use of `fast::` in the
//! crates of the simulation path, with `atlas-render` and this crate as the only exceptions.
//!
//! All functions take and return `f32`, use only `+`, `-`, `*`, `/` and bit operations (no
//! `mul_add`, no hardware estimate instructions) and never panic. Each bound below is measured
//! by the tests on a dense sweep:
//!
//! | function | domain tested | error |
//! |---|---|---|
//! | [`sin`], [`cos`] | `\|x\| <= 100` | absolute 5e-5 (1e-5 for `\|x\| <= 3.2`); grows with the angle, about `\|x\| * 1e-6` |
//! | [`exp2`] | `-30..=30` | relative 3e-4 (the input is clamped to `-126..=127`) |
//! | [`log2`] | `1e-6..=1e6` | absolute 3e-5 |
//! | [`rsqrt`] | `1e-6..=1e6` | relative 2e-3 |

use std::f32::consts::{FRAC_PI_2, LN_2, LOG2_E, PI, SQRT_2, TAU};

/// `1 / (2 pi)`.
const FRAC_1_TAU: f32 = 0.159_154_94;

/// Sine of `x` radians. Odd (`sin(-x) == -sin(x)` bit for bit, except that the sign of a zero is
/// not kept) and exactly 0 at 0.
#[must_use]
pub fn sin(x: f32) -> f32 {
    // Bring the angle into -pi..=pi, then fold it into -pi/2..=pi/2 where a short odd
    // polynomial (the Taylor series to the ninth power) is accurate to a few millionths.
    let turns = (x * FRAC_1_TAU).round();
    let mut r = x - turns * TAU;
    if r > FRAC_PI_2 {
        r = PI - r;
    } else if r < -FRAC_PI_2 {
        r = -PI - r;
    }
    let r2 = r * r;
    r * (1.0 + r2 * (-1.0 / 6.0 + r2 * (1.0 / 120.0 + r2 * (-1.0 / 5_040.0 + r2 / 362_880.0))))
}

/// Cosine of `x` radians.
#[must_use]
pub fn cos(x: f32) -> f32 {
    sin(x + FRAC_PI_2)
}

/// Sine and cosine of `x` radians (the same values as [`sin`] and [`cos`]).
#[must_use]
pub fn sin_cos(x: f32) -> (f32, f32) {
    (sin(x), cos(x))
}

/// `2` to the power `x`, for `x` clamped to `-126..=127` (so the result is always a normal
/// finite number, never infinity or zero).
#[must_use]
pub fn exp2(x: f32) -> f32 {
    let x = x.clamp(-126.0, 127.0);
    let whole = x.floor();
    // 2^fraction as e^(fraction * ln 2), the Taylor series to the sixth power.
    let t = (x - whole) * LN_2;
    let p = 1.0
        + t * (1.0
            + t * (0.5 + t * (1.0 / 6.0 + t * (1.0 / 24.0 + t * (1.0 / 120.0 + t / 720.0)))));
    // The integer part goes straight into the exponent bits.
    let scale = f32::from_bits(((whole as i32 + 127) as u32) << 23);
    p * scale
}

/// Base-2 logarithm of `x`: minus infinity for 0, not a number for a negative number or NaN.
/// Exact at the powers of two.
#[must_use]
pub fn log2(x: f32) -> f32 {
    if x.is_nan() || x < 0.0 {
        return f32::NAN;
    }
    if x == 0.0 {
        return f32::NEG_INFINITY;
    }
    if x.is_infinite() {
        return f32::INFINITY;
    }
    // Scale subnormal numbers up so the exponent field is meaningful.
    let (x, shift) = if x < f32::MIN_POSITIVE {
        (x * 16_777_216.0, -24)
    } else {
        (x, 0)
    };
    let bits = x.to_bits();
    let mut exponent = i32::try_from((bits >> 23) & 0xff).unwrap_or(0) - 127 + shift;
    // The mantissa as a number in 1..2, moved to 1/sqrt(2)..sqrt(2) around 1 where the series
    // below converges fast.
    let mut m = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000);
    if m > SQRT_2 {
        m *= 0.5;
        exponent += 1;
    }
    // ln(m) = 2 atanh(s) with s = (m - 1) / (m + 1), |s| <= 0.172.
    let s = (m - 1.0) / (m + 1.0);
    let s2 = s * s;
    let ln_m = 2.0 * s * (1.0 + s2 * (1.0 / 3.0 + s2 / 5.0));
    exponent as f32 + ln_m * LOG2_E
}

/// An estimate of `1 / sqrt(x)` for positive, finite `x`: a bit trick for the first guess and
/// one Newton step. For anything else the result is unspecified (but never a panic).
#[must_use]
pub fn rsqrt(x: f32) -> f32 {
    let guess = f32::from_bits(0x5f37_59df_u32.wrapping_sub(x.to_bits() >> 1));
    guess * (1.5 - 0.5 * x * guess * guess)
}
