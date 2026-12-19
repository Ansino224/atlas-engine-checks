// fixed-constants: coefficients and bit patterns of the fdlibm algorithms; changing one changes results
//! Deterministic elementary functions: `sin`, `cos`, `tan`, `atan`, `atan2`, `asin`, `acos`,
//! `exp`, `ln`, `powf` and `powi`, in `f64`, for simulation code ([ADR 0025](../../../../docs/adr/0025-deterministic-math-policy.md)).
//!
//! The functions of the standard library call the operating system's maths library, whose
//! results differ between systems, versions and CPUs; a replay or a networked simulation that
//! used them would diverge. These use only additions, subtractions, multiplications, divisions,
//! square roots, comparisons and bit operations, every one of which IEEE 754 defines exactly,
//! in an order fixed by the source, with no fused multiply-add. The same inputs therefore give
//! the same bits on every machine and every CPU tier (checked by `tests/det_tier.rs`).
//!
//! The kernels are the classic ones of FreeBSD's `msun` (the public-domain successor of fdlibm,
//! error below one unit in the last place); the argument reduction of `sin`, `cos` and `tan` is
//! the part written here (see [`reduce`]). Measured error against the system library is in
//! the module document of `atlas-math`.
//!
//! # Domains
//! - `sin`, `cos`, `tan`: any finite argument. Up to about 8.4e8 radians the reduction is exact
//!   to 197 bits; beyond that the argument is first reduced by the exact remainder `x % 2π`
//!   (with `2π` the nearest double), so the result is deterministic but its absolute error
//!   grows as `|x| * 1e-16`.
//! - `exp`: results overflow to infinity above `709.78` and underflow to zero below `-745.14`;
//!   subnormal results are rounded twice and may be off by one ulp.
//! - `powf`: `exp(y * ln x)` with the logarithm and the product in two doubles, so the error
//!   does not grow with `|y * ln x|`: within one ulp over the whole range, and exact when the
//!   result is a whole number that fits 53 bits.
//! - Anything with a `NaN` gives `NaN`; the sign of zero and the usual infinities follow IEEE
//!   and C99.

// The names follow the published kernels (x, y, z, r, s, t, k...), and their constants keep the
// digits of the original so they can be compared with the source line by line.
#![expect(
    clippy::many_single_char_names,
    clippy::excessive_precision,
    clippy::approx_constant,
    clippy::float_cmp,
    clippy::cast_possible_wrap,
    reason = "The names follow the published kernels (x, y, z, r, s, t, k...), and their constants keep the digits of the original so they can be compared with the source line by line"
)]

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};

use crate::precise::{fast_two_sum, two_product, two_square};

/// `2 / pi`.
const INV_PIO2: f64 = 6.366_197_723_675_813_824_33e-1;
/// The nearest double to `2 * pi`.
const TWO_PI: f64 = 2.0 * PI;
/// `ln 2` in two parts; the first has 33 bits, so its product with a binary exponent is exact.
const LN2_HI: f64 = 6.931_471_803_691_238_164_90e-1;
const LN2_LO: f64 = 1.908_214_929_270_587_700_02e-10;
const INV_LN2: f64 = 1.442_695_040_888_963_387_00;
/// Below this (2^-28) `sin x = x` and `cos x = 1` to the last bit.
const SMALL: f64 = 3.725_290_298_461_914e-9;
/// Reductions use `n = round(x * 2 / pi)`; `n * PIO2_k` is exact while `n` has at most 29 bits.
const REDUCE_LIMIT: f64 = 536_870_912.0 * FRAC_PI_2;

