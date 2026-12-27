//! Tests of the cheap filter, the adaptive stages (B, C, D of Shewchuk's code) and the
//! stack-allocated expansion: against the exact stage, against the big-integer oracle, and for
//! every early exit of the adaptive stages.

#![expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "Test code: bit patterns of doubles are moved by units in the last place"
)]

use super::adaptive::{self, Stage};
use super::expansion::{Expansion, Fx};
use super::tests::{oracle_incircle, oracle_insphere, oracle_orient2d, oracle_orient3d};
use super::{
    incircle_exact, incircle_fast, insphere_exact, insphere_fast, orient2d, orient2d_exact,
    orient2d_fast, orient3d, orient3d_exact, orient3d_fast, Sign, P2, P3,
};
use crate::oracle::{rand_f64, Big};
use crate::CounterRng;

/// Exact powers of two (no `powi`: platform float functions are off the deterministic path).
const TWO_M40: f64 = f64::from_bits((1023 - 40) << 52); // fixed: 2^-40
const TWO_M60: f64 = f64::from_bits((1023 - 60) << 52); // fixed: 2^-60
const TWO_M70: f64 = f64::from_bits((1023 - 70) << 52); // fixed: 2^-70

fn rng() -> CounterRng {
    CounterRng::new(0x00ad_a97e)
}

/// `p` with each coordinate moved by up to `2^k` units in the last place, `k` drawn per case.
fn jitter<const N: usize>(r: &CounterRng, s: u64, i: u64, p: [f64; N]) -> [f64; N] {
    let k = r.u32(s + 50, i) % 44;
    let span = 1_u64 << k;
    let mut out = p;
    for (j, x) in out.iter_mut().enumerate() {
        if x.abs() < 1e-100 || r.u32(s + 60 + j as u64, i).is_multiple_of(3) {
            continue;
        }
        let m = r.u64(s + j as u64, i) % (2 * span + 1);
        let bits = x.to_bits();
        *x = f64::from_bits(if m >= span {
            bits.saturating_add(m - span)
        } else {
            bits.saturating_sub(span - m)
        });
    }
    out
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + t * (b - a)
}

/// A point of the line `a b` (rounded), perturbed.
fn near_line(r: &CounterRng, i: u64) -> (P2, P2, P2) {
    let a = [rand_f64(r, 1, i, -3, 3), rand_f64(r, 2, i, -3, 3)];
    let b = [rand_f64(r, 3, i, -3, 3), rand_f64(r, 4, i, -3, 3)];
    let t = f64::from(r.u32(5, i) % 1024) / 512.0 - 0.5;
    let c = [lerp(a[0], b[0], t), lerp(a[1], b[1], t)];
    (a, b, jitter(r, 10, i, c))
}

fn near_plane(r: &CounterRng, i: u64) -> (P3, P3, P3, P3) {
    let p = |s: u64| {
        [
            rand_f64(r, s, i, -3, 3),
            rand_f64(r, s + 1, i, -3, 3),
            rand_f64(r, s + 2, i, -3, 3),
        ]
    };
    let (a, b, c) = (p(1), p(4), p(7));
    let (u, v) = (
        f64::from(r.u32(20, i) % 1024) / 512.0 - 0.5,
        f64::from(r.u32(21, i) % 1024) / 512.0 - 0.5,
    );
    let d = [0, 1, 2].map(|k| a[k] + u * (b[k] - a[k]) + v * (c[k] - a[k]));
    (a, b, c, jitter(r, 30, i, d))
}

/// Integer points of the circle `x^2 + y^2 = 25` and the sphere `x^2 + y^2 + z^2 = 9`.
const CIRCLE: [P2; 8] = [
    [5.0, 0.0],
    [0.0, 5.0],
    [3.0, 4.0],
    [-3.0, 4.0],
    [3.0, -4.0],
    [-4.0, -3.0],
    [4.0, 3.0],
    [-5.0, 0.0],
];
const SPHERE: [P3; 8] = [
    [3.0, 0.0, 0.0],
    [0.0, 3.0, 0.0],
    [0.0, 0.0, -3.0],
    [1.0, 2.0, 2.0],
    [-2.0, 1.0, 2.0],
    [2.0, -2.0, 1.0],
    [-1.0, -2.0, -2.0],
    [2.0, 2.0, -1.0],
];

