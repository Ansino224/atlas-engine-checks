//! Cost of `f32` versus `f64` in an integration loop over contiguous data.

use divan::black_box;

const N: usize = 1 << 20;

fn main() {
    divan::main();
}

#[divan::bench]
fn integrate_f32(bencher: divan::Bencher<'_, '_>) {
    bencher
        .with_inputs(|| (vec![0.0_f32; N], vec![1.0_f32; N]))
        .bench_local_refs(|(pos, vel)| {
            for (p, v) in pos.iter_mut().zip(vel.iter()) {
                *p += *v * 0.015_625;
            }
            black_box(&pos);
        });
}

#[divan::bench]
fn integrate_f64(bencher: divan::Bencher<'_, '_>) {
    bencher
        .with_inputs(|| (vec![0.0_f64; N], vec![1.0_f64; N]))
        .bench_local_refs(|(pos, vel)| {
            for (p, v) in pos.iter_mut().zip(vel.iter()) {
                *p += *v * 0.015_625;
            }
            black_box(&pos);
        });
}