// pi/2 in six 24-bit parts and a tail (generated with 600-bit integers), so that `n * part` is
// exact for `n < 2^29` and the sum of the parts holds 197 bits of pi/2.
const PIO2_1: f64 = f64::from_bits(0x3ff9_21fb_4000_0000);
const PIO2_2: f64 = f64::from_bits(0x3e74_442d_0000_0000);
const PIO2_3: f64 = f64::from_bits(0x3cf8_4698_8000_0000);
const PIO2_4: f64 = f64::from_bits(0x3b78_cc51_6000_0000);
const PIO2_5: f64 = f64::from_bits(0x39f0_1b83_8000_0000);
const PIO2_6: f64 = f64::from_bits(0x387a_2520_4000_0000);
const PIO2_TAIL: f64 = f64::from_bits(0x36e3_8222_99f3_1d01);

/// Exact sum of two doubles: `(s, e)` with `s = fl(a + b)` and `a + b = s + e`.
fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let v = s - a;
    (s, (a - (s - v)) + (b - v))
}

/// Reduces `x >= 0` modulo `pi / 2`: returns the quadrant `n % 4` and the remainder as the
/// unevaluated sum `hi + lo`, with `|hi + lo|` at most about `pi / 4`.
fn reduce(x: f64) -> (u32, f64, f64) {
    if x <= FRAC_PI_4 {
        return (0, x, 0.0);
    }
    let x = if x >= REDUCE_LIMIT { x % TWO_PI } else { x };
    if x <= FRAC_PI_4 {
        return (0, x, 0.0);
    }
    // The truncating cast is exact for the range kept above and is part of the definition.
    let n = (x * INV_PIO2 + 0.5) as u32;
    let k = f64::from(n);
    // `x - k * PIO2_1` is exact (the two numbers are within a factor of two of each other).
    let mut hi = x - k * PIO2_1;
    let mut lo = 0.0;
    for part in [PIO2_2, PIO2_3, PIO2_4, PIO2_5, PIO2_6] {
        let (sum, error) = two_sum(hi, -(k * part));
        hi = sum;
        lo += error;
    }
    lo -= k * PIO2_TAIL;
    let sum = hi + lo;
    (n & 3, sum, lo - (sum - hi))
}

/// Sine of `x` on `|x| <= pi/4`, with `y` the tail of the argument (`x + y`).
fn kernel_sin(x: f64, y: f64) -> f64 {
    const S1: f64 = -1.666_666_666_666_663_243_48e-1;
    const S2: f64 = 8.333_333_333_322_489_461_24e-3;
    const S3: f64 = -1.984_126_982_985_794_931_34e-4;
    const S4: f64 = 2.755_731_370_707_006_767_89e-6;
    const S5: f64 = -2.505_076_025_340_686_341_95e-8;
    const S6: f64 = 1.589_690_995_211_550_102_21e-10;
    let z = x * x;
    let v = z * x;
    let r = S2 + z * (S3 + z * (S4 + z * (S5 + z * S6)));
    if y == 0.0 {
        x + v * (S1 + z * r)
    } else {
        x - ((z * (0.5 * y - v * r) - y) - v * S1)
    }
}

/// Cosine of `x` on `|x| <= pi/4`, with `y` the tail of the argument.
fn kernel_cos(x: f64, y: f64) -> f64 {
    const C1: f64 = 4.166_666_666_666_660_190_37e-2;
    const C2: f64 = -1.388_888_888_887_410_957_49e-3;
    const C3: f64 = 2.480_158_728_947_672_941_78e-5;
    const C4: f64 = -2.755_731_435_139_066_330_35e-7;
    const C5: f64 = 2.087_572_321_298_174_827_90e-9;
    const C6: f64 = -1.135_964_755_778_819_482_65e-11;
    let z = x * x;
    let r = z * (C1 + z * (C2 + z * (C3 + z * (C4 + z * (C5 + z * C6)))));
    let ax = x.abs();
    if ax < 0.3 {
        return 1.0 - (0.5 * z - (z * r - x * y));
    }
    // A coarse `x / 4` (the low word cleared) keeps `1 - qx` exact.
    let qx = if ax > 0.781_25 {
        0.281_25
    } else {
        f64::from_bits((((ax.to_bits() >> 32) - 0x0020_0000) << 32) & 0xffff_ffff_0000_0000)
    };
    let hz = 0.5 * z - qx;
    let a = 1.0 - qx;
    a - (hz - (z * r - x * y))
}

