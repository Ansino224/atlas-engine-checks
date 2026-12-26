//! Tests of the robust predicates: conventions, algebraic laws (properties), agreement with the
//! arbitrary-precision oracle of `crate::oracle`, non-finite input, the expansion layer.

#![expect(
    clippy::cast_possible_wrap,
    clippy::trivially_copy_pass_by_ref,
    clippy::cast_lossless,
    reason = "Test and benchmark code: short mathematical names, exact float comparisons of exactly computed values, and index loops that mirror the algorithms"
)]

use proptest::prelude::*;

use super::expansion::Expansion;
use super::{
    incircle, incircle_exact, incircle_fast, insphere, insphere_exact, insphere_fast, orient2d,
    orient2d_exact, orient2d_fast, orient3d, orient3d_exact, orient3d_fast, Sign, P2, P3,
};
use crate::oracle::{det, rand_f64, Big};
use crate::CounterRng;

// ---------------------------------------------------------------------------------------------
// The oracle: the same determinants as exact integer arithmetic.
// ---------------------------------------------------------------------------------------------

fn bg(x: f64) -> Big {
    Big::scaled(x)
}

fn row2(p: P2, q: P2) -> Vec<Big> {
    vec![bg(p[0]).sub(&bg(q[0])), bg(p[1]).sub(&bg(q[1]))]
}

fn row3(p: P3, q: P3) -> Vec<Big> {
    vec![
        bg(p[0]).sub(&bg(q[0])),
        bg(p[1]).sub(&bg(q[1])),
        bg(p[2]).sub(&bg(q[2])),
    ]
}

fn with_lift(mut row: Vec<Big>) -> Vec<Big> {
    let lift = row.iter().fold(Big::zero(), |t, x| t.add(&x.mul(x)));
    // The lift has scale 2 and the coordinates scale 1; the determinant stays homogeneous
    // because every term takes exactly one lift, so the sign is unaffected by a common factor.
    row.push(lift);
    row
}

/// Sign of the exact determinant, as the public sign type.
fn sgn(d: &Big) -> Sign {
    Sign::from_i8(d.signum() as i8)
}

pub fn oracle_orient2d(a: P2, b: P2, c: P2) -> Sign {
    sgn(&det(&[row2(a, c), row2(b, c)]))
}

pub fn oracle_orient3d(a: P3, b: P3, c: P3, d: P3) -> Sign {
    sgn(&det(&[row3(a, d), row3(b, d), row3(c, d)]))
}

pub fn oracle_incircle(a: P2, b: P2, c: P2, d: P2) -> Sign {
    sgn(&det(&[
        with_lift(row2(a, d)),
        with_lift(row2(b, d)),
        with_lift(row2(c, d)),
    ]))
}

pub fn oracle_insphere(a: P3, b: P3, c: P3, d: P3, e: P3) -> Sign {
    // Rows (a-e, |a-e|^2), ...: its sign is the convention "positive inside for a positively
    // oriented tetrahedron" (checked by the convention test).
    sgn(&det(&[
        with_lift(row3(a, e)),
        with_lift(row3(b, e)),
        with_lift(row3(c, e)),
        with_lift(row3(d, e)),
    ]))
}

// ---------------------------------------------------------------------------------------------
// Conventions
// ---------------------------------------------------------------------------------------------

#[test]
fn orient2d_convention() {
    let (a, b, c) = ([0.0, 0.0], [1.0, 0.0], [0.0, 1.0]);
    assert_eq!(orient2d(a, b, c), Sign::Pos, "counter-clockwise");
    assert_eq!(orient2d(a, c, b), Sign::Neg, "clockwise");
    assert_eq!(orient2d(a, b, [2.0, 0.0]), Sign::Zero, "collinear");
    assert_eq!(orient2d(a, a, a), Sign::Zero, "all equal");
    assert_eq!(orient2d(a, b, a), Sign::Zero, "repeated point");
}

#[test]
fn orient3d_convention() {
    let (a, b, c) = ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    // a, b, c counter-clockwise seen from +z; d below the plane.
    assert_eq!(orient3d(a, b, c, [0.0, 0.0, -1.0]), Sign::Pos);
    assert_eq!(orient3d(a, b, c, [0.0, 0.0, 1.0]), Sign::Neg);
    assert_eq!(orient3d(a, b, c, [0.3, 0.3, 0.0]), Sign::Zero);
}

