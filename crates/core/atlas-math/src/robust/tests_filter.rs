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

/// `2^e` built from its bits: exact for the normal range, with no platform power function on the
/// deterministic path (ADR 0025, rule R4).
fn pow2(e: i32) -> f64 {
    assert!(
        (-1022..=1023).contains(&e),
        "pow2 is exact only for normal exponents"
    );
    f64::from_bits(u64::from((e + 1023).unsigned_abs()) << 52)
}

use super::{
    filter, incircle_exact, incircle_fast, insphere_exact, insphere_fast, orient2d, orient2d_batch,
    orient2d_exact, orient2d_fast, orient3d, orient3d_batch, orient3d_exact, orient3d_fast, Sign,
    P2, P3,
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

/// Case `i` of the batch tests, as four points (`orient2d` takes the first three without their
/// `z`): random, near-degenerate, exactly degenerate on a lattice, of mixed magnitudes, or with
/// a non-finite coordinate.
fn batch_case(r: &CounterRng, i: u64) -> [P3; 4] {
    let unit = |s: u64| r.f64(s, i) * 2.0 - 1.0;
    let cell = |s: u64| f64::from(r.u32(s, i) % 9) - 4.0;
    let random = |s: u64| [unit(s), unit(s + 1), unit(s + 2)];
    let lattice = |s: u64| [cell(s), cell(s + 1), cell(s + 2)];
    // A point of the line through `a` and `b`, so both predicates are degenerate.
    let on_line = |a: P3, b: P3, t: f64| [0, 1, 2].map(|k| a[k] + t * (b[k] - a[k]));
    match r.u32(60, i) % 16 {
        0..=8 => [random(0), random(3), random(6), random(9)],
        9 | 10 => {
            let (a, b) = (random(0), random(3));
            [a, b, on_line(a, b, unit(6)), random(9)]
        }
        11 | 12 => {
            let (a, b) = (lattice(0), lattice(3));
            [a, b, on_line(a, b, cell(6)), lattice(9)]
        }
        13 => [random(0), random(3), random(6), random(9)].map(|p| p.map(|x| x * 1e30)),
        14 => [random(0), random(3), random(6), random(9)].map(|p| p.map(|x| x * 1e-160)),
        _ => {
            let mut p = [random(0), random(3), random(6), random(9)];
            p[pick(r, 61, i, 4)][pick(r, 62, i, 3)] =
                [f64::NAN, f64::INFINITY, f64::NEG_INFINITY][pick(r, 63, i, 3)];
            p
        }
    }
}

/// Coordinate `axis` of point `point` of every case, as a column.
fn column(cases: &[[P3; 4]], point: usize, axis: usize) -> Vec<f64> {
    cases.iter().map(|c| c[point][axis]).collect()
}

fn batch2(cases: &[[P3; 4]]) -> Vec<Sign> {
    let c: Vec<Vec<f64>> = (0..6).map(|k| column(cases, k / 2, k % 2)).collect();
    // What was in the buffer before is replaced.
    let mut out = vec![Sign::Zero; 3];
    orient2d_batch([&c[0], &c[1]], [&c[2], &c[3]], [&c[4], &c[5]], &mut out);
    out
}

fn batch3(cases: &[[P3; 4]]) -> Vec<Sign> {
    let c: Vec<Vec<f64>> = (0..12).map(|k| column(cases, k / 3, k % 3)).collect();
    let p = |k: usize| -> [&[f64]; 3] { [&c[k], &c[k + 1], &c[k + 2]] };
    let mut out = vec![Sign::Zero; 3];
    orient3d_batch(p(0), p(3), p(6), p(9), &mut out);
    out
}

fn single2([a, b, c, _]: &[P3; 4]) -> Sign {
    orient2d([a[0], a[1]], [b[0], b[1]], [c[0], c[1]])
}

fn single3([a, b, c, d]: &[P3; 4]) -> Sign {
    orient3d(*a, *b, *c, *d)
}

fn naive2([a, b, c, _]: &[P3; 4]) -> f64 {
    (a[0] - c[0]) * (b[1] - c[1]) - (a[1] - c[1]) * (b[0] - c[0])
}

fn naive3([a, b, c, d]: &[P3; 4]) -> f64 {
    let [a, b, c] = [a, b, c].map(|p| [p[0] - d[0], p[1] - d[1], p[2] - d[2]]);
    a[2] * (b[0] * c[1] - c[0] * b[1])
        + b[2] * (c[0] * a[1] - a[0] * c[1])
        + c[2] * (a[0] * b[1] - b[0] * a[1])
}

fn batch_cases(seed: u64, n: u64) -> Vec<[P3; 4]> {
    let r = CounterRng::new(seed);
    (0..n).map(|i| batch_case(&r, i)).collect()
}

#[test]
fn batch_orient2d_equals_single_calls() {
    let cases = batch_cases(0xba7c_0002, 40_000);
    let single: Vec<Sign> = cases.iter().map(single2).collect();
    assert!([Sign::Neg, Sign::Zero, Sign::Pos]
        .iter()
        .all(|s| single.contains(s)));
    assert_eq!(batch2(&cases), single);
}

#[test]
fn batch_orient3d_equals_single_calls() {
    let cases = batch_cases(0xba7c_0003, 40_000);
    let single: Vec<Sign> = cases.iter().map(single3).collect();
    assert!([Sign::Neg, Sign::Zero, Sign::Pos]
        .iter()
        .all(|s| single.contains(s)));
    assert_eq!(batch3(&cases), single);
}

#[test]
fn batch_sends_undecided_cases_to_the_exact_path() {
    // Near-degenerate cases whose naive determinant has the wrong sign, one in every position
    // of a block of ordinary ones.
    let r = CounterRng::new(0xba7c_0004);
    let (mut wrong2, mut wrong3) = (vec![], vec![]);
    for i in 0..200_000 {
        let d = |s: u64| r.f64(s, i) * 2.0 - 1.0;
        let t = d(6) * 4.0;
        let (a, b) = ([d(0), d(1), d(2)], [d(3), d(4), d(5)]);
        let c = [0, 1, 2].map(|k| a[k] + t * (b[k] - a[k]));
        let case = [a, b, c, [d(7), d(8), d(9)]];
        if single2(&case) != Sign::of(naive2(&case)) {
            wrong2.push(case);
        }
        if single3(&case) != Sign::of(naive3(&case)) {
            wrong3.push(case);
        }
    }
    assert!(
        wrong2.len() > 50 && wrong3.len() > 50,
        "{} {}",
        wrong2.len(),
        wrong3.len()
    );
    let mut cases = batch_cases(0xba7c_0005, 50 * 9);
    for (i, (w2, w3)) in wrong2.iter().zip(&wrong3).take(50).enumerate() {
        cases[i * 9] = if i % 2 == 0 { *w2 } else { *w3 };
    }
    let (two, three) = (batch2(&cases), batch3(&cases));
    for (i, case) in cases.iter().enumerate() {
        assert_eq!(
            (two[i], three[i]),
            (single2(case), single3(case)),
            "case {i}"
        );
    }
}

#[test]
fn batch_of_any_length_matches_the_lane_tail() {
    let cases = batch_cases(0xba7c_0006, 200);
    let (two, three): (Vec<Sign>, Vec<Sign>) =
        cases.iter().map(|c| (single2(c), single3(c))).unzip();
    for n in (0..=cases.len()).filter(|n| n % 64 < 4 || n % 64 > 60 || n % 7 == 0) {
        assert_eq!(batch2(&cases[..n]), two[..n], "{n} cases");
        assert_eq!(batch3(&cases[..n]), three[..n], "{n} cases");
    }
    // Columns of different lengths: the shortest one counts, whichever it is.
    let c: Vec<Vec<f64>> = (0..12).map(|k| column(&cases, k / 3, k % 3)).collect();
    for short in 0..12 {
        let at = |k: usize| if k == short { &c[k][..131] } else { &c[k][..] };
        let mut out = vec![];
        orient3d_batch(
            [at(0), at(1), at(2)],
            [at(3), at(4), at(5)],
            [at(6), at(7), at(8)],
            [at(9), at(10), at(11)],
            &mut out,
        );
        assert_eq!(out, three[..131], "column {short}");
        orient2d_batch([at(0), at(1)], [at(3), at(4)], [at(6), at(7)], &mut out);
        let used = [0, 1, 3, 4, 6, 7].contains(&short);
        assert_eq!(out, two[..if used { 131 } else { 200 }], "column {short}");
    }
}

#[test]
fn a_block_of_ordinary_cases_is_proved_by_the_documented_bound() {
    let r = CounterRng::new(0xba7c_0007);
    for block in 0..50_u64 {
        let cases: Vec<[P3; 4]> = (0..64)
            .map(|i| {
                std::array::from_fn(|p| {
                    let at = |k: usize| r.f64((p * 3 + k) as u64, block * 64 + i) * 2.0 - 1.0;
                    // Any size of mesh, from 2^-60 to 2^60.
                    let at = |k: usize| at(k) * pow2((block as i32 * 5) % 121 - 60);
                    [at(0), at(1), at(2)]
                })
            })
            .collect();
        // The halves are summed apart, as the module documents.
        let halves = |magnitude: &dyn Fn(&[P3; 4]) -> f64| {
            let sum = |half: usize| {
                cases
                    .iter()
                    .skip(half)
                    .step_by(2)
                    .map(magnitude)
                    .sum::<f64>()
            };
            sum(0) + sum(1)
        };
        let least = |det: fn(&[P3; 4]) -> f64| {
            cases
                .iter()
                .map(|c| det(c).abs())
                .fold(f64::INFINITY, f64::min)
        };
        let unit = pow2(-53);
        let tiny = pow2(-1000);

        let c: Vec<Vec<f64>> = (0..6).map(|k| column(&cases, k / 2, k % 2)).collect();
        let mut det = [0.0; 64];
        let columns = std::array::from_fn(|k| &c[k].as_chunks::<64>().0[0]);
        let (found, err) = filter::orient2d_block(columns, &mut det);
        assert_eq!(found.to_bits(), least(naive2).to_bits());
        assert_eq!(det.to_vec(), cases.iter().map(naive2).collect::<Vec<_>>());
        let permanent = halves(&|[a, b, c, _]| {
            ((a[0] - c[0]) * (b[1] - c[1])).abs() + ((a[1] - c[1]) * (b[0] - c[0])).abs()
        });
        let bound = (3.0 + 16.0 * unit) * unit * permanent + tiny;
        assert_eq!(err.to_bits(), bound.to_bits());
        assert!(found > err);

        let c: Vec<Vec<f64>> = (0..12).map(|k| column(&cases, k / 3, k % 3)).collect();
        let columns = std::array::from_fn(|k| &c[k].as_chunks::<64>().0[0]);
        let (found, err) = filter::orient3d_block(columns, &mut det);
        assert_eq!(found.to_bits(), least(naive3).to_bits());
        assert_eq!(det.to_vec(), cases.iter().map(naive3).collect::<Vec<_>>());
        let m = halves(&|[a, b, c, d]| {
            let u = |p: &P3, k: usize| (p[k] - d[k]).abs();
            ((u(a, 0) + u(b, 0)) + (u(c, 0) + u(a, 1)))
                + ((u(b, 1) + u(c, 1)) + (u(a, 2) + u(b, 2)))
                + u(c, 2)
        });
        let bound = 8.0 * unit * (m * m * m) + tiny * (1.0 + m);
        assert_eq!(err.to_bits(), bound.to_bits());
        assert!(found > err);
    }
    // At the bottom of the exponent range the allowance is the whole bound.
    let ones = [1e-200; 64];
    let mut det = [0.0; 64];
    let zeros = [0.0; 64];
    let z = &zeros;
    let (least, err) = filter::orient2d_block([&ones, z, z, &ones, z, z], &mut det);
    assert_eq!((least, err), (0.0, pow2(-1000)));
    // With one difference of 2^20 in each case the sum is 2^26, and its cube times the unit
    // is far above the allowance; with one of 2^-400 the allowance is all that is left.
    let one = |v: f64, det: &mut [f64; 64]| {
        let x = [v; 64];
        filter::orient3d_block([&x, z, z, z, z, z, z, z, z, z, z, z], det)
    };
    assert_eq!(one(pow2(20), &mut det), (0.0, pow2(28)));
    assert_eq!(one(pow2(-400), &mut det), (0.0, pow2(-1000)));
    // One case that is not a number, or overflows, leaves its whole block unproved.
    for bad in [f64::NAN, f64::INFINITY, 1e300] {
        for lane in [0, 1, 62, 63] {
            let mut x = [1.0; 64];
            x[lane] = bad;
            let o = &[1.0; 64];
            let (least, err) = filter::orient2d_block([&x, z, z, &x, z, z], &mut det);
            let proved = least > err;
            assert!(!proved, "{bad} in lane {lane}: {least:e} {err:e}");
            let (least, err) =
                filter::orient3d_block([&x, z, z, z, &x, z, z, z, o, z, z, z], &mut det);
            let proved = least > err;
            assert!(!proved, "{bad} in lane {lane}: {least:e} {err:e}");
        }
    }
}
