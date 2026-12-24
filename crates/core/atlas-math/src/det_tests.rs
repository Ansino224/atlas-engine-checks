//! Accuracy of the deterministic functions against the system library, special values, symmetries
//! and identities. The system library is the reference only for accuracy; determinism does not
//! depend on it (see `tests/det_tier.rs`).

use std::f64::consts::{FRAC_PI_2, PI};

use super::{acos, asin, atan, atan2, cos, exp, ln, powf, powi, sin, sin_cos, tan};
use crate::CounterRng;

/// Distance in units in the last place (`u64::MAX` if one is `NaN`).
fn ulps(a: f64, b: f64) -> u64 {
    if a.is_nan() || b.is_nan() {
        return if a.is_nan() && b.is_nan() {
            0
        } else {
            u64::MAX
        };
    }
    let key = |x: f64| {
        let bits = x.to_bits() as i64;
        if bits < 0 {
            i64::MIN - bits
        } else {
            bits
        }
    };
    key(a).abs_diff(key(b))
}

const SAMPLES: u64 = 200_000;

/// Largest distance to `reference` over `SAMPLES` inputs `input(random in [0, 1))`.
fn worst(
    stream: u64,
    input: impl Fn(f64) -> f64,
    ours: impl Fn(f64) -> f64,
    reference: impl Fn(f64) -> f64,
) -> (u64, f64) {
    let rng = CounterRng::new(0xdede);
    let mut worst = (0, 0.0);
    for i in 0..SAMPLES {
        let x = input(rng.f64(stream, i));
        let d = ulps(ours(x), reference(x));
        if d > worst.0 {
            worst = (d, x);
        }
    }
    worst
}

fn check(name: &str, bound: u64, result: (u64, f64)) {
    assert!(
        result.0 <= bound,
        "{name}: {} ulps at {:e} (bound {bound})",
        result.0,
        result.1
    );
}

#[test]
fn sin_and_cos_match_the_system_library_to_two_ulps() {
    for (name, scale) in [("|x| < 10", 10.0), ("|x| < 1e5", 1e5), ("|x| < 1e8", 1e8)] {
        let input = move |u: f64| (u * 2.0 - 1.0) * scale;
        check(&format!("sin {name}"), 2, worst(1, input, sin, f64::sin));
        check(&format!("cos {name}"), 2, worst(2, input, cos, f64::cos));
    }
    // Close to multiples of pi/2, where the reduction loses most bits.
    let near = |u: f64| (u * 1e6).floor() * FRAC_PI_2 + (u - 0.5) * 1e-9;
    check(
        "sin near multiples of pi/2",
        2,
        worst(3, near, sin, f64::sin),
    );
    check(
        "cos near multiples of pi/2",
        2,
        worst(4, near, cos, f64::cos),
    );
}

#[test]
fn sin_cos_is_exactly_sin_and_cos() {
    let rng = CounterRng::new(5);
    for i in 0..20_000 {
        let x = (rng.f64(0, i) * 2.0 - 1.0) * 1e4;
        let (s, c) = sin_cos(x);
        assert_eq!(
            (s.to_bits(), c.to_bits()),
            (sin(x).to_bits(), cos(x).to_bits())
        );
        assert!((s * s + c * c - 1.0).abs() < 4e-16, "x = {x}");
        assert_eq!(sin(-x).to_bits(), (-s).to_bits(), "odd at {x}");
        assert_eq!(cos(-x).to_bits(), c.to_bits(), "even at {x}");
    }
}

#[test]
fn sin_and_cos_special_values() {
    assert_eq!(sin(0.0).to_bits(), 0.0_f64.to_bits());
    assert_eq!(
        sin(-0.0).to_bits(),
        (-0.0_f64).to_bits(),
        "the sign of zero survives"
    );
    assert_eq!(cos(0.0), 1.0);
    assert_eq!(cos(-0.0), 1.0);
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(
            sin(bad).is_nan() && cos(bad).is_nan() && tan(bad).is_nan(),
            "{bad}"
        );
    }
    assert_eq!(sin(1e-300), 1e-300);
    assert_eq!(cos(1e-300), 1.0);
    // Exact points: the quadrants.
    assert!((sin(PI) - 1.224_646_799_147_353_2e-16).abs() < 1e-30);
    assert!((cos(FRAC_PI_2) - 6.123_233_995_736_766e-17).abs() < 1e-30);
    assert!((sin(FRAC_PI_2) - 1.0).abs() < 1e-16 && (cos(PI) + 1.0).abs() < 1e-16);
    // Beyond the exact range the result is still finite, deterministic and in range.
    for huge in [1e9, 1e12, 1e100, 1e300, f64::MAX] {
        let (s, c) = sin_cos(huge);
        assert!(s.abs() <= 1.0 && c.abs() <= 1.0, "{huge}");
        assert_eq!(sin_cos(huge), (s, c));
    }
}

