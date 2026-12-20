//! Robust predicates: the filter path against the naive determinant and against the exact
//! stage (docs/design/strategy/algorithm-adoption-plan.md, experiment 5). Names follow the
//! plan: `orient3d_filter_pass`, `orient3d_near_degenerate`. Each benchmark runs 1024 cases per
//! iteration and reports time per case.
//! Run with `cargo bench -p atlas-math --bench robust`.

#![expect(
    clippy::many_single_char_names,
    reason = "Test and benchmark code: short mathematical names, exact float comparisons of exactly computed values, and index loops that mirror the algorithms"
)]

use atlas_math::robust::{
    incircle, incircle_exact, insphere, insphere_exact, orient2d, orient2d_batch, orient2d_exact,
    orient3d, orient3d_batch, orient3d_exact, Sign,
};
use atlas_math::CounterRng;
use divan::counter::ItemsCount;
use std::hint::black_box;

fn main() {
    divan::main();
}

const N: usize = 1024;

fn rng() -> CounterRng {
    CounterRng::new(0xbe9c)
}

type P3 = [f64; 3];

/// Well-conditioned random tetrahedra: the filter decides every one.
fn generic3() -> Vec<[P3; 5]> {
    let r = rng();
    (0..N as u64)
        .map(|i| {
            let mut c = [[0.0; 3]; 5];
            for (k, p) in c.iter_mut().enumerate() {
                for (j, x) in p.iter_mut().enumerate() {
                    *x = r.f64(k as u64 * 3 + j as u64, i) * 2.0 - 1.0;
                }
            }
            c
        })
        .collect()
}

/// Four points exactly coplanar on a lattice, the fifth moved by one ulp: the filter fails and
/// the exact stage decides.
fn near_degenerate3() -> Vec<[P3; 5]> {
    let r = rng();
    (0..N as u64)
        .map(|i| {
            let v = |s: u64| f64::from(r.u32(s, i) % 17) - 8.0;
            let a = [v(0), v(1), 0.0];
            let b = [v(2), v(3), 0.0];
            let c = [v(4), v(5), 0.0];
            let d = [v(6), v(7), 2.0_f64.powi(-60)];
            [a, b, c, d, [v(8), v(9), 0.0]]
        })
        .collect()
}

fn naive_orient3d(p: &[P3; 5]) -> f64 {
    let [a, b, c, d, _] = *p;
    let (adx, ady, adz) = (a[0] - d[0], a[1] - d[1], a[2] - d[2]);
    let (bdx, bdy, bdz) = (b[0] - d[0], b[1] - d[1], b[2] - d[2]);
    let (cdx, cdy, cdz) = (c[0] - d[0], c[1] - d[1], c[2] - d[2]);
    adz * (bdx * cdy - cdx * bdy) + bdz * (cdx * ady - adx * cdy) + cdz * (adx * bdy - bdx * ady)
}

#[divan::bench]
fn orient3d_naive_generic(bencher: divan::Bencher<'_, '_>) {
    let cases = generic3();
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        let mut s = 0.0;
        for c in black_box(&cases) {
            s += naive_orient3d(c);
        }
        black_box(s)
    });
}

#[divan::bench]
fn orient3d_filter_pass(bencher: divan::Bencher<'_, '_>) {
    let cases = generic3();
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        let mut s = 0_i32;
        for [a, b, c, d, _] in black_box(&cases) {
            s += i32::from(orient3d(*a, *b, *c, *d).as_i8());
        }
        black_box(s)
    });
}

#[divan::bench]
fn orient3d_exact_stage_generic(bencher: divan::Bencher<'_, '_>) {
    let cases = generic3();
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        let mut s = 0_i32;
        for [a, b, c, d, _] in black_box(&cases) {
            s += i32::from(orient3d_exact(*a, *b, *c, *d).as_i8());
        }
        black_box(s)
    });
}

#[divan::bench]
fn orient3d_near_degenerate(bencher: divan::Bencher<'_, '_>) {
    let cases = near_degenerate3();
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        let mut s = 0_i32;
        for [a, b, c, d, _] in black_box(&cases) {
            s += i32::from(orient3d(*a, *b, *c, *d).as_i8());
        }
        black_box(s)
    });
}

#[divan::bench]
fn orient2d_naive_generic(bencher: divan::Bencher<'_, '_>) {
    let cases = generic3();
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        let mut s = 0.0;
        for [a, b, c, ..] in black_box(&cases) {
            s += (a[0] - c[0]) * (b[1] - c[1]) - (a[1] - c[1]) * (b[0] - c[0]);
        }
        black_box(s)
    });
}

#[divan::bench]
fn orient2d_filter_pass(bencher: divan::Bencher<'_, '_>) {
    let cases = generic3();
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        let mut s = 0_i32;
        for [a, b, c, ..] in black_box(&cases) {
            s += i32::from(orient2d([a[0], a[1]], [b[0], b[1]], [c[0], c[1]]).as_i8());
        }
        black_box(s)
    });
}