#[test]
fn fast_filter_never_decides_a_sign_the_exact_stage_contradicts() {
    let r = rng();
    let (mut decided, mut cases) = ([0_u64; 4], [0_u64; 4]);
    // orient2d: random, near-collinear, collinear on a lattice.
    for i in 0..1_200_000_u64 {
        let (a, b, c) = match i % 3 {
            0 => (
                [rand_f64(&r, 1, i, -4, 4), rand_f64(&r, 2, i, -4, 4)],
                [rand_f64(&r, 3, i, -4, 4), rand_f64(&r, 4, i, -4, 4)],
                [rand_f64(&r, 5, i, -4, 4), rand_f64(&r, 6, i, -4, 4)],
            ),
            _ => near_line(&r, i),
        };
        cases[0] += 1;
        if let Some(s) = orient2d_fast(a, b, c) {
            decided[0] += 1;
            assert_eq!(s, orient2d_exact(a, b, c), "{a:?} {b:?} {c:?}");
            if i % 4000 == 0 {
                assert_eq!(s, oracle_orient2d(a, b, c));
            }
        }
    }
    for i in 0..500_000_u64 {
        let (a, b, c, d) = near_plane(&r, i);
        cases[1] += 1;
        if let Some(s) = orient3d_fast(a, b, c, d) {
            decided[1] += 1;
            assert_eq!(s, orient3d_exact(a, b, c, d), "{a:?} {b:?} {c:?} {d:?}");
            if i % 5000 == 0 {
                assert_eq!(s, oracle_orient3d(a, b, c, d));
            }
        }
    }
    for i in 0..250_000_u64 {
        let pick = |s: u64| CIRCLE[(r.u32(s, i) % 8) as usize];
        let (a, b, c, d) = (
            jitter(&r, 100, i, pick(1)),
            pick(2),
            jitter(&r, 110, i, pick(3)),
            jitter(&r, 120, i, pick(4)),
        );
        cases[2] += 1;
        if let Some(s) = incircle_fast(a, b, c, d) {
            decided[2] += 1;
            assert_eq!(s, incircle_exact(a, b, c, d), "{a:?} {b:?} {c:?} {d:?}");
            if i % 5000 == 0 {
                assert_eq!(s, oracle_incircle(a, b, c, d));
            }
        }
    }
    for i in 0..60_000_u64 {
        let pick = |s: u64| SPHERE[(r.u32(s, i) % 8) as usize];
        let (a, b, c, d, e) = (
            pick(1),
            jitter(&r, 100, i, pick(2)),
            pick(3),
            jitter(&r, 110, i, pick(4)),
            jitter(&r, 120, i, pick(5)),
        );
        cases[3] += 1;
        if let Some(s) = insphere_fast(a, b, c, d, e) {
            decided[3] += 1;
            assert_eq!(s, insphere_exact(a, b, c, d, e));
            if i % 2000 == 0 {
                assert_eq!(s, oracle_insphere(a, b, c, d, e));
            }
        }
    }
    // The filter is not vacuous: it decides a share of every family.
    for k in 0..4 {
        assert!(decided[k] * 20 > cases[k], "predicate {k}: {decided:?}");
        assert!(decided[k] < cases[k], "predicate {k} has undecided cases");
    }
}

#[test]
fn subnormal_and_huge_coordinates_do_not_overflow_the_filter() {
    // Documented behaviour (module documentation of `robust`): every stage is exact for
    // coordinates that are zero or have a magnitude in [2^-100, 2^100]. On the huge side
    // (up to 2^1022) an overflow makes the filter undecided and the exact stage answers Zero,
    // so a decided answer is the truth and the full predicate is the truth or Zero. On the tiny
    // side (below 2^-100, down to the subnormals) a product can underflow, which none of the
    // stages (nor Shewchuk's) account for: only "never panics" is promised there.
    let r = rng();
    let ranges = [(-100, 100), (900, 1022), (-1022, -900), (-1022, -1021)];
    for (n, &(lo, hi)) in ranges.iter().enumerate() {
        for i in 0..4000_u64 {
            let s = 10 * (n as u64 + 1);
            let p = |k: u64| {
                [
                    rand_f64(&r, s + k, i, lo, hi),
                    rand_f64(&r, s + k + 1, i, lo, hi),
                ]
            };
            let (a, b, c) = (p(0), p(2), p(4));
            let (a, b, c) = if i % 2 == 0 {
                (a, b, c)
            } else {
                (a, b, jitter(&r, 90, i, a))
            };
            let q = |k: u64| {
                [
                    rand_f64(&r, s + k, i, lo, hi),
                    rand_f64(&r, s + k + 1, i, lo, hi),
                    rand_f64(&r, s + k + 2, i, lo, hi),
                ]
            };
            let (a3, b3, c3, d3) = (q(10), q(13), q(16), jitter(&r, 95, i, q(19)));
            let finite = a.iter().chain(&b).chain(&c).all(|x| x.is_finite())
                && [a3, b3, c3, d3].iter().flatten().all(|x| x.is_finite());
            let (full2, full3) = (orient2d(a, b, c), orient3d(a3, b3, c3, d3));
            if !finite || lo < -100 {
                continue; // no panic is all that is promised
            }
            let (t2, t3) = (oracle_orient2d(a, b, c), oracle_orient3d(a3, b3, c3, d3));
            if let Some(f) = orient2d_fast(a, b, c) {
                assert_eq!(f, t2, "filter lied at {a:?} {b:?} {c:?}");
            }
            if let Some(f) = orient3d_fast(a3, b3, c3, d3) {
                assert_eq!(f, t3, "filter lied at {a3:?} {b3:?} {c3:?} {d3:?}");
            }
            if hi <= 100 {
                assert_eq!((full2, full3), (t2, t3));
            } else {
                assert!(full2 == t2 || full2 == Sign::Zero, "{a:?} {b:?} {c:?}");
                assert!(
                    full3 == t3 || full3 == Sign::Zero,
                    "{a3:?} {b3:?} {c3:?} {d3:?}"
                );
            }
        }
    }
    // Subnormal coordinates: no panic, whatever the answer.
    let tiny = f64::from_bits(3);
    let _ = orient2d([tiny, 0.0], [0.0, tiny], [tiny, tiny]);
    let _ = orient3d([tiny, 0.0, tiny], [0.0, tiny, 0.0], [tiny; 3], [0.0; 3]);
}

