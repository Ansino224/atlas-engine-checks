//! Adversarial and fuzz-lite tests of the robust predicates: inputs built to sit within a few
//! units in the last place of degeneracy, where the naive determinant returns the wrong sign
//! and the exact answer is known by construction or from the oracle.

#![expect(
    clippy::cast_possible_wrap,
    reason = "Test code: bit patterns of doubles are moved by a few units in the last place"
)]

use super::tests::{oracle_incircle, oracle_insphere, oracle_orient2d, oracle_orient3d};
use super::{incircle, insphere, orient2d, orient3d, Sign, P2, P3};
use crate::oracle::rand_f64;
use crate::CounterRng;

/// `2^-53`: the spacing of doubles in `[0.5, 1)`.
const U: f64 = f64::EPSILON * 0.5; // fixed: spacing of doubles in [0.5, 1)

fn naive_orient2d(a: P2, b: P2, c: P2) -> Sign {
    Sign::of((a[0] - c[0]) * (b[1] - c[1]) - (a[1] - c[1]) * (b[0] - c[0]))
}

/// Shewchuk's grid: points `(0.5 + i u, 0.5 + j u)` against the line through `(12, 12)` and
/// `(24, 24)`. The exact answer is the sign of `j - i` (with the orientation of the line).
#[test]
fn orient2d_on_the_grid_of_neighbouring_doubles() {
    let (b, c) = ([12.0, 12.0], [24.0, 24.0]);
    let mut naive_wrong = 0;
    let mut zeros = 0;
    for j in 0..64_u32 {
        for i in 0..64_u32 {
            let a = [0.5 + f64::from(i) * U, 0.5 + f64::from(j) * U];
            let got = orient2d(a, b, c);
            assert_eq!(got, oracle_orient2d(a, b, c), "i={i} j={j}");
            // The line y = x: a is on it exactly when i == j; the sign follows j - i.
            let expected = match i.cmp(&j) {
                std::cmp::Ordering::Equal => Sign::Zero,
                // det = 12 (ay - ax): positive when a is above the line y = x (j > i).
                std::cmp::Ordering::Less => Sign::Pos,
                std::cmp::Ordering::Greater => Sign::Neg,
            };
            assert_eq!(got, expected, "i={i} j={j}");
            zeros += usize::from(got == Sign::Zero);
            naive_wrong += usize::from(naive_orient2d(a, b, c) != got);
        }
    }
    assert_eq!(zeros, 64);
    assert!(
        naive_wrong > 100,
        "the naive test should fail here ({naive_wrong})"
    );
}

#[test]
fn orient3d_near_a_tilted_plane() {
    // Plane z = x + y through three points; the offset of p from it is (k - i - j) u exactly.
    let q = ([12.0, 0.0, 12.0], [0.0, 12.0, 12.0], [24.0, 24.0, 48.0]);
    let above = orient3d(q.0, q.1, q.2, [0.0, 0.0, 1.0]);
    assert_ne!(above, Sign::Zero);
    let mut zeros = 0;
    for k in 0..6_i32 {
        for j in 0..12_u32 {
            for i in 0..12_u32 {
                let p = [
                    0.5 + f64::from(i) * U,
                    0.5 + f64::from(j) * U,
                    1.0 + f64::from(k - 3) * 2.0 * U,
                ];
                // z - x - y = (2 (k - 3) u) - (i + j) u ... in units of u:
                let dev = 2 * (k - 3) - i32::try_from(i + j).unwrap_or(0);
                let want = match dev.cmp(&0) {
                    std::cmp::Ordering::Equal => Sign::Zero,
                    std::cmp::Ordering::Greater => above,
                    std::cmp::Ordering::Less => -above,
                };
                let got = orient3d(q.0, q.1, q.2, p);
                assert_eq!(got, want, "k={k} i={i} j={j} dev={dev}");
                assert_eq!(got, oracle_orient3d(q.0, q.1, q.2, p));
                zeros += usize::from(got == Sign::Zero);
            }
        }
    }
    assert!(zeros > 0);
}