/// Sine and cosine of `x`, in one reduction.
///
/// `sin_cos(x).0` equals [`sin`] and `.1` equals [`cos`], bit for bit.
#[must_use]
pub fn sin_cos(x: f64) -> (f64, f64) {
    if !x.is_finite() {
        return (f64::NAN, f64::NAN);
    }
    let ax = x.abs();
    if ax < SMALL {
        return (x, 1.0);
    }
    let (n, hi, lo) = reduce(ax);
    let (s, c) = (kernel_sin(hi, lo), kernel_cos(hi, lo));
    let (s, c) = match n {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    };
    (if x < 0.0 { -s } else { s }, c)
}

/// Sine of `x` (radians). Only the kernel the quadrant needs runs, so it costs about half of
/// [`sin_cos`]; the result is the same bit for bit.
#[must_use]
pub fn sin(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    let ax = x.abs();
    if ax < SMALL {
        return x;
    }
    let (n, hi, lo) = reduce(ax);
    let s = match n {
        0 => kernel_sin(hi, lo),
        1 => kernel_cos(hi, lo),
        2 => -kernel_sin(hi, lo),
        _ => -kernel_cos(hi, lo),
    };
    if x < 0.0 {
        -s
    } else {
        s
    }
}

/// Cosine of `x` (radians). Only the kernel the quadrant needs runs; the result is the same bit
/// for bit as the second value of [`sin_cos`].
#[must_use]
pub fn cos(x: f64) -> f64 {
    if !x.is_finite() {
        return f64::NAN;
    }
    let ax = x.abs();
    if ax < SMALL {
        return 1.0;
    }
    let (n, hi, lo) = reduce(ax);
    match n {
        0 => kernel_cos(hi, lo),
        1 => -kernel_sin(hi, lo),
        2 => -kernel_cos(hi, lo),
        _ => kernel_sin(hi, lo),
    }
}

/// Tangent of `x` (radians): the quotient of [`sin`] and [`cos`] from one reduction, so its
/// error is a few ulps and grows near odd multiples of `pi / 2`, where it is large anyway.
#[must_use]
pub fn tan(x: f64) -> f64 {
    let (s, c) = sin_cos(x);
    s / c
}

/// Arctangent of `x`, in `[-pi/2, pi/2]`.
#[must_use]
pub fn atan(x: f64) -> f64 {
    const ATAN_HI: [f64; 4] = [
        4.636_476_090_008_060_935_15e-1,
        7.853_981_633_974_482_789_99e-1,
        9.827_937_232_473_290_540_82e-1,
        1.570_796_326_794_896_558_00,
    ];
    const ATAN_LO: [f64; 4] = [
        2.269_877_745_296_168_709_24e-17,
        3.061_616_997_868_383_017_93e-17,
        1.390_331_103_123_099_845_16e-17,
        6.123_233_995_736_766_035_87e-17,
    ];
    const A: [f64; 11] = [
        3.333_333_333_333_293_180_27e-1,
        -1.999_999_999_987_648_324_76e-1,
        1.428_571_427_250_346_637_11e-1,
        -1.111_111_040_546_235_578_80e-1,
        9.090_887_133_436_506_561_96e-2,
        -7.691_876_205_044_829_994_95e-2,
        6.661_073_137_387_531_206_69e-2,
        -5.833_570_133_790_573_486_45e-2,
        4.976_877_994_615_932_360_17e-2,
        -3.653_157_274_421_691_552_70e-2,
        1.628_582_011_536_578_236_23e-2,
    ];
    if x.is_nan() {
        return x;
    }
    let negative = x < 0.0;
    let ax = x.abs();
    if ax >= 7.378_697_629_483_821e19 {
        // 2^66: atan is pi/2 to the last bit.
        let r = ATAN_HI[3] + ATAN_LO[3];
        return if negative { -r } else { r };
    }
    let (id, t) = if ax < 0.437_5 {
        if ax < 7.450_580_596_923_828e-9 {
            // 2^-27: atan x = x.
            return x;
        }
        (None, ax)
    } else if ax < 1.187_5 {
        if ax < 0.687_5 {
            (Some(0), (2.0 * ax - 1.0) / (2.0 + ax))
        } else {
            (Some(1), (ax - 1.0) / (ax + 1.0))
        }
    } else if ax < 2.437_5 {
        (Some(2), (ax - 1.5) / (1.0 + 1.5 * ax))
    } else {
        (Some(3), -1.0 / ax)
    };
    let z = t * t;
    let w = z * z;
    let s1 = z * (A[0] + w * (A[2] + w * (A[4] + w * (A[6] + w * (A[8] + w * A[10])))));
    let s2 = w * (A[1] + w * (A[3] + w * (A[5] + w * (A[7] + w * A[9]))));
    let r = match id {
        None => t - t * (s1 + s2),
        Some(i) => ATAN_HI[i] - ((t * (s1 + s2) - ATAN_LO[i]) - t),
    };
    // With `id = None` the sign is already in `t` only if we kept it: we worked on |x|.
    if negative {
        -r
    } else {
        r
    }
}