// ---------------------------------------------------------------------------------------------
// Adaptive stages
// ---------------------------------------------------------------------------------------------

/// A family of 2D inputs that reach every stage: generic, lattice (collinear or off by a tiny
/// step), the diagonal `y = x` of arbitrary reals (exactly degenerate, inexact differences),
/// and near-collinear.
fn case2(r: &CounterRng, i: u64) -> (P2, P2, P2) {
    let lat = |s: u64| f64::from(r.u32(s, i) % 19) - 9.0;
    match i % 6 {
        0 => (
            [rand_f64(r, 1, i, -4, 4), rand_f64(r, 2, i, -4, 4)],
            [rand_f64(r, 3, i, -4, 4), rand_f64(r, 4, i, -4, 4)],
            [rand_f64(r, 5, i, -4, 4), rand_f64(r, 6, i, -4, 4)],
        ),
        1 => {
            let t = lat(7);
            (
                [lat(1), lat(2)],
                [lat(3), lat(4)],
                [
                    lat(1) + t * (lat(3) - lat(1)),
                    lat(2) + t * (lat(4) - lat(2)),
                ],
            )
        }
        2 => (
            [lat(1), lat(2)],
            [lat(3), lat(4)],
            [lat(5), lat(6) + TWO_M60],
        ),
        3 => {
            let d = |s: u64| rand_f64(r, s, i, -3, 3);
            ([d(1), d(1)], [d(2), d(2)], [d(3), d(3)])
        }
        4 => near_line(r, i),
        _ => (
            [lat(1), lat(2)],
            [lat(3), lat(4)],
            [lat(5) + TWO_M40, lat(6)],
        ),
    }
}

fn case3(r: &CounterRng, i: u64) -> (P3, P3, P3, P3) {
    let lat = |s: u64| f64::from(r.u32(s, i) % 11) - 5.0;
    let l3 = |s: u64| [lat(s), lat(s + 1), lat(s + 2)];
    match i % 6 {
        0 => {
            let p = |s: u64| {
                [
                    rand_f64(r, s, i, -4, 4),
                    rand_f64(r, s + 1, i, -4, 4),
                    rand_f64(r, s + 2, i, -4, 4),
                ]
            };
            (p(1), p(4), p(7), p(10))
        }
        1 => {
            let (a, b, c) = (l3(1), l3(4), l3(7));
            let (u, v) = (lat(20), lat(21));
            (
                a,
                b,
                c,
                [0, 1, 2].map(|k| a[k] + u * (b[k] - a[k]) + v * (c[k] - a[k])),
            )
        }
        2 => (l3(1), l3(4), l3(7), {
            let mut d = l3(10);
            d[2] += TWO_M60;
            d
        }),
        3 => {
            // The plane z = x with arbitrary reals: exactly coplanar, inexact differences.
            let d = |s: u64| {
                let x = rand_f64(r, s, i, -3, 3);
                [x, rand_f64(r, s + 1, i, -3, 3), x]
            };
            (d(1), d(3), d(5), d(7))
        }
        4 => {
            let (a, b, c, d) = near_plane(r, i);
            (a, b, c, d)
        }
        _ => (l3(1), l3(4), l3(7), {
            let mut d = l3(10);
            d[0] += TWO_M40;
            d
        }),
    }
}