#[test]
fn tan_is_close_to_the_system_library_away_from_the_poles() {
    check("tan", 6, worst(6, |u| (u * 2.0 - 1.0) * 1.5, tan, f64::tan));
    assert!((tan(PI / 4.0) - 1.0).abs() < 1e-15);
}

#[test]
fn exp_matches_the_system_library_to_two_ulps() {
    check(
        "exp",
        2,
        worst(7, |u| (u * 2.0 - 1.0) * 700.0, exp, f64::exp),
    );
    check(
        "exp small",
        2,
        worst(8, |u| (u * 2.0 - 1.0) * 2.0, exp, f64::exp),
    );
    check(
        "exp subnormal",
        2,
        worst(9, |u| -708.0 - u * 37.0, exp, f64::exp),
    );
    assert_eq!(exp(0.0), 1.0);
    assert_eq!(exp(f64::NEG_INFINITY), 0.0);
    assert_eq!(exp(f64::INFINITY), f64::INFINITY);
    assert_eq!(exp(710.0), f64::INFINITY);
    assert_eq!(exp(-746.0), 0.0);
    assert!(exp(f64::NAN).is_nan());
    assert!(exp(709.78).is_finite() && exp(709.78) > 1e308);
    assert!(exp(-745.0) > 0.0, "the smallest subnormals are reachable");
    assert_eq!(exp(1e-20), 1.0);
}

#[test]
fn ln_matches_the_system_library_to_two_ulps() {
    check(
        "ln over magnitudes",
        2,
        worst(
            10,
            |u| (u * 600.0 - 300.0).powi(1).exp2().max(1e-300),
            ln,
            f64::ln,
        ),
    );
    check(
        "ln near one",
        2,
        worst(11, |u| 1.0 + (u - 0.5) * 1e-3, ln, f64::ln),
    );
    check(
        "ln very near one",
        2,
        worst(12, |u| 1.0 + (u - 0.5) * 1e-9, ln, f64::ln),
    );
    check(
        "ln subnormal",
        2,
        worst(
            13,
            |u| u * 2.2e-308,
            |x| ln(x.max(5e-324)),
            |x| f64::ln(x.max(5e-324)),
        ),
    );
    assert_eq!(ln(1.0).to_bits(), 0.0_f64.to_bits());
    assert_eq!(ln(0.0), f64::NEG_INFINITY);
    assert_eq!(ln(-0.0), f64::NEG_INFINITY);
    assert!(ln(-1.0).is_nan() && ln(f64::NAN).is_nan());
    assert_eq!(ln(f64::INFINITY), f64::INFINITY);
    assert!(ln(f64::NEG_INFINITY).is_nan());
}

#[test]
fn exp_and_ln_are_inverses_to_a_few_ulps() {
    let rng = CounterRng::new(14);
    for i in 0..20_000 {
        let x = (rng.f64(0, i) * 2.0 - 1.0) * 100.0;
        let back = ln(exp(x));
        assert!(
            (back - x).abs() <= 1e-13 * x.abs().max(1.0),
            "{x} -> {back}"
        );
    }
}