/// The angle of the point `(x, y)` from the positive x axis, in `[-pi, pi]` (C99 `atan2`).
#[must_use]
pub fn atan2(y: f64, x: f64) -> f64 {
    const PI_LO: f64 = 1.224_646_799_147_353_177_2e-16;
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    if x == 1.0 {
        return atan(y);
    }
    // 0 for x > 0 and y >= 0, 1 for y < 0, 2 for x < 0 and y >= 0, 3 for x < 0 and y < 0
    // (the sign of zero counts).
    let quadrant = u8::from(y.is_sign_negative()) + 2 * u8::from(x.is_sign_negative());
    if y == 0.0 {
        return match quadrant {
            0 | 1 => y,
            2 => PI,
            _ => -PI,
        };
    }
    if x == 0.0 {
        return if y < 0.0 { -FRAC_PI_2 } else { FRAC_PI_2 };
    }
    if x.is_infinite() {
        if y.is_infinite() {
            let quarter = PI / 4.0;
            return match quadrant {
                0 => quarter,
                1 => -quarter,
                2 => 3.0 * quarter,
                _ => -3.0 * quarter,
            };
        }
        return match quadrant {
            0 => 0.0,
            1 => -0.0,
            2 => PI,
            _ => -PI,
        };
    }
    if y.is_infinite() {
        return if y < 0.0 { -FRAC_PI_2 } else { FRAC_PI_2 };
    }
    let ratio = (y / x).abs();
    // A ratio above 2^60 is pi/2 to the last bit; below 2^-60 (with x < 0) it is 0.
    let z = if ratio > 1.152_921_504_606_846_976e18 {
        FRAC_PI_2 + 0.5 * PI_LO
    } else if x < 0.0 && ratio < 8.673_617_379_884_035e-19 {
        0.0
    } else {
        atan(ratio)
    };
    match quadrant {
        0 => z,
        1 => -z,
        2 => PI - (z - PI_LO),
        _ => (z - PI_LO) - PI,
    }
}

/// Arcsine of `x` in `[-pi/2, pi/2]`; `NaN` outside `[-1, 1]`.
#[must_use]
pub fn asin(x: f64) -> f64 {
    if x.abs() > 1.0 || x.is_nan() {
        return f64::NAN;
    }
    atan2(x, ((1.0 - x) * (1.0 + x)).sqrt())
}

/// Arccosine of `x` in `[0, pi]`; `NaN` outside `[-1, 1]`.
#[must_use]
pub fn acos(x: f64) -> f64 {
    if x.abs() > 1.0 || x.is_nan() {
        return f64::NAN;
    }
    atan2(((1.0 - x) * (1.0 + x)).sqrt(), x)
}

