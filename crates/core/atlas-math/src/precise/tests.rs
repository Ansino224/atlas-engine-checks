//! Tests of `precise`: every error-free transformation against exact integer arithmetic (the
//! oracle in `crate::oracle`), compensated sums against the exact sum with a stated bound,
//! double-double against exact products and quotients.

#![expect(
    clippy::float_cmp,
    clippy::many_single_char_names,
    clippy::trivially_copy_pass_by_ref,
    reason = "Test and benchmark code: short mathematical names, exact float comparisons of exactly computed values, and index loops that mirror the algorithms"
)]

use proptest::prelude::*;

use super::{
    dot2, fast_two_sum, kahan_sum, naive_dot, naive_sum, neumaier_sum, pairwise_sum, split, sum2,
    two_diff, two_product, two_square, two_sum, Accumulator, DoubleDouble,
};
use crate::oracle::{rand_f64, Big, SCALE_BITS};
use crate::CounterRng;

fn rng() -> CounterRng {
    CounterRng::new(0x9e3_7001)
}

/// `x * 2^1074` as a big integer.
fn b(x: f64) -> Big {
    Big::scaled(x)
}

/// Exact `sum(xs)` scaled by `2^1074`.
fn exact_sum(xs: &[f64]) -> Big {
    xs.iter().fold(Big::zero(), |t, &x| t.add(&b(x)))
}

/// Exact `sum(x * y)` scaled by `2^2148`.
fn exact_dot(xs: &[f64], ys: &[f64]) -> Big {
    xs.iter()
        .zip(ys)
        .fold(Big::zero(), |t, (&x, &y)| t.add(&b(x).mul(&b(y))))
}

// ---------------------------------------------------------------------------------------------
// Error-free transformations
// ---------------------------------------------------------------------------------------------

#[test]
fn two_sum_is_exact_over_wide_exponents_and_cancellation() {
    let r = rng();
    for i in 0..4000 {
        let a = rand_f64(&r, 1, i, -300, 300);
        // Every third pair is a near-cancellation: b is -a perturbed in the last bits.
        let c = if i % 3 == 0 {
            -f64::from_bits(a.to_bits() ^ (r.u64(5, i) & 0xfff))
        } else {
            rand_f64(&r, 2, i, -300, 300)
        };
        let (s, e) = two_sum(a, c);
        assert_eq!(s, a + c);
        assert_eq!(b(s).add(&b(e)), b(a).add(&b(c)), "{a:e} {c:e}");
        let (s2, e2) = two_sum(c, a);
        assert_eq!((s, e), (s2, e2), "two_sum must not depend on the order");
        if a.abs() >= c.abs() {
            assert_eq!(fast_two_sum(a, c), (s, e));
        }
    }
}

#[test]
fn two_diff_is_exact() {
    let r = rng();
    for i in 0..4000 {
        let a = rand_f64(&r, 3, i, -200, 200);
        let c = if i % 2 == 0 {
            f64::from_bits(a.to_bits() ^ (r.u64(6, i) & 0xff))
        } else {
            rand_f64(&r, 4, i, -200, 200)
        };
        let (d, e) = two_diff(a, c);
        assert_eq!(d, a - c);
        assert_eq!(b(d).add(&b(e)), b(a).sub(&b(c)));
    }
}

#[test]
fn split_halves_have_26_bits_and_add_up() {
    let r = rng();
    for i in 0..4000 {
        let a = rand_f64(&r, 7, i, -300, 300);
        let (hi, lo) = split(a);
        assert_eq!(b(hi).add(&b(lo)), b(a));
        assert!(hi.to_bits() & ((1 << 27) - 1) == 0, "hi {hi:e}");
        assert!(
            lo == 0.0 || lo.to_bits() & ((1 << 27) - 1) == 0,
            "lo {lo:e}"
        );
    }
}

#[test]
fn two_product_is_exact_and_matches_the_fused_error() {
    let r = rng();
    for i in 0..4000 {
        let a = rand_f64(&r, 8, i, -200, 200);
        let c = rand_f64(&r, 9, i, -200, 200);
        let (p, e) = two_product(a, c);
        assert_eq!(p, a * c);
        // p + e == a * c exactly; the product carries the scale twice.
        assert_eq!(
            b(p).add(&b(e)).shl(SCALE_BITS),
            b(a).mul(&b(c)),
            "{a:e} {c:e}"
        );
        // The fused operation gives the same error term (used here only as a cross-check).
        assert_eq!(e, a.mul_add(c, -p));
        assert_eq!(two_square(a), two_product(a, a));
    }
}