#[test]
fn atan_and_atan2_match_the_system_library() {
    check(
        "atan",
        2,
        worst(15, |u| (u * 2.0 - 1.0) * 10.0, atan, f64::atan),
    );
    check(
        "atan wide",
        2,
        worst(16, |u| (u * 2.0 - 1.0) * 1e10, atan, f64::atan),
    );
    check(
        "atan small",
        2,
        worst(17, |u| (u * 2.0 - 1.0) * 0.5, atan, f64::atan),
    );
    let rng = CounterRng::new(18);
    let mut worst_atan2 = (0, 0.0, 0.0);
    for i in 0..SAMPLES {
        let (y, x) = (
            (rng.f64(1, i) * 2.0 - 1.0) * 100.0,
            (rng.f64(2, i) * 2.0 - 1.0) * 100.0,
        );
        let d = ulps(atan2(y, x), y.atan2(x));
        if d > worst_atan2.0 {
            worst_atan2 = (d, y, x);
        }
    }
    assert!(worst_atan2.0 <= 2, "atan2: {worst_atan2:?}");
}

#[test]
fn atan2_follows_c99_for_zeros_infinities_and_nan() {
    let values = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        2.5,
        -2.5,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ];
    for y in values {
        for x in values {
            let (a, b) = (atan2(y, x), y.atan2(x));
            assert!(ulps(a, b) <= 1, "atan2({y}, {x}) = {a}, expected {b}");
            if b == 0.0 {
                assert_eq!(
                    a.is_sign_negative(),
                    b.is_sign_negative(),
                    "sign of zero for ({y}, {x})"
                );
            }
        }
    }
    assert!(atan2(f64::NAN, 1.0).is_nan() && atan2(1.0, f64::NAN).is_nan());
    assert_eq!(atan2(1.0, 0.0), FRAC_PI_2);
    assert_eq!(atan2(0.0, -1.0), PI);
    assert!(ulps(atan2(1e-300, -1.0), PI) <= 1);
    assert!(ulps(atan2(1e300, 1e-300), FRAC_PI_2) <= 1);
}

#[test]
fn asin_and_acos_cover_their_domain() {
    check("asin", 4, worst(19, |u| u * 2.0 - 1.0, asin, f64::asin));
    check("acos", 4, worst(20, |u| u * 2.0 - 1.0, acos, f64::acos));
    for bad in [
        1.000_000_000_000_000_2,
        -1.000_000_000_000_000_2,
        f64::NAN,
        2.0,
        f64::INFINITY,
    ] {
        assert!(asin(bad).is_nan() && acos(bad).is_nan(), "{bad}");
    }
    assert_eq!(asin(1.0), FRAC_PI_2);
    assert_eq!(acos(1.0), 0.0);
    assert_eq!(acos(-1.0), PI);
    assert_eq!(asin(0.0), 0.0);
}

/// Worst distance of `powf` to the rows of the golden table that `keep` selects.
fn golden_pow_worst(keep: impl Fn(f64, f64) -> bool) -> (u64, f64, f64) {
    let mut worst = (0, 0.0, 0.0);
    for &(x, y, expected) in super::golden::POW {
        let (x, y) = (f64::from_bits(x), f64::from_bits(y));
        let d = ulps(powf(x, y), f64::from_bits(expected));
        if keep(x, y) && d > worst.0 {
            worst = (d, x, y);
        }
    }
    worst
}

/// The stated range of `powf`'s accuracy target (T-84).
fn in_stated_range(x: f64, y: f64) -> bool {
    (0.001..=20.0).contains(&x) && y.abs() <= 10.0
}

#[test]
fn powf_within_4_ulp_of_the_reference_over_the_stated_range() {
    let worst = golden_pow_worst(in_stated_range);
    assert!(worst.0 <= 1, "against 130-digit decimals: {worst:?}");
    // Random points against the system library, itself within one ulp: 2 here is at most 3 ulp
    // of the true value.
    let rng = CounterRng::new(21);
    let mut worst = (0, 0.0, 0.0);
    for i in 0..SAMPLES {
        let (x, y) = (
            rng.f64(1, i) * 19.999 + 1e-3,
            (rng.f64(2, i) * 2.0 - 1.0) * 10.0,
        );
        let d = ulps(powf(x, y), x.powf(y));
        if d > worst.0 {
            worst = (d, x, y);
        }
    }
    assert!(worst.0 <= 2, "against the system library: {worst:?}");
}

#[test]
fn powf_is_as_accurate_over_the_whole_exponent_range() {
    let worst = golden_pow_worst(|x, y| !in_stated_range(x, y));
    assert!(worst.0 <= 1, "{worst:?}");
}