#[divan::bench]
fn orient2d_exact_stage(bencher: divan::Bencher<'_, '_>) {
    let cases = generic3();
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        let mut s = 0_i32;
        for [a, b, c, ..] in black_box(&cases) {
            s += i32::from(orient2d_exact([a[0], a[1]], [b[0], b[1]], [c[0], c[1]]).as_i8());
        }
        black_box(s)
    });
}

#[divan::bench]
fn incircle_filter_pass(bencher: divan::Bencher<'_, '_>) {
    let cases = generic3();
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        let mut s = 0_i32;
        for [a, b, c, d, _] in black_box(&cases) {
            let q = |p: &P3| [p[0], p[1]];
            s += i32::from(incircle(q(a), q(b), q(c), q(d)).as_i8());
        }
        black_box(s)
    });
}

#[divan::bench]
fn incircle_exact_stage(bencher: divan::Bencher<'_, '_>) {
    let cases = generic3();
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        let mut s = 0_i32;
        for [a, b, c, d, _] in black_box(&cases) {
            let q = |p: &P3| [p[0], p[1]];
            s += i32::from(incircle_exact(q(a), q(b), q(c), q(d)).as_i8());
        }
        black_box(s)
    });
}

#[divan::bench]
fn insphere_filter_pass(bencher: divan::Bencher<'_, '_>) {
    let cases = generic3();
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        let mut s = 0_i32;
        for [a, b, c, d, e] in black_box(&cases) {
            s += i32::from(insphere(*a, *b, *c, *d, *e).as_i8());
        }
        black_box(s)
    });
}

#[divan::bench]
fn insphere_exact_stage(bencher: divan::Bencher<'_, '_>) {
    let cases = generic3();
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        let mut s = 0_i32;
        for [a, b, c, d, e] in black_box(&cases) {
            s += i32::from(insphere_exact(*a, *b, *c, *d, *e).as_i8());
        }
        black_box(s)
    });
}

/// Exactly collinear integer points (every difference exact): the filter fails, the exact
/// determinant of the differences decides.
fn lattice2() -> Vec<[P2; 3]> {
    let r = rng();
    (0..N as u64)
        .map(|i| {
            let v = |s: u64| f64::from(r.u32(s, i) % 17) - 8.0;
            let t = v(7);
            let (a, b) = ([v(0), v(1)], [v(2), v(3)]);
            [a, b, [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]]
        })
        .collect()
}

/// Exactly collinear on `y = x` with arbitrary reals: the differences are inexact, so every
/// stage up to the exact one is needed.
fn diagonal2() -> Vec<[P2; 3]> {
    let r = rng();
    (0..N as u64)
        .map(|i| {
            let d = |s: u64| r.f64(s, i) * 2.0 - 1.0;
            [[d(0); 2], [d(1); 2], [d(2); 2]]
        })
        .collect()
}

/// Exactly coplanar integer points.
fn lattice3() -> Vec<[P3; 4]> {
    let r = rng();
    (0..N as u64)
        .map(|i| {
            let v = |s: u64| f64::from(r.u32(s, i) % 9) - 4.0;
            let p = |s: u64| [v(s), v(s + 1), v(s + 2)];
            let (a, b, c) = (p(0), p(3), p(6));
            let (u, w) = (v(20), v(21));
            [
                a,
                b,
                c,
                [0, 1, 2].map(|k| a[k] + u * (b[k] - a[k]) + w * (c[k] - a[k])),
            ]
        })
        .collect()
}

/// Exactly coplanar on `z = x` with arbitrary reals.
fn diagonal3() -> Vec<[P3; 4]> {
    let r = rng();
    (0..N as u64)
        .map(|i| {
            let p = |s: u64| {
                let x = r.f64(s, i) * 2.0 - 1.0;
                [x, r.f64(s + 1, i) * 2.0 - 1.0, x]
            };
            [p(0), p(2), p(4), p(6)]
        })
        .collect()
}

type P2 = [f64; 2];

#[divan::bench]
fn orient2d_degenerate_lattice(bencher: divan::Bencher<'_, '_>) {
    let cases = lattice2();
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        let mut s = 0_i32;
        for [a, b, c] in black_box(&cases) {
            s += i32::from(orient2d(*a, *b, *c).as_i8());
        }
        black_box(s)
    });
}

#[divan::bench]
fn orient2d_degenerate_inexact_differences(bencher: divan::Bencher<'_, '_>) {
    let cases = diagonal2();
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        let mut s = 0_i32;
        for [a, b, c] in black_box(&cases) {
            s += i32::from(orient2d(*a, *b, *c).as_i8());
        }
        black_box(s)
    });
}

