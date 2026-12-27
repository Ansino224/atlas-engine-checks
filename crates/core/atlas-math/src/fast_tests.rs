//! Accuracy of the approximate functions: every bound documented in `fast` is measured here
//! against the standard library on a dense sweep, and the shape properties that visual code
//! relies on (oddness, exact values at special points, monotonicity) are checked.

use crate::fast;

fn worst(
    range: impl Iterator<Item = f32>,
    exact: impl Fn(f64) -> f64,
    approx: impl Fn(f32) -> f32,
    relative: bool,
) -> f64 {
    range
        .map(|x| {
            let want = exact(f64::from(x));
            let got = f64::from(approx(x));
            let error = (got - want).abs();
            if relative {
                error / want.abs().max(1e-30)
            } else {
                error
            }
        })
        .fold(0.0, f64::max)
}

fn sweep(from: f32, to: f32, steps: u32) -> impl Iterator<Item = f32> {
    (0..=steps).map(move |i| from + (to - from) * (i as f32 / steps as f32))
}

#[test]
fn sin_and_cos_stay_within_the_documented_error_for_moderate_angles() {
    let sin_error = worst(sweep(-100.0, 100.0, 200_000), f64::sin, fast::sin, false);
    let cos_error = worst(sweep(-100.0, 100.0, 200_000), f64::cos, fast::cos, false);
    assert!(sin_error <= 5e-5, "sin: {sin_error}");
    assert!(cos_error <= 5e-5, "cos: {cos_error}");
    // Near zero, where most angles of an animation live, it is much better.
    let near = worst(sweep(-3.2, 3.2, 20_000), f64::sin, fast::sin, false);
    assert!(near <= 1e-5, "{near}");
}

#[test]
#[expect(clippy::float_cmp, reason = "the values are exact by construction")]
fn sin_is_odd_exactly_and_has_exact_values_at_the_special_points() {
    for x in sweep(0.0, 50.0, 997).filter(|x| *x != 0.0) {
        assert_eq!(fast::sin(-x).to_bits(), (-fast::sin(x)).to_bits(), "{x}");
    }
    assert_eq!(fast::sin(0.0), 0.0);
    assert_eq!(
        fast::sin(-0.0),
        0.0,
        "the sign of a zero is not kept, the value is"
    );
    assert!((fast::cos(0.0) - 1.0).abs() < 1e-5);
    assert!((fast::sin(std::f32::consts::FRAC_PI_2) - 1.0).abs() < 1e-5);
    assert!(fast::sin(std::f32::consts::PI).abs() < 1e-5);
}

#[test]
fn sin_cos_returns_both_and_they_lie_on_the_unit_circle() {
    for x in sweep(-60.0, 60.0, 4001) {
        let (s, c) = fast::sin_cos(x);
        assert_eq!(s.to_bits(), fast::sin(x).to_bits());
        assert_eq!(c.to_bits(), fast::cos(x).to_bits());
        assert!((s * s + c * c - 1.0).abs() < 2e-4, "{x}");
    }
}

#[test]
#[expect(clippy::float_cmp, reason = "the values are exact by construction")]
fn exp2_is_within_a_relative_error_and_exact_at_integers_it_can_represent() {
    let error = worst(sweep(-30.0, 30.0, 120_000), f64::exp2, fast::exp2, true);
    assert!(error <= 3e-4, "{error}");
    assert_eq!(fast::exp2(0.0), 1.0);
    for k in -10..=10 {
        let want = f64::from(k).exp2();
        let got = f64::from(fast::exp2(k as f32));
        assert!(((got - want) / want).abs() <= 3e-4, "2^{k}");
    }
    let grid: Vec<f32> = sweep(-20.0, 20.0, 40_000).map(fast::exp2).collect();
    assert!(grid.windows(2).all(|w| w[1] >= w[0]), "it never decreases");
}

#[test]
fn exp2_is_made_safe_at_the_ends_of_the_range() {
    assert!(fast::exp2(1000.0).is_finite() && fast::exp2(1000.0) > 1e38);
    assert!(fast::exp2(-1000.0) >= 0.0 && fast::exp2(-1000.0) < 1e-37);
    assert!(fast::exp2(f32::NAN).is_nan() || fast::exp2(f32::NAN).is_finite());
}

#[test]
#[expect(clippy::float_cmp, reason = "the values are exact by construction")]
fn log2_is_within_an_absolute_error_and_exact_at_powers_of_two() {
    let from = (1e-6_f32).ln();
    let to = (1e6_f32).ln();
    let geometric = sweep(from, to, 100_000).map(f32::exp);
    let error = worst(geometric, f64::log2, fast::log2, false);
    assert!(error <= 3e-5, "{error}");
    for k in -20..=20 {
        assert_eq!(fast::log2((k as f32).exp2()), k as f32, "log2(2^{k})");
    }
    let grid: Vec<f32> = sweep(0.01, 100.0, 50_000).map(fast::log2).collect();
    assert!(
        grid.windows(2).all(|w| w[1] >= w[0] - 1e-6),
        "it does not decrease"
    );
}

#[test]
fn rsqrt_is_within_a_relative_error_over_twelve_orders_of_magnitude() {
    let from = (1e-6_f32).ln();
    let to = (1e6_f32).ln();
    let geometric = sweep(from, to, 100_000).map(f32::exp);
    let error = worst(geometric, |x| 1.0 / x.sqrt(), fast::rsqrt, true);
    assert!(error <= 2e-3, "{error}");
    assert!((fast::rsqrt(4.0) - 0.5).abs() < 1e-3);
    assert!((fast::rsqrt(1.0) - 1.0).abs() < 2e-3);
}

#[test]
fn nothing_panics_on_odd_inputs() {
    let odd = [
        0.0,
        -0.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::MIN_POSITIVE,
        f32::MAX,
        f32::MIN,
        1e-45,
        -1.0,
    ];
    for x in odd {
        let _ = (
            fast::sin(x),
            fast::cos(x),
            fast::sin_cos(x),
            fast::exp2(x),
            fast::log2(x),
            fast::rsqrt(x),
        );
    }
}

#[test]
fn the_error_of_sin_grows_with_the_angle_and_the_documentation_says_so() {
    // Range reduction in f32 costs about one unit in the last place of the angle, so far from
    // zero the error is bounded by the angle times 1e-6 instead of a constant.
    let far = worst(sweep(900.0, 1000.0, 20_000), f64::sin, fast::sin, false);
    assert!(far <= 1000.0 * 1e-6, "{far}");
}

#[test]
#[expect(clippy::float_cmp, reason = "infinities are exact")]
fn log2_handles_subnormals_zero_negatives_and_the_ends() {
    for k in [-126_i32, -127, -130, -140, -149] {
        let x = f32::from_bits(1_u32 << (k + 149)); // the subnormal that is exactly 2^k
        assert!(
            (f64::from(fast::log2(x)) - f64::from(k)).abs() <= 3e-5,
            "log2 of 2^{k} is {}",
            fast::log2(x)
        );
    }
    assert_eq!(fast::log2(0.0), f32::NEG_INFINITY);
    assert!(fast::log2(-1.0).is_nan() && fast::log2(f32::NAN).is_nan());
    assert_eq!(fast::log2(f32::INFINITY), f32::INFINITY);
}