/// The `c` of `e^r = 1 + r + r * c / (2 - c)`, for `|r| <= ln 2 / 2`.
fn exp_kernel(r: f64) -> f64 {
    const P1: f64 = 1.666_666_666_666_660_190_37e-1;
    const P2: f64 = -2.777_777_777_701_559_338_42e-3;
    const P3: f64 = 6.613_756_321_437_934_361_17e-5;
    const P4: f64 = -1.653_390_220_546_525_153_90e-6;
    const P5: f64 = 4.138_136_797_057_238_460_39e-8;
    let t = r * r;
    r - t * (P1 + t * (P2 + t * (P3 + t * (P4 + t * P5))))
}

/// `e` raised to `x`.
#[must_use]
pub fn exp(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    if x > 709.782_712_893_384 {
        return f64::INFINITY;
    }
    if x < -745.133_219_101_941_1 {
        return 0.0;
    }
    if x.abs() < 1.0 / f64::from(1_u32 << 28) {
        return 1.0 + x;
    }
    // x = k ln 2 + r with |r| <= ln 2 / 2.
    let half = if x < 0.0 { -0.5 } else { 0.5 };
    let k = (INV_LN2 * x + half) as i32;
    let kf = f64::from(k);
    let hi = x - kf * LN2_HI;
    let lo = kf * LN2_LO;
    let r = hi - lo;
    let c = exp_kernel(r);
    if k == 0 {
        return 1.0 - ((r * c) / (c - 2.0) - r);
    }
    let y = 1.0 - ((lo - (r * c) / (2.0 - c)) - hi);
    scale_by_power_of_two(y, k)
}

/// `y * 2^k` for `|k|` up to 1100, in at most two exact steps (the last rounds once, for a
/// subnormal result).
fn scale_by_power_of_two(y: f64, k: i32) -> f64 {
    let pow2 = |e: i32| f64::from_bits(u64::from((e + 1023).unsigned_abs()) << 52);
    if k > 1023 {
        y * pow2(1023) * pow2(k - 1023)
    } else if k >= -1022 {
        y * pow2(k)
    } else {
        // Two steps: the first keeps the value normal, the second may round to a subnormal.
        y * pow2(-1022 + 53) * pow2(k + 1022 - 53)
    }
}

/// Natural logarithm of `x`; `NaN` for `x < 0`, `-inf` for zero.
#[must_use]
pub fn ln(x: f64) -> f64 {
    const TWO54: f64 = 1.801_439_850_948_198_4e16;
    const LG1: f64 = 6.666_666_666_666_735_130e-1;
    const LG2: f64 = 3.999_999_999_940_941_908e-1;
    const LG3: f64 = 2.857_142_874_366_239_149e-1;
    const LG4: f64 = 2.222_219_843_214_978_396e-1;
    const LG5: f64 = 1.818_357_216_161_805_012e-1;
    const LG6: f64 = 1.531_383_769_920_937_332e-1;
    const LG7: f64 = 1.479_819_860_511_658_591e-1;
    if x.is_nan() {
        return x;
    }
    if x < 0.0 {
        return f64::NAN;
    }
    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    if x.is_infinite() {
        return x;
    }
    let mut k = 0_i32;
    let mut x = x;
    if x < f64::MIN_POSITIVE {
        // Subnormal: scale up by 2^54.
        k -= 54;
        x *= TWO54;
    }
    let bits = x.to_bits();
    let mut hx = (bits >> 32) as u32;
    let lx = bits as u32;
    k += (hx >> 20) as i32 - 1023;
    hx &= 0x000f_ffff;
    let i = (hx + 0x9_5f64) & 0x10_0000;
    // Normalise x into [sqrt(2)/2, sqrt(2)): the exponent is 0 or -1.
    let x = f64::from_bits((u64::from(hx | (i ^ 0x3ff0_0000)) << 32) | u64::from(lx));
    k += (i >> 20) as i32;
    let f = x - 1.0;
    let dk = f64::from(k);
    if (0x000f_ffff & (2 + hx)) < 3 {
        // |f| < 2^-20.
        if f == 0.0 {
            return if k == 0 {
                0.0
            } else {
                dk * LN2_HI + dk * LN2_LO
            };
        }
        let r = f * f * (0.5 - 0.333_333_333_333_333_33 * f);
        return if k == 0 {
            f - r
        } else {
            dk * LN2_HI - ((r - dk * LN2_LO) - f)
        };
    }
    let s = f / (2.0 + f);
    let z = s * s;
    let i = hx.wrapping_sub(0x6_147a);
    let w = z * z;
    let j = 0x6_b851_u32.wrapping_sub(hx);
    let t1 = w * (LG2 + w * (LG4 + w * LG6));
    let t2 = z * (LG1 + w * (LG3 + w * (LG5 + w * LG7)));
    let r = t2 + t1;
    if ((i | j) as i32) > 0 {
        let hfsq = 0.5 * f * f;
        if k == 0 {
            f - (hfsq - s * (hfsq + r))
        } else {
            dk * LN2_HI - ((hfsq - (s * (hfsq + r) + dk * LN2_LO)) - f)
        }
    } else if k == 0 {
        f - s * (f - r)
    } else {
        dk * LN2_HI - ((s * (f - r) - dk * LN2_LO) - f)
    }
}

