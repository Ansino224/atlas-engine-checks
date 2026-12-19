//! Batch kernels against their scalar references (docs/design/foundations/math-performance.md).
//! Run with `cargo bench -p atlas-math --bench batch`, and again with
//! `RUSTFLAGS="-C target-cpu=native"`.
#![expect(
    clippy::cast_precision_loss,
    reason = "benchmarks and test files are not public API; parameter integers are small"
)]

use atlas_math::batch::{
    dist2_filter, dot_sum, points_in_aabb, reference, transform_points, Affine, SoaVec3,
};
use std::hint::black_box;

fn main() {
    divan::main();
}

const SIZES: [usize; 2] = [4096, 1 << 20];

fn points(n: usize) -> Vec<[f64; 3]> {
    (0..n)
        .map(|i| [i as f64 * 0.001, (i % 97) as f64, (i % 13) as f64 - 6.0])
        .collect()
}

fn points32(n: usize) -> Vec<[f32; 3]> {
    points(n).iter().map(|p| p.map(|v| v as f32)).collect()
}

const M: Affine<f64> = Affine {
    columns: [
        [0.8, 0.1, 0.3],
        [-0.2, 0.9, 0.05],
        [0.4, -0.5, 0.7],
        [1.0, 2.0, 3.0],
    ],
};

#[divan::bench(args = SIZES)]
fn transform_reference_f64(bencher: divan::Bencher<'_, '_>, n: usize) {
    let src = points(n);
    let mut dst = Vec::with_capacity(n);
    bencher.counter(n).bench_local(|| {
        reference::transform_points(&M, black_box(&src), &mut dst);
        black_box(dst.len())
    });
}

#[divan::bench(args = SIZES)]
fn transform_batch_f64(bencher: divan::Bencher<'_, '_>, n: usize) {
    let src = SoaVec3::from_points(&points(n));
    let mut dst = SoaVec3::with_capacity(n);
    bencher.counter(n).bench_local(|| {
        transform_points(&M, black_box(&src), &mut dst);
        black_box(dst.len())
    });
}

#[divan::bench(args = SIZES)]
fn sphere_reference_f64(bencher: divan::Bencher<'_, '_>, n: usize) {
    let src = points(n);
    let mut out = Vec::with_capacity(n);
    bencher.counter(n).bench_local(|| {
        reference::dist2_filter(black_box(&src), [50.0, 10.0, 0.0], 9.0, &mut out);
        black_box(out.len())
    });
}

#[divan::bench(args = SIZES)]
fn sphere_batch_f64(bencher: divan::Bencher<'_, '_>, n: usize) {
    let src = SoaVec3::from_points(&points(n));
    let mut out = Vec::with_capacity(n);
    bencher.counter(n).bench_local(|| {
        dist2_filter(black_box(&src), [50.0, 10.0, 0.0], 9.0, &mut out);
        black_box(out.len())
    });
}

#[divan::bench(args = SIZES)]
fn sphere_batch_f32(bencher: divan::Bencher<'_, '_>, n: usize) {
    let src = SoaVec3::from_points(&points32(n));
    let mut out = Vec::with_capacity(n);
    bencher.counter(n).bench_local(|| {
        dist2_filter(black_box(&src), [50.0, 10.0, 0.0], 9.0, &mut out);
        black_box(out.len())
    });
}

#[divan::bench(args = SIZES)]
fn box_batch_f32(bencher: divan::Bencher<'_, '_>, n: usize) {
    let src = SoaVec3::from_points(&points32(n));
    let mut out = Vec::with_capacity(n);
    bencher.counter(n).bench_local(|| {
        points_in_aabb(
            black_box(&src),
            [20.0, 5.0, -3.0],
            [60.0, 20.0, 3.0],
            &mut out,
        );
        black_box(out.len())
    });
}

#[divan::bench(args = SIZES)]
fn dot_sum_reference_f64(bencher: divan::Bencher<'_, '_>, n: usize) {
    let (a, b) = (points(n), points(n));
    bencher
        .counter(n)
        .bench_local(|| reference::dot_sum(black_box(&a), black_box(&b)));
}

#[divan::bench(args = SIZES)]
fn dot_sum_batch_f64(bencher: divan::Bencher<'_, '_>, n: usize) {
    let (a, b) = (
        SoaVec3::from_points(&points(n)),
        SoaVec3::from_points(&points(n)),
    );
    bencher
        .counter(n)
        .bench_local(|| dot_sum(black_box(&a), black_box(&b)));
}
