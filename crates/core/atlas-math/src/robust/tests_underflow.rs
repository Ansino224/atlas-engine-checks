//! Underflow of products (limitation L-math-03): coordinates whose products fall below the
//! smallest normal double. The filter must never decide a sign the big-integer oracle
//! contradicts, and inputs whose nonzero coordinates are all small (but whose ratios are
//! moderate) must give the exact answer through the public predicates.

#![expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "Test code: the generator is passed by reference like in the sibling tests"
)]

use super::tests::{oracle_incircle, oracle_insphere, oracle_orient2d, oracle_orient3d};
use super::{
    incircle, incircle_fast, insphere, insphere_fast, orient2d, orient2d_fast, orient3d,
    orient3d_fast, Sign, P2, P3,
};
use crate::oracle::rand_f64;
use crate::CounterRng;

fn rng() -> CounterRng {
    CounterRng::new(0x0dde_ad01)
}

/// `2^-e` for `e` in `0..=1074` (subnormal for `e > 1022`), exactly.
fn pow2m(e: u32) -> f64 {
    if e <= 1022 {
        f64::from_bits(u64::from(1023 - e) << 52)
    } else {
        f64::from_bits(1_u64 << (1074 - e))
    }
}

/// A coordinate with a valid exponent drawn from a tiny range, sometimes from a huge one.
fn coord(r: &CounterRng, s: u64, i: u64, mixed: bool) -> f64 {
    let huge = mixed && r.u32(s + 500, i).is_multiple_of(4);
    if huge {
        rand_f64(r, s, i, 200, 900)
    } else {
        rand_f64(r, s, i, -1022, -480)
    }
}

fn p2(r: &CounterRng, s: u64, i: u64, mixed: bool) -> P2 {
    [coord(r, s, i, mixed), coord(r, s + 1, i, mixed)]
}

fn p3(r: &CounterRng, s: u64, i: u64, mixed: bool) -> P3 {
    [
        coord(r, s, i, mixed),
        coord(r, s + 1, i, mixed),
        coord(r, s + 2, i, mixed),
    ]
}

/// `p` with its coordinates (copies of another point's) moved by up to a few units in the
/// last place, so that the determinant is tiny next to the permanent.
fn nudge<const N: usize>(r: &CounterRng, s: u64, i: u64, p: [f64; N]) -> [f64; N] {
    let mut out = p;
    for (j, x) in out.iter_mut().enumerate() {
        let m = r.u64(s + j as u64, i) % 9;
        let bits = x.to_bits();
        *x = f64::from_bits(if m >= 4 {
            bits + (m - 4)
        } else {
            bits - (4 - m)
        });
    }
    out
}

#[test]
fn the_filter_never_decides_a_sign_the_oracle_contradicts_when_products_underflow() {
    let r = rng();
    let mut decided = 0_u32;
    for i in 0..40_000_u64 {
        let mixed = i % 2 == 0;
        // Near-collinear and near-coplanar families so the determinant is small, plus generic.
        let a = p2(&r, 1, i, mixed);
        let b = p2(&r, 4, i, mixed);
        let c = if i % 3 == 0 {
            p2(&r, 7, i, mixed)
        } else {
            nudge(&r, 20, i, a)
        };
        if let Some(s) = orient2d_fast(a, b, c) {
            decided += 1;
            assert_eq!(s, oracle_orient2d(a, b, c), "orient2d {a:?} {b:?} {c:?}");
        }
        if i % 4 == 0 {
            let (a3, b3, c3) = (
                p3(&r, 30, i, mixed),
                p3(&r, 40, i, mixed),
                p3(&r, 50, i, mixed),
            );
            let d3 = if i % 3 == 0 {
                p3(&r, 60, i, mixed)
            } else {
                nudge(&r, 70, i, a3)
            };
            if let Some(s) = orient3d_fast(a3, b3, c3, d3) {
                decided += 1;
                assert_eq!(
                    s,
                    oracle_orient3d(a3, b3, c3, d3),
                    "orient3d {a3:?} {b3:?} {c3:?} {d3:?}"
                );
            }
        }
        if i % 8 == 0 {
            let (a, b, c) = (
                p2(&r, 80, i, mixed),
                p2(&r, 83, i, mixed),
                p2(&r, 86, i, mixed),
            );
            let d = if i % 3 == 0 {
                p2(&r, 89, i, mixed)
            } else {
                nudge(&r, 92, i, a)
            };
            if let Some(s) = incircle_fast(a, b, c, d) {
                decided += 1;
                assert_eq!(
                    s,
                    oracle_incircle(a, b, c, d),
                    "incircle {a:?} {b:?} {c:?} {d:?}"
                );
            }
        }
        if i % 16 == 0 {
            let q = |s: u64| p3(&r, s, i, mixed);
            let (a, b, c, d) = (q(100), q(104), q(108), q(112));
            let e = if i % 3 == 0 {
                q(116)
            } else {
                nudge(&r, 120, i, a)
            };
            if let Some(s) = insphere_fast(a, b, c, d, e) {
                decided += 1;
                assert_eq!(
                    s,
                    oracle_insphere(a, b, c, d, e),
                    "insphere {a:?} {b:?} {c:?} {d:?} {e:?}"
                );
            }
        }
    }
    // Not vacuous: the filter still decides cases whose products do not underflow.
    assert!(decided > 100, "{decided}");
}