#[test]
fn incircle_convention() {
    let (a, b, c) = ([1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]); // counter-clockwise, unit circle
    assert_eq!(orient2d(a, b, c), Sign::Pos);
    assert_eq!(incircle(a, b, c, [0.0, 0.0]), Sign::Pos, "inside");
    assert_eq!(incircle(a, b, c, [2.0, 0.0]), Sign::Neg, "outside");
    assert_eq!(incircle(a, b, c, [0.0, -1.0]), Sign::Zero, "on the circle");
}

#[test]
fn insphere_convention() {
    // A positively oriented tetrahedron inscribed in the unit sphere.
    let (a, b, c, d) = (
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [-1.0, 0.0, 0.0],
    );
    let orient = orient3d(a, b, c, d);
    let (a, b, c, d) = if orient == Sign::Pos {
        (a, b, c, d)
    } else {
        (b, a, c, d)
    };
    assert_eq!(orient3d(a, b, c, d), Sign::Pos);
    assert_eq!(insphere(a, b, c, d, [0.0, 0.0, 0.0]), Sign::Pos, "inside");
    assert_eq!(insphere(a, b, c, d, [2.0, 0.0, 0.0]), Sign::Neg, "outside");
    assert_eq!(
        insphere(a, b, c, d, [0.0, -1.0, 0.0]),
        Sign::Zero,
        "on the sphere"
    );
    assert_eq!(
        insphere(b, a, c, d, [0.0, 0.0, 0.0]),
        Sign::Neg,
        "wrong orientation flips"
    );
}

#[test]
fn sign_helpers() {
    assert_eq!(Sign::of(2.0), Sign::Pos);
    assert_eq!(Sign::of(-0.5), Sign::Neg);
    assert_eq!(Sign::of(0.0), Sign::Zero);
    assert_eq!(Sign::of(-0.0), Sign::Zero);
    assert_eq!(Sign::of(f64::NAN), Sign::Zero);
    assert_eq!(
        (-Sign::Pos, -Sign::Neg, -Sign::Zero),
        (Sign::Neg, Sign::Pos, Sign::Zero)
    );
    assert_eq!(
        (Sign::Neg.as_i8(), Sign::Zero.as_i8(), Sign::Pos.as_i8()),
        (-1, 0, 1)
    );
}

// ---------------------------------------------------------------------------------------------
// Random inputs against the oracle
// ---------------------------------------------------------------------------------------------

fn rng() -> CounterRng {
    CounterRng::new(0x0070_b057)
}

fn pt2(r: &CounterRng, s: u64, i: u64, e: (i32, i32)) -> P2 {
    [rand_f64(r, s, i, e.0, e.1), rand_f64(r, s + 1, i, e.0, e.1)]
}

fn pt3(r: &CounterRng, s: u64, i: u64, e: (i32, i32)) -> P3 {
    [
        rand_f64(r, s, i, e.0, e.1),
        rand_f64(r, s + 1, i, e.0, e.1),
        rand_f64(r, s + 2, i, e.0, e.1),
    ]
}

/// `p` with each coordinate moved by up to `k` units in the last place.
fn jitter<const N: usize>(r: &CounterRng, s: u64, i: u64, p: [f64; N], k: u64) -> [f64; N] {
    let mut out = p;
    for (j, x) in out.iter_mut().enumerate() {
        let m = r.u64(s + j as u64, i) % (2 * k + 1);
        let bits = x.to_bits();
        *x = f64::from_bits(if m >= k {
            bits + (m - k)
        } else {
            bits - (k - m)
        });
    }
    out
}