#[test]
fn two_product_edge_cases() {
    assert_eq!(two_product(0.0, 5.0), (0.0, 0.0));
    assert_eq!(two_product(1.0, 1.0), (1.0, 0.0));
    // (1 + 2^-30)^2 = 1 + 2^-29 + 2^-60: the last term is the error.
    let x = 1.0 + 2.0_f64.powi(-30);
    assert_eq!(
        two_product(x, x),
        (1.0 + 2.0_f64.powi(-29), 2.0_f64.powi(-60))
    );
    // Large operands near the documented limit stay exact.
    let big = 2.0_f64.powi(990) * (1.0 + 2.0_f64.powi(-40));
    let (p, e) = two_product(big, 1.5);
    assert_eq!(b(p).add(&b(e)).shl(SCALE_BITS), b(big).mul(&b(1.5)));
    // Beyond the limit nothing panics.
    let (p, _) = two_product(f64::MAX, f64::MAX);
    assert!(p.is_infinite());
    assert!(two_sum(f64::NAN, 1.0).0.is_nan());
    assert!(two_sum(f64::INFINITY, 1.0).0.is_infinite());
}

proptest! {
    #[test]
    fn prop_two_sum_exact(abits in any::<u64>(), bbits in any::<u64>()) {
        // Keep exponents moderate so the integer oracle stays small.
        let squash = |x: u64| {
            let e = 1023 - 200 + ((x >> 52) & 0x7ff) % 400;
            f64::from_bits((x & !(0x7ff << 52)) | (e << 52))
        };
        let (x, y) = (squash(abits), squash(bbits));
        let (s, e) = two_sum(x, y);
        prop_assert_eq!(b(s).add(&b(e)), b(x).add(&b(y)));
    }

    #[test]
    fn prop_two_product_exact(abits in any::<u64>(), bbits in any::<u64>()) {
        let squash = |x: u64| {
            let e = 1023 - 100 + ((x >> 52) & 0x7ff) % 200;
            f64::from_bits((x & !(0x7ff << 52)) | (e << 52))
        };
        let (x, y) = (squash(abits), squash(bbits));
        let (p, e) = two_product(x, y);
        prop_assert_eq!(b(p).add(&b(e)).shl(SCALE_BITS), b(x).mul(&b(y)));
    }
}

// ---------------------------------------------------------------------------------------------
// Sums and dot products
// ---------------------------------------------------------------------------------------------

/// Whether `|result - exact| <= 2^-52 |exact| + n^2 2^-100 sum|x|` (the bound of `Sum2`/`Dot2`),
/// all in exact integers. `scale` is the number of extra scale bits (1074 or 2148).
fn within_compensated_bound(result: &Big, exact: &Big, abs_sum: &Big, n: usize) -> bool {
    let err = result.sub(exact).abs();
    let lhs = err.shl(100);
    let rhs = exact
        .abs()
        .shl(48)
        .add(&abs_sum.mul(&Big::from_i128((n * n) as i128)));
    lhs.cmp_sign(&rhs) <= 0
}

fn cancelling_array(r: &CounterRng, stream: u64, n: usize, spread: i32) -> Vec<f64> {
    // Large terms that cancel, small terms that decide the sum.
    let mut v: Vec<f64> = (0..n as u64)
        .map(|i| rand_f64(r, stream, i, -spread, spread))
        .collect();
    let half = n / 2;
    for i in 0..half {
        v[half + i] = if i % 2 == 0 { -v[i] } else { -v[i] * 1.0 };
    }
    v
}