/// `x` raised to the integer power `n`, by repeated squaring (the multiplications are in a
/// fixed order, so the result is deterministic; the error is a few ulps, growing with `|n|`).
#[must_use]
pub fn powi(x: f64, n: i32) -> f64 {
    let mut result = 1.0;
    let mut base = x;
    let mut e = n.unsigned_abs();
    while e > 0 {
        if e & 1 == 1 {
            result *= base;
        }
        base *= base;
        e >>= 1;
    }
    if n < 0 {
        1.0 / result
    } else {
        result
    }
}

/// `ln x` as an unevaluated sum of two doubles with a relative error of about `2^-64`, for a
/// finite `x > 0`.
///
/// `x = 2^k m` with `m` in `[sqrt(1/2), sqrt(2))`, `s = (m - 1) / (m + 1)`, `z = s^2` and
/// `ln m = 2 s (1 + z / 3 + z^2 / 5 + ...)`. The terms up to `z / 3` are carried in two doubles;
/// the rest is below `2^-12` of the result, so plain doubles are enough for it.
fn ln_two_doubles(x: f64) -> (f64, f64) {
    const SQRT_HALF: u64 = 0x3fe6_a09e_667f_3bcd;
    const THIRD_HI: f64 = 1.0 / 3.0;
    const THIRD_LO: f64 = f64::from_bits(0x3c75_5555_5555_5555);
    let (x, shift) = if x < f64::MIN_POSITIVE {
        (x * 18_014_398_509_481_984.0, -54) // 2^54, for a subnormal
    } else {
        (x, 0)
    };
    // The exponent that brings the bits of `x` into those of `[sqrt(1/2), sqrt(2))`.
    let k = (x.to_bits() as i64 - SQRT_HALF as i64) >> 52;
    let f = f64::from_bits((x.to_bits() as i64 - (k << 52)) as u64) - 1.0;

    // s = f / (2 + f): a quotient and its remainder.
    let (den, den_lo) = fast_two_sum(2.0, f);
    let inverse = 1.0 / den;
    let s = f * inverse;
    let (p, e) = two_product(s, den);
    let s_lo = (((f - p) - e) - s * den_lo) * inverse;

    let (z, e) = two_square(s);
    let z_lo = e + 2.0 * s * s_lo;
    // The sum of z^j / (2j + 5) up to z^10, by halves (Estrin).
    let z2 = z * z;
    let z4 = z2 * z2;
    let a = (1.0 / 5.0 + z * (1.0 / 7.0)) + z2 * (1.0 / 9.0 + z * (1.0 / 11.0));
    let b = (1.0 / 13.0 + z * (1.0 / 15.0)) + z2 * (1.0 / 17.0 + z * (1.0 / 19.0));
    let c = (1.0 / 21.0 + z * (1.0 / 23.0)) + z2 * (1.0 / 25.0);
    let tail = a + z4 * (b + z4 * c);
    // u = z / 3 + z^2 tail, then ln m = 2 s + 2 s u.
    let (u, e) = two_product(z, THIRD_HI);
    let u_lo = e + (z * THIRD_LO + z_lo * THIRD_HI) + z2 * tail;
    let (s, s_lo) = (2.0 * s, 2.0 * s_lo);
    let (v, e) = two_product(s, u);
    let v_lo = e + (s * u_lo + s_lo * u);

    let k = f64::from(k as i32 + shift);
    let (hi, e1) = fast_two_sum(k * LN2_HI, s);
    let (hi, e2) = fast_two_sum(hi, v);
    fast_two_sum(hi, (e1 + e2) + ((v_lo + s_lo) + k * LN2_LO))
}