#[test]
fn random_inputs_agree_with_the_oracle_in_every_exponent_range() {
    let r = rng();
    for (n, range) in [(0, (-3, 3)), (1, (-60, 60)), (2, (-90, 90))] {
        for i in 0..400_u64 {
            let s = 10 * (n + 1);
            let (a, b, c, d) = (
                pt2(&r, s, i, range),
                pt2(&r, s + 2, i, range),
                pt2(&r, s + 4, i, range),
                pt2(&r, s + 6, i, range),
            );
            assert_eq!(
                orient2d(a, b, c),
                oracle_orient2d(a, b, c),
                "{a:?} {b:?} {c:?}"
            );
            assert_eq!(
                incircle(a, b, c, d),
                oracle_incircle(a, b, c, d),
                "{a:?} {b:?} {c:?} {d:?}"
            );
            let (a3, b3, c3, d3, e3) = (
                pt3(&r, s + 20, i, range),
                pt3(&r, s + 23, i, range),
                pt3(&r, s + 26, i, range),
                pt3(&r, s + 29, i, range),
                pt3(&r, s + 32, i, range),
            );
            assert_eq!(orient3d(a3, b3, c3, d3), oracle_orient3d(a3, b3, c3, d3));
            if i < 150 {
                assert_eq!(
                    insphere(a3, b3, c3, d3, e3),
                    oracle_insphere(a3, b3, c3, d3, e3),
                    "{a3:?} {b3:?} {c3:?} {d3:?} {e3:?}"
                );
            }
        }
    }
}

#[test]
fn exact_stage_agrees_with_the_oracle_and_with_the_filter_when_it_decides() {
    let r = rng();
    let range = (-8, 8);
    let (mut decided, mut total) = (0, 0);
    for i in 0..600_u64 {
        let (a, b, c) = (
            pt2(&r, 100, i, range),
            pt2(&r, 102, i, range),
            pt2(&r, 104, i, range),
        );
        // Half of the cases are made nearly collinear.
        let c = if i % 2 == 0 {
            c
        } else {
            jitter(&r, 110, i, [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5], 3)
        };
        let exact = orient2d_exact(a, b, c);
        assert_eq!(exact, oracle_orient2d(a, b, c));
        total += 1;
        if let Some(fast) = orient2d_fast(a, b, c) {
            assert_eq!(fast, exact, "filter decided wrongly");
            decided += 1;
        }
        let d = jitter(&r, 120, i, a, 2);
        let e_in = incircle_exact(a, b, c, d);
        assert_eq!(e_in, oracle_incircle(a, b, c, d));
        if let Some(fast) = incircle_fast(a, b, c, d) {
            assert_eq!(fast, e_in);
        }
        let (p, q, s3, t) = (
            pt3(&r, 130, i, range),
            pt3(&r, 133, i, range),
            pt3(&r, 136, i, range),
            pt3(&r, 139, i, range),
        );
        let t = if i % 2 == 0 {
            t
        } else {
            jitter(&r, 142, i, p, 2)
        };
        let o3 = orient3d_exact(p, q, s3, t);
        assert_eq!(o3, oracle_orient3d(p, q, s3, t));
        if let Some(fast) = orient3d_fast(p, q, s3, t) {
            assert_eq!(fast, o3);
        }
        if i < 120 {
            let u = pt3(&r, 150, i, range);
            let ins = insphere_exact(p, q, s3, t, u);
            assert_eq!(ins, oracle_insphere(p, q, s3, t, u));
            if let Some(fast) = insphere_fast(p, q, s3, t, u) {
                assert_eq!(fast, ins);
            }
        }
    }
    assert!(
        decided > 0 && decided < total,
        "the mix should exercise both stages"
    );
}