#[test]
fn classic_cancellation_cases() {
    let big = 1e100;
    assert_eq!(naive_sum(&[big, 1.0, -big]), 0.0);
    assert_eq!(neumaier_sum(&[big, 1.0, -big]), 1.0);
    assert_eq!(sum2(&[big, 1.0, -big]), 1.0);
    assert_eq!(neumaier_sum(&[1.0, big, 1.0, -big]), 2.0);
    assert_eq!(sum2(&[1.0, big, 1.0, -big]), 2.0);
    // Kahan's compensation is lost when a term exceeds the running sum.
    assert_ne!(kahan_sum(&[1.0, big, 1.0, -big]), 2.0);
    assert_eq!(neumaier_sum(&[]), 0.0);
    assert_eq!(pairwise_sum(&[]), 0.0);
    assert_eq!(sum2(&[]), 0.0);
    assert_eq!(dot2(&[], &[]), 0.0);
    // 0.1 added ten times: the naive sum misses 1.0 by one ulp, the compensated sums do not.
    let tenth = [0.1_f64; 10];
    assert_ne!(naive_sum(&tenth), 1.0);
    assert_eq!(neumaier_sum(&tenth), 1.0);
    assert_eq!(kahan_sum(&tenth), 1.0);
    assert_eq!(sum2(&tenth), 1.0);
}

#[test]
fn compensated_sums_meet_their_error_bound_on_cancelling_data() {
    let r = rng();
    for (k, n) in [4_usize, 9, 40, 200, 1000].into_iter().enumerate() {
        for trial in 0..8_u64 {
            let mut v = cancelling_array(&r, 20 + k as u64 * 10 + trial, n, 60);
            // The decisive small terms: perturb one cancelling pair.
            v[n - 1] += 1.0e-3 * v[0];
            let exact = exact_sum(&v);
            let abs_sum = v.iter().fold(Big::zero(), |t, &x| t.add(&b(x).abs()));
            for (name, got) in [("sum2", sum2(&v)), ("neumaier", neumaier_sum(&v))] {
                assert!(
                    within_compensated_bound(&b(got), &exact, &abs_sum, n),
                    "{name} n={n} trial={trial}"
                );
            }
        }
    }
}

#[test]
fn the_bound_test_has_power_the_naive_sum_fails_it() {
    let big = 2.0_f64.powi(60);
    let v = [big, 1.0, -big];
    let exact = exact_sum(&v);
    let abs_sum = v.iter().fold(Big::zero(), |t, &x| t.add(&b(x).abs()));
    assert!(!within_compensated_bound(
        &b(naive_sum(&v)),
        &exact,
        &abs_sum,
        3
    ));
    assert!(within_compensated_bound(&b(sum2(&v)), &exact, &abs_sum, 3));
}

#[test]
fn dot2_meets_its_error_bound() {
    let r = rng();
    for (k, n) in [3_usize, 10, 64, 300].into_iter().enumerate() {
        for trial in 0..8_u64 {
            let xs = cancelling_array(&r, 100 + k as u64 * 10 + trial, n, 30);
            let mut ys: Vec<f64> = (0..n as u64)
                .map(|i| rand_f64(&r, 200 + trial, i, -30, 30))
                .collect();
            // Make terms cancel: pair i with i + n/2 uses equal x magnitude and equal y.
            let half = n / 2;
            for i in 0..half {
                ys[half + i] = ys[i];
            }
            let exact = exact_dot(&xs, &ys);
            let abs_sum = xs
                .iter()
                .zip(&ys)
                .fold(Big::zero(), |t, (&x, &y)| t.add(&b(x).mul(&b(y)).abs()));
            // Both sides carry 2148 scale bits; compare in that scale.
            let got = dot2(&xs, &ys);
            assert!(
                within_compensated_bound(&b(got).shl(SCALE_BITS), &exact, &abs_sum, n),
                "n={n} trial={trial}"
            );
        }
    }
    assert_eq!(dot2(&[1.0], &[1.0, 2.0]), 1.0, "shorter slice wins");
    assert_eq!(dot2(&[1e16, 1.0, -1e16], &[1.0; 3]), 1.0);
    assert_eq!(naive_dot(&[1e16, 1.0, -1e16], &[1.0; 3]), 0.0);
}