#[test]
fn incircle_on_cocircular_points_and_their_neighbours() {
    // Radius 5 around the origin: (5,0), (0,5), (-5,0) counter-clockwise; (3,4), (-3,4),
    // (4,-3), (0,-5) are exactly on the circle.
    let (a, b, c) = ([5.0, 0.0], [0.0, 5.0], [-5.0, 0.0]);
    for d in [
        [3.0, 4.0],
        [-3.0, 4.0],
        [4.0, -3.0],
        [0.0, -5.0],
        [-4.0, -3.0],
    ] {
        assert_eq!(incircle(a, b, c, d), Sign::Zero, "{d:?}");
    }
    // The same circle scaled and shifted by exactly representable amounts stays cocircular.
    let (s, t) = (crate::det::powi(2.0, 20), 3.0 * crate::det::powi(2.0, 30));
    let m = |p: P2| [p[0] * s + t, p[1] * s - t];
    assert_eq!(incircle(m(a), m(b), m(c), m([3.0, 4.0])), Sign::Zero);
    // Neighbours in the last place, on the plain circle and on the scaled and shifted one
    // (where the perturbation may round away, so only the oracle decides).
    for dx in -3..=3_i64 {
        for dy in -3..=3_i64 {
            let d = [
                f64::from_bits((3.0_f64.to_bits() as i64 + dx) as u64),
                f64::from_bits((4.0_f64.to_bits() as i64 + dy) as u64),
            ];
            let plain = incircle(a, b, c, d);
            assert_eq!(plain, oracle_incircle(a, b, c, d), "{dx} {dy}");
            // Moving (3, 4) outward (larger x and y) leaves the circle: Neg; inward: Pos.
            if dx > 0 && dy >= 0 || dx >= 0 && dy > 0 {
                assert_eq!(plain, Sign::Neg, "{dx} {dy}");
            }
            if dx < 0 && dy <= 0 || dx <= 0 && dy < 0 {
                assert_eq!(plain, Sign::Pos, "{dx} {dy}");
            }
            let (ma, mb, mc, md) = (m(a), m(b), m(c), m(d));
            let got = incircle(ma, mb, mc, md);
            assert_eq!(got, oracle_incircle(ma, mb, mc, md), "{dx} {dy}");
        }
    }
}

#[test]
fn insphere_on_cospherical_points_and_their_neighbours() {
    let ex = [1.0, 0.0, 0.0];
    let ey = [0.0, 1.0, 0.0];
    let ez = [0.0, 0.0, 1.0];
    let neg = |p: P3| [-p[0], -p[1], -p[2]];
    // Choose a positively oriented tetrahedron among the six points.
    let (a, b, c, d) = if orient3d(ex, ey, ez, neg(ex)) == Sign::Pos {
        (ex, ey, ez, neg(ex))
    } else {
        (ey, ex, ez, neg(ex))
    };
    assert_eq!(orient3d(a, b, c, d), Sign::Pos);
    for e in [neg(ey), neg(ez)] {
        assert_eq!(insphere(a, b, c, d, e), Sign::Zero, "{e:?}");
    }
    // Neighbours of (0, -1, 0) in the last place of the other coordinates.
    for dx in -2..=2_i64 {
        for dz in -2..=2_i64 {
            let e = [
                f64::from_bits((crate::det::powi(2.0, -60).to_bits() as i64 + dx) as u64),
                -1.0,
                f64::from_bits((crate::det::powi(2.0, -60).to_bits() as i64 + dz) as u64),
            ];
            assert_eq!(
                insphere(a, b, c, d, e),
                oracle_insphere(a, b, c, d, e),
                "{dx} {dz}"
            );
        }
    }
    // Moving a point straight along the radius leaves or enters the sphere.
    assert_eq!(
        insphere(a, b, c, d, [0.0, -1.0 - 4.0 * f64::EPSILON, 0.0]),
        Sign::Neg
    );
    assert_eq!(
        insphere(a, b, c, d, [0.0, -1.0 + f64::EPSILON, 0.0]),
        Sign::Pos
    );
}