/// `e^(y * l)` for the logarithm `l = hi + lo` of [`ln_two_doubles`].
fn exp_of_product(y: f64, (hi, lo): (f64, f64)) -> f64 {
    let p = y * hi;
    // Beyond every finite or nonzero result; what is left keeps `y` far from overflow below.
    if p > 710.0 {
        return f64::INFINITY;
    }
    if p < -746.0 {
        return 0.0;
    }
    if p.abs() < SMALL {
        return 1.0 + p;
    }
    let (p, e) = two_product(y, hi);
    let p_lo = e + y * lo;
    // p = k ln 2 + r, with |r| <= ln 2 / 2 and r itself in two doubles.
    let half = if p < 0.0 { -0.5 } else { 0.5 };
    let k = (INV_LN2 * p + half) as i32;
    let kf = f64::from(k);
    let (r, r_lo) = two_sum(p - kf * LN2_HI, p_lo - kf * LN2_LO);
    let c = exp_kernel(r);
    let (one, e) = fast_two_sum(1.0, r);
    scale_by_power_of_two(one + (e + (r_lo + (r * c) / (2.0 - c))), k)
}

/// `x` raised to the power `y` (C99 `pow` special cases), with the sign of an odd integer power
/// of a negative base. Within one ulp.
#[must_use]
pub fn powf(x: f64, y: f64) -> f64 {
    if y == 0.0 || x == 1.0 {
        return 1.0;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    let y_is_integer = y == y.trunc();
    let y_is_odd = y_is_integer && y.abs() < 9.007_199_254_740_992e15 && (y % 2.0).abs() == 1.0;
    if x == 0.0 {
        let negative_zero = x.is_sign_negative() && y_is_odd;
        return if y > 0.0 {
            if negative_zero {
                -0.0
            } else {
                0.0
            }
        } else if negative_zero {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    if y.is_infinite() {
        let a = x.abs();
        return if a == 1.0 {
            1.0
        } else if (a > 1.0) == (y > 0.0) {
            f64::INFINITY
        } else {
            0.0
        };
    }
    if x.is_infinite() {
        let magnitude = if y > 0.0 { f64::INFINITY } else { 0.0 };
        return if x < 0.0 && y_is_odd {
            -magnitude
        } else {
            magnitude
        };
    }
    if x < 0.0 && !y_is_integer {
        return f64::NAN;
    }
    let magnitude = exp_of_product(y, ln_two_doubles(x.abs()));
    if x < 0.0 && y_is_odd {
        -magnitude
    } else {
        magnitude
    }
}

#[cfg(test)]
#[path = "det_golden.rs"]
mod golden;
#[cfg(test)]
#[path = "det_tests.rs"]
mod tests;