#[test]
fn pairwise_sum_has_the_documented_tree() {
    let r = rng();
    let v: Vec<f64> = (0..30).map(|i| rand_f64(&r, 300, i, -5, 5)).collect();
    assert_eq!(pairwise_sum(&v[..8]), naive_sum(&v[..8]));
    assert_eq!(pairwise_sum(&v[..3]), naive_sum(&v[..3]));
    // 9 values: split 4 | 5, both leaves.
    assert_eq!(
        pairwise_sum(&v[..9]),
        naive_sum(&v[..4]) + naive_sum(&v[4..9])
    );
    // 20 values: split 10 | 10, each split 5 | 5.
    let ten = |s: &[f64]| naive_sum(&s[..5]) + naive_sum(&s[5..10]);
    assert_eq!(pairwise_sum(&v[..20]), ten(&v[..10]) + ten(&v[10..20]));
}

#[test]
fn pairwise_sum_is_far_more_accurate_than_naive_on_long_runs() {
    let n = 1 << 20;
    let v = vec![0.1_f64; n];
    // Exact sum of n copies of the double 0.1.
    let exact = b(0.1).mul(&Big::from_i128(n as i128));
    let err = |got: f64| b(got).sub(&exact).abs();
    let (naive, pair, comp) = (
        err(naive_sum(&v)),
        err(pairwise_sum(&v)),
        err(neumaier_sum(&v)),
    );
    assert!(
        naive.shl(7).cmp_sign(&pair) >= 0,
        "pairwise not 128x better"
    );
    // The compensated sum is the nearest double or its neighbour.
    let ulp = b(f64::EPSILON * (n as f64) * 0.1 * 0.5);
    assert!(comp.cmp_sign(&ulp) <= 0);
}

#[test]
fn non_finite_inputs_follow_ieee() {
    let inf = f64::INFINITY;
    for f in [neumaier_sum, sum2, kahan_sum, pairwise_sum] {
        assert!(f(&[1.0, f64::NAN, 2.0]).is_nan());
        assert_eq!(f(&[1.0, inf, 2.0]), inf);
        assert_eq!(f(&[-inf, 1.0]), -inf);
        assert!(f(&[inf, -inf]).is_nan());
        assert_eq!(f(&[f64::MAX, f64::MAX]), inf, "overflow gives infinity");
    }
    assert!(dot2(&[f64::NAN], &[1.0]).is_nan());
    assert_eq!(dot2(&[inf, 1.0], &[2.0, 3.0]), inf);
    assert!(dot2(&[inf], &[0.0]).is_nan());
}

#[test]
fn accumulator_equals_neumaier_and_streams() {
    let r = rng();
    let v: Vec<f64> = (0..500).map(|i| rand_f64(&r, 400, i, -40, 40)).collect();
    let mut acc = Accumulator::new();
    for &x in &v {
        acc.add(x);
    }
    assert_eq!(acc.value().to_bits(), neumaier_sum(&v).to_bits());
    assert_eq!(Accumulator::default().value(), 0.0);
    let mut copy = acc;
    copy.add(1.0);
    assert_ne!(
        copy.value().to_bits(),
        acc.value().to_bits(),
        "Copy is a snapshot"
    );
}

// ---------------------------------------------------------------------------------------------
// Double-double
// ---------------------------------------------------------------------------------------------

fn dd_value(x: DoubleDouble) -> Big {
    b(x.hi).add(&b(x.lo))
}

fn random_dd(r: &CounterRng, stream: u64, i: u64, emin: i32, emax: i32) -> DoubleDouble {
    let hi = rand_f64(r, stream, i, emin, emax);
    // A second part 2^-55..2^-80 times smaller: a genuine 100-bit number.
    let lo = hi * rand_f64(r, stream + 50, i, -80, -55);
    DoubleDouble::from_sum(hi, lo)
}

/// Whether `|got - want| * 2^bits <= |want|` (both scaled alike).
fn rel_within(got: &Big, want: &Big, bits: usize) -> bool {
    got.sub(want).abs().shl(bits).cmp_sign(&want.abs()) <= 0
}

#[test]
fn double_double_constructors_are_exact() {
    let r = rng();
    for i in 0..500 {
        let (x, y) = (
            rand_f64(&r, 500, i, -100, 100),
            rand_f64(&r, 501, i, -100, 100),
        );
        let s = DoubleDouble::from_sum(x, y);
        assert_eq!(dd_value(s), b(x).add(&b(y)));
        assert_eq!(s.to_f64(), x + y);
        let p = DoubleDouble::from_product(x, y);
        assert_eq!(dd_value(p).shl(SCALE_BITS), b(x).mul(&b(y)));
    }
    assert_eq!(DoubleDouble::ZERO.to_f64(), 0.0);
    assert_eq!(DoubleDouble::ONE.to_f64(), 1.0);
    assert_eq!(DoubleDouble::from_f64(2.5).hi, 2.5);
    assert!(DoubleDouble::from_f64(1.0).is_finite());
    assert!(!DoubleDouble::from_f64(f64::NAN).is_finite());
}