#[test]
fn powf_of_integer_exponent_matches_powi_within_1_ulp() {
    // Whole bases whose power fits 53 bits: `powi` is exact there, and so must `powf` be.
    for base in 2..=40_i32 {
        let mut n = 0;
        while f64::from(base) * powi(f64::from(base), n) <= 9_007_199_254_740_992.0 {
            n += 1;
            let exact = powi(f64::from(base), n);
            assert_eq!(powf(f64::from(base), f64::from(n)), exact, "{base}^{n}");
            let odd = if n % 2 == 1 { -exact } else { exact };
            assert_eq!(powf(f64::from(-base), f64::from(n)), odd, "-{base}^{n}");
            let inverse = powf(f64::from(base), f64::from(-n));
            assert!(ulps(inverse, 1.0 / exact) <= 1, "{base}^-{n}");
        }
    }
    // Any base squared, or inverted: `powi` rounds once.
    let rng = CounterRng::new(22);
    for i in 0..SAMPLES {
        let x = rng.f64(1, i) * 40.0 - 20.0;
        for n in [-1, 1, 2] {
            let (a, b) = (powf(x, f64::from(n)), powi(x, n));
            assert!(ulps(a, b) <= 1, "{x:e}^{n}: {a:e} against {b:e}");
        }
    }
}

#[test]
fn powf_special_cases_unchanged() {
    // Every pair with a special value: C99 fixes the result, so the system library has the
    // same bits.
    let values = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
        2.0,
        -2.0,
        0.5,
        -0.5,
        3.0,
        -3.0,
        2.5,
        f64::MAX,
        f64::MIN,
        9_007_199_254_740_991.0,
        9_007_199_254_740_992.0,
        9_007_199_254_740_994.0,
        -9_007_199_254_740_991.0,
    ];
    for x in values {
        for y in values {
            let fixed = |v: f64| v == 0.0 || !v.is_finite();
            if fixed(x) || fixed(y) || x.abs() == 1.0 || y.abs() > 1e15 {
                assert_eq!(ulps(powf(x, y), x.powf(y)), 0, "{x:e}^{y:e}");
                assert_eq!(
                    powf(x, y).is_sign_negative() && !powf(x, y).is_nan(),
                    x.powf(y).is_sign_negative() && !x.powf(y).is_nan(),
                    "{x:e}^{y:e}"
                );
            }
        }
    }
}

#[test]
fn powf_saturates_and_rounds_at_the_ends_of_the_range() {
    assert_eq!(powf(2.0, 1023.0), f64::MAX / (2.0 - f64::EPSILON));
    assert_eq!(powf(2.0, 1024.0), f64::INFINITY);
    assert_eq!(powf(2.0, -1022.0), f64::MIN_POSITIVE);
    assert_eq!(powf(2.0, -1074.0), f64::from_bits(1));
    assert_eq!(powf(2.0, -1076.0), 0.0);
    assert_eq!(powf(-2.0, 1025.0), f64::NEG_INFINITY);
    assert_eq!(powf(-2.0, -1077.0).to_bits(), (-0.0_f64).to_bits());
    assert_eq!(powf(f64::MAX, f64::MIN), 0.0);
    // Exponents so small, or bases so close to one, that the result is next to 1.
    assert_eq!(powf(3.0, f64::from_bits(1)), 1.0);
    assert_eq!(powf(f64::MAX, 1e-300), 1.0);
    assert_eq!(powf(1.0 + f64::EPSILON, 1.0), 1.0 + f64::EPSILON);
    assert_eq!(powf(1.0 - f64::EPSILON, 1e300), 0.0);
    assert_eq!(powf(1.0 + f64::EPSILON, 1e300), f64::INFINITY);
}