#[test]
fn coincident_points_are_degenerate() {
    let p: P2 = [0.1, 0.7];
    let q: P2 = [3.3, -1.2];
    assert_eq!(orient2d(p, p, q), Sign::Zero);
    assert_eq!(orient2d(p, q, q), Sign::Zero);
    assert_eq!(incircle(p, p, q, [9.0, 9.0]), Sign::Zero);
    assert_eq!(
        incircle(p, q, [5.0, 5.0], p),
        Sign::Zero,
        "d equal to a vertex lies on the circle"
    );
    let u: P3 = [0.1, 0.2, 0.3];
    let v: P3 = [1.5, -2.5, 3.5];
    assert_eq!(orient3d(u, u, v, [7.0, 8.0, 9.0]), Sign::Zero);
    assert_eq!(orient3d(u, v, [4.0, 4.0, 4.0], u), Sign::Zero);
    assert_eq!(
        insphere(u, v, [4.0, 4.0, 4.0], [0.0, 1.0, 5.0], u),
        Sign::Zero
    );
}

#[test]
fn large_offsets_with_tiny_features() {
    // Near-collinear points far from the origin: the differences are exact but small.
    let r = CounterRng::new(0xfe55);
    let base = 1.0e6;
    for i in 0..300_u64 {
        let step = rand_f64(&r, 1, i, -10, 0);
        let a = [base, base];
        let b = [base + step, base + 2.0 * step];
        let t = rand_f64(&r, 2, i, -3, 3).abs().min(8.0);
        let mut c = [base + t * step, base + 2.0 * t * step];
        // Move c by up to 2 ulps off the line.
        c[1] = f64::from_bits(c[1].to_bits() + r.u64(3, i) % 5 - 2);
        assert_eq!(orient2d(a, b, c), oracle_orient2d(a, b, c), "{i}");
    }
}

#[test]
fn fuzz_lite_mixed_degenerate_inputs_never_panic_and_match_the_oracle() {
    let r = CounterRng::new(0xf022);
    let mut zero_results = 0;
    for i in 0..1500_u64 {
        // Build points from a small lattice, scaled by a power of two and shifted, so many
        // configurations are exactly degenerate; every fifth coordinate is perturbed by ulps.
        let scale = crate::det::powi(2.0, (r.u32(1, i) % 80) as i32 - 40);
        let shift = f64::from(r.u32(2, i) % 64) * scale;
        let coord = |s: u64, k: u64| -> f64 {
            let v = f64::from(r.u32(10 + s, i * 8 + k) % 9) - 4.0;
            let mut x = v * scale + shift;
            if x != 0.0 && r.u32(30 + s, i * 8 + k).is_multiple_of(5) {
                x = f64::from_bits(x.to_bits() + r.u64(40 + s, i * 8 + k) % 3);
            }
            x
        };
        let p2 = |s: u64| [coord(s, 0), coord(s + 1, 1)];
        let p3 = |s: u64| [coord(s, 0), coord(s + 1, 1), coord(s + 2, 2)];
        let (a, b, c, d) = (p2(0), p2(4), p2(8), p2(12));
        let (o2, ic) = (orient2d(a, b, c), incircle(a, b, c, d));
        assert_eq!(
            o2,
            oracle_orient2d(a, b, c),
            "{a:?} {b:?} {c:?} fast {:?} exact {:?}",
            super::orient2d_fast(a, b, c),
            super::orient2d_exact(a, b, c)
        );
        assert_eq!(ic, oracle_incircle(a, b, c, d));
        let (a3, b3, c3, d3) = (p3(0), p3(5), p3(10), p3(15));
        let o3 = orient3d(a3, b3, c3, d3);
        assert_eq!(o3, oracle_orient3d(a3, b3, c3, d3));
        if i % 6 == 0 {
            let e3 = p3(20);
            assert_eq!(
                insphere(a3, b3, c3, d3, e3),
                oracle_insphere(a3, b3, c3, d3, e3)
            );
        }
        zero_results += usize::from(o2 == Sign::Zero) + usize::from(o3 == Sign::Zero);
    }
    assert!(
        zero_results > 50,
        "the generator should hit many exact degeneracies ({zero_results})"
    );
}