#[divan::bench]
fn orient3d_degenerate_lattice(bencher: divan::Bencher<'_, '_>) {
    let cases = lattice3();
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        let mut s = 0_i32;
        for [a, b, c, d] in black_box(&cases) {
            s += i32::from(orient3d(*a, *b, *c, *d).as_i8());
        }
        black_box(s)
    });
}

#[divan::bench]
fn orient3d_degenerate_inexact_differences(bencher: divan::Bencher<'_, '_>) {
    let cases = diagonal3();
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        let mut s = 0_i32;
        for [a, b, c, d] in black_box(&cases) {
            s += i32::from(orient3d(*a, *b, *c, *d).as_i8());
        }
        black_box(s)
    });
}

/// The generic cases as twelve columns, `x`, `y`, `z` of each of the four points.
fn columns() -> [Vec<f64>; 12] {
    let cases = generic3();
    std::array::from_fn(|k| cases.iter().map(|c| c[k / 3][k % 3]).collect())
}

/// The block of the batch predicates.
const LANES: usize = 64;

/// The determinant of every case written to `det`, in pairs, the form of the batch filter.
#[inline]
fn determinants<const C: usize>(
    c: [&[f64; LANES]; C],
    det: &mut [f64; LANES],
    f: impl Fn([f64; C]) -> f64,
) -> f64 {
    let mut least = [f64::INFINITY; 2];
    for (i, out) in det.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        *out = [0, 1].map(|half| {
            let d = f(c.map(|c| c[2 * i + half]));
            let a = d.abs();
            least[half] = if a < least[half] { a } else { least[half] };
            d
        });
    }
    least[0].min(least[1])
}

/// The signs of the determinants without any error bound, through the same steps as the batch
/// predicates: what a caller would write, with exact zeros kept.
fn naive_signs<const C: usize>(
    columns: [&Vec<f64>; C],
    out: &mut Vec<Sign>,
    f: impl Fn([f64; C]) -> f64,
) {
    out.clear();
    out.resize(N, Sign::Zero);
    let blocks = columns.map(|c| c.as_chunks::<LANES>().0);
    let mut det = [0.0; LANES];
    for (i, signs) in out.as_chunks_mut::<LANES>().0.iter_mut().enumerate() {
        if determinants(blocks.map(|c| &c[i]), &mut det, &f) > 0.0 {
            let det = det.as_chunks::<16>().0;
            for (signs, det) in signs.as_chunks_mut::<16>().0.iter_mut().zip(det) {
                *signs = det.map(|d| if d > 0.0 { Sign::Pos } else { Sign::Neg });
            }
        } else {
            *signs = det.map(Sign::of);
        }
    }
}

fn det2([ax, ay, bx, by, cx, cy]: [f64; 6]) -> f64 {
    (ax - cx) * (by - cy) - (ay - cy) * (bx - cx)
}

fn det3([ax, ay, az, bx, by, bz, cx, cy, cz, dx, dy, dz]: [f64; 12]) -> f64 {
    let (ax, ay, az) = (ax - dx, ay - dy, az - dz);
    let (bx, by, bz) = (bx - dx, by - dy, bz - dz);
    let (cx, cy, cz) = (cx - dx, cy - dy, cz - dz);
    az * (bx * cy - cx * by) + bz * (cx * ay - ax * cy) + cz * (ax * by - bx * ay)
}

#[divan::bench]
fn orient2d_batch_naive(bencher: divan::Bencher<'_, '_>) {
    let c = columns();
    let mut out = Vec::new();
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        let c = black_box(&c);
        naive_signs([&c[0], &c[1], &c[3], &c[4], &c[6], &c[7]], &mut out, det2);
        black_box(&mut out);
    });
}

#[divan::bench]
fn orient2d_batch_filter(bencher: divan::Bencher<'_, '_>) {
    let c = columns();
    let mut out = Vec::new();
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        let c = black_box(&c);
        orient2d_batch([&c[0], &c[1]], [&c[3], &c[4]], [&c[6], &c[7]], &mut out);
        black_box(&mut out);
    });
}

#[divan::bench]
fn orient3d_batch_naive(bencher: divan::Bencher<'_, '_>) {
    let c = columns();
    let mut out = Vec::new();
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        naive_signs(black_box(&c).each_ref(), &mut out, det3);
        black_box(&mut out);
    });
}

#[divan::bench]
fn orient3d_batch_filter(bencher: divan::Bencher<'_, '_>) {
    let c = columns();
    let mut out = Vec::new();
    bencher.counter(ItemsCount::new(N)).bench_local(|| {
        let c = black_box(&c);
        orient3d_batch(
            [&c[0], &c[1], &c[2]],
            [&c[3], &c[4], &c[5]],
            [&c[6], &c[7], &c[8]],
            [&c[9], &c[10], &c[11]],
            &mut out,
        );
        black_box(&mut out);
    });
}