#[test]
fn double_double_add_sub_mul_div_sqrt_match_exact_arithmetic() {
    let r = rng();
    for i in 0..1500 {
        let a = random_dd(&r, 600, i, -60, 60);
        let c = random_dd(&r, 601, i, -60, 60);
        let (va, vc) = (dd_value(a), dd_value(c));

        let sum = a + c;
        let want = va.add(&vc);
        // Cancellation can make the relative error large; the absolute bound is relative to the
        // larger operand.
        let scale = va.abs().add(&vc.abs());
        assert!(
            dd_value(sum).sub(&want).abs().shl(102).cmp_sign(&scale) <= 0,
            "add {a:?} {c:?}"
        );
        let diff = a - c;
        assert!(
            dd_value(diff)
                .sub(&va.sub(&vc))
                .abs()
                .shl(102)
                .cmp_sign(&scale)
                <= 0,
            "sub"
        );

        let prod = a * c;
        assert!(
            rel_within(&dd_value(prod).shl(SCALE_BITS), &va.mul(&vc), 102),
            "mul {a:?} {c:?}"
        );

        let quot = a / c;
        // quot * c == a within 2^-100 relative.
        let back = dd_value(quot).mul(&vc);
        assert!(
            rel_within(&back, &va.shl(SCALE_BITS), 100),
            "div {a:?} {c:?}"
        );

        let pos = a.abs();
        let root = pos.sqrt();
        let sq = dd_value(root).mul(&dd_value(root));
        assert!(
            rel_within(&sq, &dd_value(pos).shl(SCALE_BITS), 100),
            "sqrt {pos:?}"
        );
    }
}

#[test]
fn double_double_known_values_and_ordering() {
    let third = DoubleDouble::ONE / DoubleDouble::from_f64(3.0);
    let one = third * DoubleDouble::from_f64(3.0);
    assert!(((one - DoubleDouble::ONE).abs()).hi < 2.0_f64.powi(-104));
    let two = DoubleDouble::from_f64(2.0);
    let root = two.sqrt();
    assert!((root * root - two).abs().hi < 2.0_f64.powi(-102));
    // A value that no single double holds: 1 + 2^-80.
    let tiny = DoubleDouble::ONE + DoubleDouble::from_f64(2.0_f64.powi(-80));
    assert_eq!(tiny.hi, 1.0);
    assert_eq!(tiny.lo, 2.0_f64.powi(-80));
    assert!(tiny > DoubleDouble::ONE);
    assert!(DoubleDouble::ONE < tiny);
    assert_eq!(tiny.partial_cmp(&tiny), Some(std::cmp::Ordering::Equal));
    assert!(DoubleDouble::from_f64(f64::NAN)
        .partial_cmp(&DoubleDouble::ONE)
        .is_none());
    assert_eq!((-tiny).hi, -1.0);
    assert_eq!((-tiny).abs(), tiny);
    assert_eq!(tiny - tiny, DoubleDouble::ZERO);
}

#[test]
fn double_double_special_values_do_not_panic() {
    assert!(DoubleDouble::from_f64(-1.0).sqrt().hi.is_nan());
    assert!(DoubleDouble::from_f64(f64::NAN).sqrt().hi.is_nan());
    assert_eq!(DoubleDouble::ZERO.sqrt().hi, 0.0);
    assert!(DoubleDouble::from_f64(f64::INFINITY)
        .sqrt()
        .hi
        .is_infinite());
    let by_zero = DoubleDouble::ONE / DoubleDouble::ZERO;
    assert!(!by_zero.is_finite());
    let big = DoubleDouble::from_f64(f64::MAX);
    assert!(!(big * big).is_finite());
    assert!(!(DoubleDouble::from_f64(f64::NAN) + DoubleDouble::ONE).is_finite());
}