#[test]
fn adaptive_stages_agree_with_the_exact_stage_on_degenerate_lattices() {
    let r = rng();
    for i in 0..60_000_u64 {
        let (a, b, c) = case2(&r, i);
        let (s, _) = adaptive::orient2d(a, b, c);
        assert_eq!(s, orient2d_exact(a, b, c), "{a:?} {b:?} {c:?}");
        if i % 50 == 0 {
            assert_eq!(s, oracle_orient2d(a, b, c));
        }
        let (a, b, c, d) = case3(&r, i);
        let (s, _) = adaptive::orient3d(a, b, c, d);
        assert_eq!(s, orient3d_exact(a, b, c, d), "{a:?} {b:?} {c:?} {d:?}");
        if i % 50 == 0 {
            assert_eq!(s, oracle_orient3d(a, b, c, d));
        }
    }
    // The public predicates agree too (filter first, then the adaptive stages).
    for i in 0..20_000_u64 {
        let (a, b, c) = case2(&r, i + 7);
        assert_eq!(orient2d(a, b, c), orient2d_exact(a, b, c));
        let (a, b, c, d) = case3(&r, i + 7);
        assert_eq!(orient3d(a, b, c, d), orient3d_exact(a, b, c, d));
    }
}

/// `x` moved by `m` units in the last place (any sign).
fn ulps(x: f64, m: i64) -> f64 {
    f64::from_bits(
        x.to_bits()
            .wrapping_add_signed(if x < 0.0 { -m } else { m }),
    )
}

#[test]
fn adaptive_stage_c_never_accepts_a_wrong_sign_when_the_determinant_is_at_tail_scale() {
    // Exactly degenerate inputs on the diagonal with one coordinate moved by a few units in the
    // last place at a scale where the determinant is of the order of the rounding of the
    // differences squared: the tail correction of stage C estimates a value of the size of its
    // own error there, so a bound that is too small makes it accept a wrong sign.
    let r = rng();
    let mut by_stage = [0_u32; 4];
    for i in 0..400_000_u64 {
        let d = |s: u64| rand_f64(&r, s, i, -2, 1);
        let k = i32::try_from(r.u32(9, i) % 30).unwrap_or(0) + 30;
        let z = rand_f64(&r, 10, i, -k, -k);
        let m = i64::from(r.u32(11, i) % 17) - 8;
        let (a, b, c) = ([d(1); 2], [d(2); 2], [z, ulps(z, m)]);
        let (s, st) = adaptive::orient2d(a, b, c);
        by_stage[st as usize] += 1;
        assert_eq!(s, orient2d_exact(a, b, c), "{a:?} {b:?} {c:?}");
        let pl = |x: f64, y: f64| [x, y, x];
        let (a3, b3, c3) = (pl(d(3), d(4)), pl(d(5), d(6)), pl(d(7), d(8)));
        let d3 = [z, d(12), ulps(z, m)];
        let (s, st) = adaptive::orient3d(a3, b3, c3, d3);
        by_stage[st as usize] += 1;
        assert_eq!(
            s,
            orient3d_exact(a3, b3, c3, d3),
            "{a3:?} {b3:?} {c3:?} {d3:?}"
        );
    }
    assert!(by_stage[Stage::C as usize] > 0, "{by_stage:?}");
}

/// How many cases of the family leave at each stage `[B, BExact, C, D]`.
fn stage_counts2() -> [u32; 4] {
    let r = rng();
    let mut n = [0_u32; 4];
    for i in 0..60_000_u64 {
        let (a, b, c) = case2(&r, i);
        // Only cases the filter cannot decide reach the adaptive stages in practice.
        if orient2d_fast(a, b, c).is_none() {
            n[adaptive::orient2d(a, b, c).1 as usize] += 1;
        }
    }
    n
}

fn stage_counts3() -> [u32; 4] {
    let r = rng();
    let mut n = [0_u32; 4];
    for i in 0..60_000_u64 {
        let (a, b, c, d) = case3(&r, i);
        if orient3d_fast(a, b, c, d).is_none() {
            n[adaptive::orient3d(a, b, c, d).1 as usize] += 1;
        }
    }
    n
}