#[test]
fn powf_follows_c99() {
    assert_eq!(powf(f64::NAN, 0.0), 1.0);
    assert_eq!(powf(1.0, f64::NAN), 1.0);
    assert!(powf(2.0, f64::NAN).is_nan() && powf(f64::NAN, 2.0).is_nan());
    assert_eq!(powf(0.0, 3.0), 0.0);
    assert_eq!(powf(-0.0, 3.0).to_bits(), (-0.0_f64).to_bits());
    assert_eq!(powf(-0.0, 2.0).to_bits(), 0.0_f64.to_bits());
    assert_eq!(powf(0.0, -1.0), f64::INFINITY);
    assert_eq!(powf(-0.0, -3.0), f64::NEG_INFINITY);
    assert_eq!(powf(-2.0, 3.0), -8.0);
    assert_eq!(powf(-2.0, 2.0), 4.0);
    assert!(powf(-2.0, 0.5).is_nan());
    assert_eq!(powf(2.0, f64::INFINITY), f64::INFINITY);
    assert_eq!(powf(0.5, f64::INFINITY), 0.0);
    assert_eq!(powf(-1.0, f64::INFINITY), 1.0);
    assert_eq!(powf(f64::INFINITY, -1.0), 0.0);
    assert_eq!(powf(f64::NEG_INFINITY, 3.0), f64::NEG_INFINITY);
    assert_eq!(powf(f64::NEG_INFINITY, 2.0), f64::INFINITY);
    assert_eq!(powf(10.0, 400.0), f64::INFINITY);
    assert_eq!(powf(10.0, -400.0), 0.0);
}

#[test]
fn powi_is_exact_where_multiplication_is_and_handles_negative_powers() {
    assert_eq!(powi(2.0, 10), 1024.0);
    assert_eq!(powi(2.0, -3), 0.125);
    assert_eq!(powi(3.0, 0), 1.0);
    assert_eq!(powi(-2.0, 3), -8.0);
    assert_eq!(powi(-2.0, 4), 16.0);
    assert_eq!(powi(10.0, 15), 1e15);
    assert_eq!(powi(0.0, 0), 1.0);
    assert_eq!(powi(0.0, -1), f64::INFINITY);
    assert_eq!(powi(2.0, i32::MIN), 0.0);
    // A long power: compare with the closed form (1 + e)^n = exp(n ln(1 + e)).
    let base = 1.000_000_1_f64;
    let exact = (1_000_000.0 * (base - 1.0).ln_1p()).exp();
    assert!((powi(base, 1_000_000) / exact - 1.0).abs() < 1e-9);
}

/// Prints the worst error against the system library and the speed of each function. Run with
/// `cargo test -p atlas-math --release det_measurements -- --ignored --nocapture`.
#[test]
#[ignore = "measurement, not a check"]
#[expect(clippy::too_many_lines, reason = "a printout, not logic")]
fn det_measurements() {
    use std::hint::black_box;
    use std::time::Instant;
    let report = |name: &str,
                  accuracy: (u64, f64),
                  ours: &dyn Fn(f64) -> f64,
                  system: &dyn Fn(f64) -> f64,
                  lo: f64,
                  hi: f64| {
        let n = 2_000_000_u32;
        let xs: Vec<f64> = (0..n)
            .map(|i| lo + (hi - lo) * f64::from(i) / f64::from(n))
            .collect();
        let time = |f: &dyn Fn(f64) -> f64| {
            let mut best = f64::MAX;
            for _ in 0..5 {
                let started = Instant::now();
                let mut sum = 0.0;
                for &x in &xs {
                    sum += f(black_box(x));
                }
                black_box(sum);
                best = best.min(started.elapsed().as_secs_f64());
            }
            best * 1e9 / f64::from(n)
        };
        println!(
            "{name:<10} worst {} ulp   det {:>5.1} ns   system {:>5.1} ns",
            accuracy.0,
            time(ours),
            time(system)
        );
    };
    report(
        "sin",
        worst(1, |u| (u * 2.0 - 1.0) * 1e5, sin, f64::sin),
        &sin,
        &f64::sin,
        -100.0,
        100.0,
    );
    report(
        "cos",
        worst(2, |u| (u * 2.0 - 1.0) * 1e5, cos, f64::cos),
        &cos,
        &f64::cos,
        -100.0,
        100.0,
    );
    report(
        "tan",
        worst(6, |u| (u * 2.0 - 1.0) * 1.5, tan, f64::tan),
        &tan,
        &f64::tan,
        -1.5,
        1.5,
    );
    report(
        "exp",
        worst(7, |u| (u * 2.0 - 1.0) * 700.0, exp, f64::exp),
        &exp,
        &f64::exp,
        -50.0,
        50.0,
    );
    report(
        "ln",
        worst(11, |u| 1.0 + (u - 0.5) * 1e-3, ln, f64::ln),
        &ln,
        &f64::ln,
        0.001,
        1000.0,
    );
    report(
        "atan",
        worst(15, |u| (u * 2.0 - 1.0) * 10.0, atan, f64::atan),
        &atan,
        &f64::atan,
        -10.0,
        10.0,
    );
    report(
        "asin",
        worst(19, |u| u * 2.0 - 1.0, asin, f64::asin),
        &asin,
        &f64::asin,
        -1.0,
        1.0,
    );
    let rng = CounterRng::new(18);
    let mut atan2_worst = 0;
    for i in 0..SAMPLES {
        let (y, x) = (
            (rng.f64(1, i) * 2.0 - 1.0) * 100.0,
            (rng.f64(2, i) * 2.0 - 1.0) * 100.0,
        );
        atan2_worst = atan2_worst.max(ulps(atan2(y, x), y.atan2(x)));
    }
    println!("atan2      worst {atan2_worst} ulp");
    let mut pow_worst = 0;
    for i in 0..SAMPLES {
        let (x, y) = (
            rng.f64(1, i) * 20.0 + 1e-3,
            (rng.f64(2, i) * 2.0 - 1.0) * 10.0,
        );
        pow_worst = pow_worst.max(ulps(powf(x, y), x.powf(y)));
    }
    println!("powf       worst {pow_worst} ulp (x in 0.001..20, y in -10..10)");
}

