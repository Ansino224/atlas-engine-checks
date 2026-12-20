//! Tests that pin the floating filters: for configurations that are exactly degenerate plus a
//! perturbation of a spread of sizes (from nothing to millions of units in the last place), the
//! filter must never decide wrongly, and the number of cases it does decide is fixed. The count
//! depends on every constant and on the shape of every permanent, so a changed error bound
//! (too small: wrong signs; too large: too many fallbacks) changes it.

#![expect(
    clippy::cast_possible_wrap,
    clippy::trivially_copy_pass_by_ref,
    reason = "Test code: bit patterns of doubles are moved by units in the last place"
)]

use super::{
    incircle_exact, incircle_fast, insphere_exact, insphere_fast, orient2d_exact, orient2d_fast,
    orient3d_exact, orient3d_fast, P2, P3,
};
use crate::CounterRng;

const CASES: u64 = 6000; // fixed: sample size of the pinned filter counts

/// Moves `x` by `m` units in the last place (sign from `neg`).
fn nudge(x: f64, m: u64, neg: bool) -> f64 {
    let bits = x.to_bits() as i64;
    let d = m as i64;
    f64::from_bits(if neg { bits - d } else { bits + d } as u64)
}

/// A perturbation size: zero for one case in eight, else a power of two up to `2^40`.
fn size(r: &CounterRng, s: u64, i: u64) -> u64 {
    let k = r.u32(s, i) % 48;
    if k >= 41 {
        0
    } else {
        1 << k
    }
}

fn pick(r: &CounterRng, s: u64, i: u64, n: usize) -> usize {
    (r.u32(s, i) as usize) % n
}

/// Lattice points of the circle `x^2 + y^2 = 25`.
const CIRCLE: [P2; 12] = [
    [5.0, 0.0],
    [-5.0, 0.0],
    [0.0, 5.0],
    [0.0, -5.0],
    [3.0, 4.0],
    [-3.0, 4.0],
    [3.0, -4.0],
    [-3.0, -4.0],
    [4.0, 3.0],
    [-4.0, 3.0],
    [4.0, -3.0],
    [-4.0, -3.0],
];

fn sphere_points() -> Vec<P3> {
    // Lattice points of `x^2 + y^2 + z^2 = 9`.
    let mut v = Vec::new();
    for x in -3..=3_i32 {
        for y in -3..=3_i32 {
            for z in -3..=3_i32 {
                if x * x + y * y + z * z == 9 {
                    v.push([f64::from(x), f64::from(y), f64::from(z)]);
                }
            }
        }
    }
    v
}

/// Counts of decided cases `[orient2d, orient3d, incircle, insphere]` over the generated
/// near-degenerate inputs; panics if a filter ever disagrees with the exact stage.
fn decided_counts() -> [u64; 4] {
    let r = CounterRng::new(0xf17e_a001);
    let sphere = sphere_points();
    let mut counts = [0_u64; 4];
    for i in 0..CASES {
        // orient2d: c on the line through a and b (a + t (b - a), t an integer), then nudged.
        let a: P2 = [
            f64::from(r.u32(1, i) % 9) - 4.0,
            f64::from(r.u32(2, i) % 9) - 4.0,
        ];
        let b: P2 = [
            f64::from(r.u32(3, i) % 9) - 4.0,
            f64::from(r.u32(4, i) % 9) - 4.0,
        ];
        let t = f64::from(r.u32(5, i) % 7) - 3.0;
        let mut c: P2 = [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])];
        let slot = pick(&r, 6, i, 2);
        c[slot] = nudge(c[slot], size(&r, 7, i), r.u32(8, i).is_multiple_of(2));
        let exact = orient2d_exact(a, b, c);
        if let Some(f) = orient2d_fast(a, b, c) {
            assert_eq!(f, exact, "orient2d {a:?} {b:?} {c:?}");
            counts[0] += 1;
        }

        // orient3d: d in the plane of a, b, c (a + s (b - a) + t (c - a)), then nudged.
        let p = |s: u64| -> P3 {
            [
                f64::from(r.u32(s, i) % 9) - 4.0,
                f64::from(r.u32(s + 1, i) % 9) - 4.0,
                f64::from(r.u32(s + 2, i) % 9) - 4.0,
            ]
        };
        let (pa, pb, pc) = (p(10), p(13), p(16));
        let (s1, s2) = (
            f64::from(r.u32(19, i) % 5) - 2.0,
            f64::from(r.u32(20, i) % 5) - 2.0,
        );
        let mut pd: P3 = [0.0; 3];
        for k in 0..3 {
            pd[k] = pa[k] + s1 * (pb[k] - pa[k]) + s2 * (pc[k] - pa[k]);
        }
        let slot = pick(&r, 21, i, 3);
        pd[slot] = nudge(pd[slot], size(&r, 22, i), r.u32(23, i).is_multiple_of(2));
        let exact = orient3d_exact(pa, pb, pc, pd);
        if let Some(f) = orient3d_fast(pa, pb, pc, pd) {
            assert_eq!(f, exact, "orient3d {pa:?} {pb:?} {pc:?} {pd:?}");
            counts[1] += 1;
        }

        // incircle: four lattice points of one circle, one coordinate nudged.
        let q = |s: u64| CIRCLE[pick(&r, s, i, 12)];
        let (ca, cb, cc) = (q(30), q(31), q(32));
        let mut cd = q(33);
        let slot = pick(&r, 34, i, 2);
        cd[slot] = nudge(cd[slot], size(&r, 35, i), r.u32(36, i).is_multiple_of(2));
        let exact = incircle_exact(ca, cb, cc, cd);
        if let Some(f) = incircle_fast(ca, cb, cc, cd) {
            assert_eq!(f, exact, "incircle {ca:?} {cb:?} {cc:?} {cd:?}");
            counts[2] += 1;
        }

        // insphere: five lattice points of one sphere, one coordinate nudged.
        let w = |s: u64| sphere[pick(&r, s, i, sphere.len())];
        let (sa, sb, sc, sd) = (w(40), w(41), w(42), w(43));
        let mut se = w(44);
        let slot = pick(&r, 45, i, 3);
        se[slot] = nudge(se[slot], size(&r, 46, i), r.u32(47, i).is_multiple_of(2));
        let exact = insphere_exact(sa, sb, sc, sd, se);
        if let Some(f) = insphere_fast(sa, sb, sc, sd, se) {
            assert_eq!(f, exact, "insphere {sa:?} {sb:?} {sc:?} {sd:?} {se:?}");
            counts[3] += 1;
        }
    }
    counts
}

/// Decided counts of the correct filters (recorded once; see the module documentation).
const PINNED: [u64; 4] = [4013, 3870, 2933, 2806]; // fixed: regression pin of the filter error bounds; orient2d and orient3d fell from 4101 and 3915 when the 2^-1000 underflow allowance was added: the cases lost nudge a zero coordinate into the subnormal range, where |det| is below the allowance and the exact stage decides

#[test]
fn filters_never_decide_wrongly_and_decide_a_pinned_number_of_near_degenerate_cases() {
    assert_eq!(decided_counts(), PINNED);
}