#[test]
fn every_early_exit_of_the_adaptive_orient2d_is_taken_and_correct() {
    let n = stage_counts2();
    assert!(n.iter().all(|&k| k > 0), "stage counts {n:?}");
    // Hand-built representatives, one per exit.
    // BExact: collinear lattice points, every difference exact.
    let (s, st) = adaptive::orient2d([0.0, 0.0], [2.0, 2.0], [5.0, 5.0]);
    assert_eq!((s, st), (Sign::Zero, Stage::BExact));
    // B: a lattice point off the line by a visible amount that the cheap filter would also
    // accept, evaluated by the adaptive code directly.
    let (s, st) = adaptive::orient2d([0.0, 0.0], [1.0, 0.0], [0.0, 1.0]);
    assert_eq!((s, st), (Sign::Pos, Stage::B));
    // D: exactly collinear on `y = x` with inexact differences.
    let (s, st) = adaptive::orient2d([0.1, 0.1], [0.3, 0.3], [0.7, 0.7]);
    assert_eq!((s, st), (Sign::Zero, Stage::D));
}

#[test]
fn every_early_exit_of_the_adaptive_orient3d_is_taken_and_correct() {
    let n = stage_counts3();
    assert!(n.iter().all(|&k| k > 0), "stage counts {n:?}");
    let o = [0.0; 3];
    let (s, st) = adaptive::orient3d(o, [1.0, 0.0, 1.0], [0.0, 1.0, 0.0], [1.0, 1.0, 1.0]);
    assert_eq!((s, st), (Sign::Zero, Stage::BExact));
    let (s, st) = adaptive::orient3d(o, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
    assert_eq!((s, st), (Sign::Neg, Stage::B));
    let (s, st) = adaptive::orient3d(
        [0.1, 0.2, 0.1],
        [0.3, 0.1, 0.3],
        [0.7, 0.5, 0.7],
        [0.9, 0.4, 0.9],
    );
    assert_eq!((s, st), (Sign::Zero, Stage::D));
}

#[test]
fn adaptive_stage_counts_are_pinned() {
    // Pinned for the generator above; a changed error bound or stage condition moves them.
    assert_eq!(
        stage_counts2(),
        [2359, 9547, 812, 8678],
        "orient2d [B, BExact, C, D]"
    );
    assert_eq!(
        stage_counts3(),
        [871, 9669, 1192, 9971],
        "orient3d [B, BExact, C, D]"
    );
}

// ---------------------------------------------------------------------------------------------
// Stack expansion
// ---------------------------------------------------------------------------------------------

fn bg(x: f64) -> Big {
    Big::scaled(x)
}

fn value_vec(x: &Expansion) -> Big {
    x.components()
        .iter()
        .fold(Big::zero(), |t, &c| t.add(&bg(c)))
}

fn value_fx<const N: usize>(x: &Fx<N>) -> Big {
    x.components()
        .iter()
        .fold(Big::zero(), |t, &c| t.add(&bg(c)))
}

#[test]
fn stack_expansion_equals_vec_expansion_on_random_inputs() {
    let r = rng();
    for i in 0..3000_u64 {
        let v: Vec<f64> = (0..8).map(|k| rand_f64(&r, 300 + k, i, -40, 40)).collect();
        let (xv, yv) = (Expansion::diff(v[0], v[1]), Expansion::product(v[2], v[3]));
        let (xf, yf) = (Fx::<2>::diff(v[0], v[1]), Fx::<2>::product(v[2], v[3]));
        assert_eq!(value_fx(&xf), value_vec(&xv));
        assert_eq!(value_fx(&yf), value_vec(&yv));
        let sv = xv.add(&yv);
        let sf: Fx<4> = xf.add(&yf).expect("2 + 2 fits in 4");
        assert_eq!(value_fx(&sf), value_vec(&sv));
        let tv = sv.scale(v[4]);
        let tf: Fx<8> = sf.scale(v[4]).expect("4 * 2 fits in 8");
        assert_eq!(value_fx(&tf), value_vec(&tv));
        let uv = tv.sub(&sv);
        let uf: Fx<12> = tf.sub(&sf).expect("8 + 4 fits in 12");
        assert_eq!(value_fx(&uf), value_vec(&uv));
        assert_eq!(uf.sign(), uv.sign());
        assert_eq!(tf.neg().sign().map(|s| -s), tf.sign());
        // The sum of an expansion and its negation is zero.
        let z: Fx<16> = tf.add(&tf.neg()).expect("fits");
        assert_eq!(z.sign(), Some(0));
        assert!(z.components().is_empty());
    }
    // A result that does not fit is reported, never truncated.
    let x = Fx::<2>::diff(1.0, TWO_M60);
    let y = Fx::<2>::diff(3.0, TWO_M70);
    assert_eq!(x.components().len(), 2);
    assert!(x.add::<2, 1>(&y).is_none());
    assert!(x.scale::<1>(3.0).is_none());
}