#[test]
fn the_filter_decides_almost_every_well_conditioned_input() {
    let r = rng();
    let (mut fast2, mut fast3, mut fasti, mut fasts) = (0, 0, 0, 0);
    let n = 2000_u64;
    for i in 0..n {
        let e = (0, 0);
        let (a, b, c, d) = (
            pt2(&r, 200, i, e),
            pt2(&r, 202, i, e),
            pt2(&r, 204, i, e),
            pt2(&r, 206, i, e),
        );
        fast2 += u64::from(orient2d_fast(a, b, c).is_some());
        fasti += u64::from(incircle_fast(a, b, c, d).is_some());
        let (p, q, s, t, u) = (
            pt3(&r, 210, i, e),
            pt3(&r, 213, i, e),
            pt3(&r, 216, i, e),
            pt3(&r, 219, i, e),
            pt3(&r, 222, i, e),
        );
        fast3 += u64::from(orient3d_fast(p, q, s, t).is_some());
        fasts += u64::from(insphere_fast(p, q, s, t, u).is_some());
    }
    for (name, k) in [
        ("orient2d", fast2),
        ("incircle", fasti),
        ("orient3d", fast3),
        ("insphere", fasts),
    ] {
        assert!(
            k * 100 >= n * 98,
            "{name}: the filter decided only {k} of {n}"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Properties
// ---------------------------------------------------------------------------------------------

fn small(v: i32) -> f64 {
    f64::from(v)
}

fn p2s() -> impl Strategy<Value = P2> {
    (-8..=8_i32, -8..=8_i32).prop_map(|(x, y)| [small(x), small(y)])
}

fn p3s() -> impl Strategy<Value = P3> {
    (-6..=6_i32, -6..=6_i32, -6..=6_i32).prop_map(|(x, y, z)| [small(x), small(y), small(z)])
}

/// Doubles with random bits: wide exponents, arbitrary significands.
fn wide() -> impl Strategy<Value = f64> {
    (any::<u64>(), -40..=40_i32).prop_map(|(bits, e)| {
        f64::from_bits((bits & (1 << 63)) | (((1023 + e) as u64) << 52) | (bits & ((1 << 52) - 1)))
    })
}

proptest! {
    #[test]
    fn prop_orient2d_swap_antisymmetry_and_cyclic_invariance(a in p2s(), b in p2s(), c in p2s()) {
        let s = orient2d(a, b, c);
        prop_assert_eq!(orient2d(b, a, c), -s);
        prop_assert_eq!(orient2d(a, c, b), -s);
        prop_assert_eq!(orient2d(b, c, a), s);
        prop_assert_eq!(orient2d(c, a, b), s);
    }

    #[test]
    fn prop_orient3d_swap_antisymmetry(a in p3s(), b in p3s(), c in p3s(), d in p3s()) {
        let s = orient3d(a, b, c, d);
        prop_assert_eq!(orient3d(b, a, c, d), -s);
        prop_assert_eq!(orient3d(a, c, b, d), -s);
        prop_assert_eq!(orient3d(a, b, d, c), -s);
        prop_assert_eq!(orient3d(b, c, a, d), s, "even permutation");
    }

    #[test]
    fn prop_incircle_swap_antisymmetry(a in p2s(), b in p2s(), c in p2s(), d in p2s()) {
        let s = incircle(a, b, c, d);
        prop_assert_eq!(incircle(b, a, c, d), -s);
        prop_assert_eq!(incircle(a, c, b, d), -s);
        prop_assert_eq!(incircle(b, c, a, d), s);
    }

    #[test]
    fn prop_insphere_swap_antisymmetry(a in p3s(), b in p3s(), c in p3s(), d in p3s(), e in p3s()) {
        let s = insphere(a, b, c, d, e);
        prop_assert_eq!(insphere(b, a, c, d, e), -s);
        prop_assert_eq!(insphere(a, b, d, c, e), -s);
    }

    #[test]
    fn prop_translation_by_representable_offset_is_invariant(
        a in p2s(), b in p2s(), c in p2s(), d in p2s(), t in (-1000..=1000_i32, -1000..=1000_i32),
    ) {
        // Integers stay exactly representable, so the translated problem is the same problem.
        let m = |p: P2| [p[0] + small(t.0), p[1] + small(t.1)];
        prop_assert_eq!(orient2d(m(a), m(b), m(c)), orient2d(a, b, c));
        prop_assert_eq!(incircle(m(a), m(b), m(c), m(d)), incircle(a, b, c, d));
    }

    #[test]
    fn prop_translation_in_3d(a in p3s(), b in p3s(), c in p3s(), d in p3s(), e in p3s(), t in (-500..=500_i32, -500..=500_i32, -500..=500_i32)) {
        let m = |p: P3| [p[0] + small(t.0), p[1] + small(t.1), p[2] + small(t.2)];
        prop_assert_eq!(orient3d(m(a), m(b), m(c), m(d)), orient3d(a, b, c, d));
        prop_assert_eq!(insphere(m(a), m(b), m(c), m(d), m(e)), insphere(a, b, c, d, e));
    }

    #[test]
    fn prop_scaling_by_a_power_of_two_is_invariant(a in p2s(), b in p2s(), c in p2s(), d in p2s(), k in -30..=30_i32) {
        let f = 2.0_f64.powi(k);
        let m = |p: P2| [p[0] * f, p[1] * f];
        prop_assert_eq!(orient2d(m(a), m(b), m(c)), orient2d(a, b, c));
        prop_assert_eq!(incircle(m(a), m(b), m(c), m(d)), incircle(a, b, c, d));
    }

    #[test]
    fn prop_integer_lattice_matches_native_integer_arithmetic(a in p2s(), b in p2s(), c in p2s(), d in p2s()) {
        let i = |p: P2| [p[0] as i64, p[1] as i64];
        let (ia, ib, ic, id) = (i(a), i(b), i(c), i(d));
        let o = (ia[0] - ic[0]) * (ib[1] - ic[1]) - (ia[1] - ic[1]) * (ib[0] - ic[0]);
        prop_assert_eq!(orient2d(a, b, c).as_i8() as i64, o.signum());
        let lift = |p: [i64; 2]| (p[0] - id[0]) * (p[0] - id[0]) + (p[1] - id[1]) * (p[1] - id[1]);
        let det = lift(ia) * ((ib[0] - id[0]) * (ic[1] - id[1]) - (ic[0] - id[0]) * (ib[1] - id[1]))
            + lift(ib) * ((ic[0] - id[0]) * (ia[1] - id[1]) - (ia[0] - id[0]) * (ic[1] - id[1]))
            + lift(ic) * ((ia[0] - id[0]) * (ib[1] - id[1]) - (ib[0] - id[0]) * (ia[1] - id[1]));
        prop_assert_eq!(incircle(a, b, c, d).as_i8() as i64, det.signum());
    }

    #[test]
    fn prop_agrees_with_the_naive_determinant_when_it_is_far_from_zero(
        ax in wide(), ay in wide(), bx in wide(), by in wide(), cx in wide(), cy in wide(),
    ) {
        let naive = (ax - cx) * (by - cy) - (ay - cy) * (bx - cx);
        let scale = ((ax - cx) * (by - cy)).abs() + ((ay - cy) * (bx - cx)).abs();
        prop_assume!(naive.abs() > 1e-6 * scale);
        prop_assert_eq!(orient2d([ax, ay], [bx, by], [cx, cy]), Sign::of(naive));
    }

    #[test]
    fn prop_wide_exponent_inputs_match_the_oracle(
        ax in wide(), ay in wide(), bx in wide(), by in wide(), cx in wide(), cy in wide(), dx in wide(), dy in wide(),
    ) {
        let (a, b, c, d) = ([ax, ay], [bx, by], [cx, cy], [dx, dy]);
        prop_assert_eq!(orient2d(a, b, c), oracle_orient2d(a, b, c));
        prop_assert_eq!(incircle(a, b, c, d), oracle_incircle(a, b, c, d));
    }
}

// ---------------------------------------------------------------------------------------------
// Non-finite input and range
// ---------------------------------------------------------------------------------------------

#[test]
fn non_finite_coordinates_give_zero_and_undecided_filters() {
    let bad = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY];
    let ok2: P2 = [0.5, 0.25];
    let ok3: P3 = [0.5, 0.25, 0.125];
    for &v in &bad {
        for slot in 0..2 {
            let mut p = ok2;
            p[slot] = v;
            for (x, y, z, w) in [
                (p, ok2, ok2, ok2),
                (ok2, p, ok2, ok2),
                (ok2, ok2, p, ok2),
                (ok2, ok2, ok2, p),
            ] {
                assert_eq!(incircle(x, y, z, w), Sign::Zero);
                assert_eq!(incircle_exact(x, y, z, w), Sign::Zero);
                assert_eq!(incircle_fast(x, y, z, w), None);
            }
            assert_eq!(orient2d(p, ok2, [1.0, 1.0]), Sign::Zero);
            assert_eq!(orient2d_exact(ok2, [1.0, 1.0], p), Sign::Zero);
            assert_eq!(orient2d_fast(ok2, p, [1.0, 1.0]), None);
        }
        for slot in 0..3 {
            let mut p = ok3;
            p[slot] = v;
            assert_eq!(orient3d(p, ok3, [1.0; 3], [2.0; 3]), Sign::Zero);
            assert_eq!(orient3d_exact([2.0; 3], ok3, [1.0; 3], p), Sign::Zero);
            assert_eq!(orient3d_fast(ok3, p, [1.0; 3], [2.0; 3]), None);
            assert_eq!(insphere(p, ok3, [1.0; 3], [2.0; 3], [3.0; 3]), Sign::Zero);
            assert_eq!(
                insphere_exact([3.0; 3], ok3, [1.0; 3], [2.0; 3], p),
                Sign::Zero
            );
            assert_eq!(insphere_fast(ok3, [1.0; 3], [2.0; 3], [3.0; 3], p), None);
        }
    }
}

#[test]
fn out_of_range_magnitudes_never_panic_and_the_filter_never_lies() {
    let huge = [1e300, -1e300];
    let tiny = [1e-300, 2e-300];
    let sets: [(P2, P2, P2); 3] = [
        (huge, [0.0, 1.0], [1e299, 5.0]),
        (tiny, [0.0, 0.0], [3e-300, 1e-310]),
        ([f64::MAX, f64::MAX], [-f64::MAX, f64::MAX], [0.0, 0.0]),
    ];
    for (a, b, c) in sets {
        let _ = orient2d(a, b, c);
        let _ = incircle(a, b, c, a);
        if let Some(s) = orient2d_fast(a, b, c) {
            assert_eq!(s, oracle_orient2d(a, b, c));
        }
    }
    // Overflow in the filter (the determinant becomes infinite) is undecided, not a sign.
    assert_eq!(
        orient2d_fast([f64::MAX, 0.0], [0.0, f64::MAX], [-f64::MAX, -f64::MAX]),
        None
    );
}

// ---------------------------------------------------------------------------------------------
// Expansion layer
// ---------------------------------------------------------------------------------------------

fn value(x: &Expansion) -> Big {
    x.components()
        .iter()
        .fold(Big::zero(), |t, &c| t.add(&bg(c)))
}

fn nonoverlapping_increasing(x: &Expansion) -> bool {
    let c = x.components();
    c.iter().all(|&v| v != 0.0)
        && c.windows(2).all(|w| {
            // Increasing magnitude and the bits do not overlap: the lower part is below the
            // lowest set bit of the upper one.
            let (lo, hi) = (w[0], w[1]);
            let ulp_hi_low_bit = {
                let m = hi.to_bits() & ((1 << 52) - 1);
                let e = (hi.to_bits() >> 52) & 0x7ff;
                2.0_f64
                    .powi(e as i32 - 1075 + m.trailing_zeros().min(52) as i32 + i32::from(e == 0))
            };
            lo.abs() < hi.abs() && lo.abs() < ulp_hi_low_bit
        })
}

#[test]
fn expansion_arithmetic_is_exact_and_stays_nonoverlapping() {
    let r = rng();
    for i in 0..300_u64 {
        let v: Vec<f64> = (0..6).map(|k| rand_f64(&r, 300 + k, i, -40, 40)).collect();
        let x = Expansion::diff(v[0], v[1]);
        let y = Expansion::product(v[2], v[3]);
        let z = Expansion::from_f64(v[4]);
        assert_eq!(value(&x), bg(v[0]).sub(&bg(v[1])));
        assert_eq!(value(&y).shl(1074), bg(v[2]).mul(&bg(v[3])));
        let sum = x.add(&y).add(&z);
        assert_eq!(value(&sum), value(&x).add(&value(&y)).add(&value(&z)));
        let diff = sum.sub(&sum);
        assert!(diff.components().is_empty(), "x - x is the empty expansion");
        let scaled = sum.scale(v[5]);
        assert_eq!(value(&scaled).shl(1074), value(&sum).mul(&bg(v[5])));
        let prod = sum.mul(&x);
        assert_eq!(value(&prod).shl(1074), value(&sum).mul(&value(&x)));
        for e in [&x, &y, &sum, &scaled, &prod] {
            assert!(nonoverlapping_increasing(e), "{:?}", e.components());
        }
        assert_eq!(sum.neg().sign().map(|s| -s), sum.sign());
    }
    assert_eq!(Expansion::from_f64(0.0).sign(), Some(0));
    assert_eq!(Expansion::from_f64(f64::NAN).sign(), None);
    assert_eq!(Expansion::from_f64(f64::INFINITY).sign(), None);
    assert_eq!(Expansion::diff(1.0, 1.0).sign(), Some(0));
    assert_eq!(Expansion::default().scale(3.0).sign(), Some(0));
}