/// Worst distance, in ulps, to the correctly rounded references of `det_golden.rs` (computed
/// with 130-digit decimals, so they do not depend on the system library).
fn golden_worst(table: &[(u64, u64)], f: impl Fn(f64) -> f64) -> (u64, f64) {
    let mut worst = (0, 0.0);
    for &(input, expected) in table {
        let x = f64::from_bits(input);
        let d = ulps(f(x), f64::from_bits(expected));
        if d > worst.0 {
            worst = (d, x);
        }
    }
    worst
}

#[test]
fn every_function_is_within_one_or_two_ulps_of_the_correctly_rounded_value() {
    use super::golden::{ACOS, ASIN, ATAN, ATAN2, COS, EXP, LN, SIN, TAN};
    let table = [
        ("sin", golden_worst(SIN, sin), 1),
        ("cos", golden_worst(COS, cos), 1),
        ("tan", golden_worst(TAN, tan), 1),
        ("exp", golden_worst(EXP, exp), 1),
        ("ln", golden_worst(LN, ln), 1),
        ("atan", golden_worst(ATAN, atan), 1),
        ("asin", golden_worst(ASIN, asin), 1),
        ("acos", golden_worst(ACOS, acos), 1),
    ];
    for (name, (found, at), bound) in table {
        println!("{name}: {found} ulp at {at:e}");
        assert!(
            found <= bound,
            "{name}: {found} ulps at {at:e} (bound {bound})"
        );
    }
    let mut worst_atan2 = (0, 0.0, 0.0);
    for &(y, x, expected) in ATAN2 {
        let (y, x) = (f64::from_bits(y), f64::from_bits(x));
        let d = ulps(atan2(y, x), f64::from_bits(expected));
        if d > worst_atan2.0 {
            worst_atan2 = (d, y, x);
        }
    }
    println!("atan2: {worst_atan2:?}");
    assert!(worst_atan2.0 <= 1, "atan2: {worst_atan2:?}");
}

#[test]
fn exp_saturates_for_huge_arguments_and_negative_zero_keeps_its_sign_in_atan() {
    for huge in [710.0, 800.0, 1e5, 1e10, f64::MAX] {
        assert_eq!(exp(huge), f64::INFINITY, "{huge}");
    }
    for huge in [746.0, 800.0, 1e5, 1e10, f64::MAX] {
        assert_eq!(exp(-huge), 0.0, "-{huge}");
    }
    assert_eq!(atan(-0.0).to_bits(), (-0.0_f64).to_bits());
    assert_eq!(atan(0.0).to_bits(), 0.0_f64.to_bits());
}