/// A lattice case scaled by `2^-e` (every coordinate exact), against the unscaled oracle: the
/// sign of a determinant does not depend on a common positive scale.
#[test]
fn small_coordinates_with_moderate_ratios_give_the_exact_sign() {
    let r = rng();
    for i in 0..3000_u64 {
        let e = 1000 + r.u32(1, i) % 70; // 2^-1000 ..= 2^-1069
        let unit = pow2m(e);
        let v = |s: u64| f64::from(r.u32(s, i) % 17) - 8.0;
        let t = v(9);
        let a = [v(1), v(2)];
        let b = [v(3), v(4)];
        let mut c = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
        if i % 2 == 0 {
            c[1] += 1.0; // off the line by one unit
        }
        let sc = |p: P2| [p[0] * unit, p[1] * unit];
        assert_eq!(
            orient2d(sc(a), sc(b), sc(c)),
            oracle_orient2d(a, b, c),
            "orient2d i={i} e={e}"
        );
        // Off the lattice by a power of two below the unit.
        let tiny = [c[0] * unit, c[1] * unit + unit * pow2m(30)];
        assert_eq!(
            orient2d(sc(a), sc(b), tiny),
            oracle_orient2d(sc(a), sc(b), tiny)
        );

        let l3 = |s: u64| [v(s), v(s + 1), v(s + 2)];
        let (a3, b3, cc3) = (l3(20), l3(23), l3(26));
        let (u, w) = (v(30), v(31));
        let mut d3 = [0, 1, 2].map(|k| a3[k] + u * (b3[k] - a3[k]) + w * (cc3[k] - a3[k]));
        if i % 2 == 0 {
            d3[2] += 1.0;
        }
        let s3 = |p: P3| [p[0] * unit, p[1] * unit, p[2] * unit];
        assert_eq!(
            orient3d(s3(a3), s3(b3), s3(cc3), s3(d3)),
            oracle_orient3d(a3, b3, cc3, d3),
            "orient3d i={i} e={e}"
        );

        // Cocircular and cospherical points of small integer lattices.
        let circle: [P2; 4] = [[5.0, 0.0], [3.0, 4.0], [-4.0, 3.0], [0.0, -5.0]];
        let mut q = [3.0, 4.0];
        q[0] += f64::from(u32::from(i % 3 == 0));
        let sc4 = |p: P2| sc(p);
        assert_eq!(
            incircle(
                sc4(circle[0]),
                sc4(circle[1]),
                sc4(circle[2]),
                sc4(if i % 3 == 0 { q } else { circle[3] })
            ),
            oracle_incircle(
                circle[0],
                circle[1],
                circle[2],
                if i % 3 == 0 { q } else { circle[3] }
            ),
            "incircle i={i} e={e}"
        );
        let sph: [P3; 5] = [
            [3.0, 0.0, 0.0],
            [0.0, 3.0, 0.0],
            [0.0, 0.0, 3.0],
            [-3.0, 0.0, 0.0],
            [1.0, 2.0, 2.0],
        ];
        let e5 = if i % 3 == 0 { [1.0, 2.0, 3.0] } else { sph[4] };
        assert_eq!(
            insphere(s3(sph[0]), s3(sph[1]), s3(sph[2]), s3(sph[3]), s3(e5)),
            oracle_insphere(sph[0], sph[1], sph[2], sph[3], e5),
            "insphere i={i} e={e}"
        );
    }
}

#[test]
fn a_coordinate_range_that_cannot_underflow_is_still_decided_by_the_filter() {
    // The fix must not make the filter decline ordinary inputs: well-conditioned random
    // points at several scales (down to 2^-300, where products are 2^-600) stay decided.
    let r = rng();
    for (lo, hi) in [(-3, 3), (-100, -50), (-300, -250), (50, 100)] {
        let mut n = [0_u32; 2];
        for i in 0..2000_u64 {
            let q = |s: u64| [rand_f64(&r, s, i, lo, hi), rand_f64(&r, s + 1, i, lo, hi)];
            n[0] += u32::from(orient2d_fast(q(1), q(3), q(5)).is_some());
            let t = |s: u64| {
                [
                    rand_f64(&r, s, i, lo, hi),
                    rand_f64(&r, s + 1, i, lo, hi),
                    rand_f64(&r, s + 2, i, lo, hi),
                ]
            };
            n[1] += u32::from(orient3d_fast(t(1), t(4), t(7), t(10)).is_some());
        }
        assert!(n[0] > 1900 && n[1] > 1900, "range {lo}..{hi}: {n:?}");
    }
    assert_eq!(Sign::of(1.0), Sign::Pos);
}
