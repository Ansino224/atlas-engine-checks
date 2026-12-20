//! Kernel benchmarks behind the math performance design
//! (docs/design/foundations/math-performance.md).
//!
//! Compare array-of-structures `glam` code with structure-of-arrays kernels in `f64` and
//! `f32`, and the byte-wise state hash with a four-lane word hash. Run with
//! `cargo bench -p atlas-math --bench kernels`, and again with
//! `RUSTFLAGS="-C target-cpu=native"` to see the effect of the CPU tier.

use glam::{DMat4, DVec3, Mat4, Vec3};
use std::hint::black_box;

fn main() {
    divan::main();
}

const SIZES: [usize; 2] = [4096, 1 << 20];

fn pts_aos(n: usize) -> Vec<DVec3> {
    (0..n)
        .map(|i| DVec3::new(i as f64 * 0.001, (i % 97) as f64, (i % 13) as f64 - 6.0))
        .collect()
}
struct Soa {
    x: Vec<f64>,
    y: Vec<f64>,
    z: Vec<f64>,
}
fn pts_soa(n: usize) -> Soa {
    Soa {
        x: (0..n).map(|i| i as f64 * 0.001).collect(),
        y: (0..n).map(|i| (i % 97) as f64).collect(),
        z: (0..n).map(|i| (i % 13) as f64 - 6.0).collect(),
    }
}
struct Soa32 {
    x: Vec<f32>,
    y: Vec<f32>,
    z: Vec<f32>,
}
fn pts_soa32(n: usize) -> Soa32 {
    Soa32 {
        x: (0..n).map(|i| i as f32 * 0.001).collect(),
        y: (0..n).map(|i| (i % 97) as f32).collect(),
        z: (0..n).map(|i| (i % 13) as f32 - 6.0).collect(),
    }
}

// ---- A: transform points by an affine matrix ----
#[divan::bench(args = SIZES)]
fn transform_aos_f64_glam(bencher: divan::Bencher<'_, '_>, n: usize) {
    let p = pts_aos(n);
    let m = DMat4::from_rotation_translation(
        glam::DQuat::from_rotation_y(0.7),
        DVec3::new(1.0, 2.0, 3.0),
    );
    let mut out = vec![DVec3::ZERO; n];
    bencher
        .counter(divan::counter::ItemsCount::new(n))
        .bench_local(|| {
            for (o, v) in out.iter_mut().zip(&p) {
                *o = m.transform_point3(*v);
            }
            black_box(&mut out);
        });
}
#[divan::bench(args = SIZES)]
fn transform_soa_f64(bencher: divan::Bencher<'_, '_>, n: usize) {
    let p = pts_soa(n);
    let m = DMat4::from_rotation_translation(
        glam::DQuat::from_rotation_y(0.7),
        DVec3::new(1.0, 2.0, 3.0),
    )
    .to_cols_array_2d();
    let (mut ox, mut oy, mut oz) = (vec![0.0f64; n], vec![0.0f64; n], vec![0.0f64; n]);
    bencher
        .counter(divan::counter::ItemsCount::new(n))
        .bench_local(|| {
            for (((((a, b), c), x), y), z) in ox
                .iter_mut()
                .zip(oy.iter_mut())
                .zip(oz.iter_mut())
                .zip(p.x.iter())
                .zip(p.y.iter())
                .zip(p.z.iter())
            {
                *a = ((m[0][0] * *x + m[1][0] * *y) + m[2][0] * *z) + m[3][0];
                *b = ((m[0][1] * *x + m[1][1] * *y) + m[2][1] * *z) + m[3][1];
                *c = ((m[0][2] * *x + m[1][2] * *y) + m[2][2] * *z) + m[3][2];
            }
            black_box((&mut ox, &mut oy, &mut oz));
        });
}
#[divan::bench(args = SIZES)]
fn transform_aos_f32_glam(bencher: divan::Bencher<'_, '_>, n: usize) {
    let p: Vec<Vec3> = (0..n)
        .map(|i| Vec3::new(i as f32 * 0.001, (i % 97) as f32, (i % 13) as f32 - 6.0))
        .collect();
    let m =
        Mat4::from_rotation_translation(glam::Quat::from_rotation_y(0.7), Vec3::new(1.0, 2.0, 3.0));
    let mut out = vec![Vec3::ZERO; n];
    bencher
        .counter(divan::counter::ItemsCount::new(n))
        .bench_local(|| {
            for (o, v) in out.iter_mut().zip(&p) {
                *o = m.transform_point3(*v);
            }
            black_box(&mut out);
        });
}
#[divan::bench(args = SIZES)]
fn transform_soa_f32(bencher: divan::Bencher<'_, '_>, n: usize) {
    let p = pts_soa32(n);
    let m =
        Mat4::from_rotation_translation(glam::Quat::from_rotation_y(0.7), Vec3::new(1.0, 2.0, 3.0))
            .to_cols_array_2d();
    let (mut ox, mut oy, mut oz) = (vec![0.0f32; n], vec![0.0f32; n], vec![0.0f32; n]);
    bencher
        .counter(divan::counter::ItemsCount::new(n))
        .bench_local(|| {
            for (((((a, b), c), x), y), z) in ox
                .iter_mut()
                .zip(oy.iter_mut())
                .zip(oz.iter_mut())
                .zip(p.x.iter())
                .zip(p.y.iter())
                .zip(p.z.iter())
            {
                *a = ((m[0][0] * *x + m[1][0] * *y) + m[2][0] * *z) + m[3][0];
                *b = ((m[0][1] * *x + m[1][1] * *y) + m[2][1] * *z) + m[3][1];
                *c = ((m[0][2] * *x + m[1][2] * *y) + m[2][2] * *z) + m[3][2];
            }
            black_box((&mut ox, &mut oy, &mut oz));
        });
}

// ---- B: squared-distance filter ----
#[divan::bench(args = SIZES)]
fn within_aos_f64(bencher: divan::Bencher<'_, '_>, n: usize) {
    let p = pts_aos(n);
    let c = DVec3::new(50.0, 40.0, 0.0);
    bencher
        .counter(divan::counter::ItemsCount::new(n))
        .bench_local(|| {
            let mut count = 0u32;
            for v in &p {
                if v.distance_squared(c) < 900.0 {
                    count += 1;
                }
            }
            black_box(count)
        });
}
#[divan::bench(args = SIZES)]
fn within_soa_f64(bencher: divan::Bencher<'_, '_>, n: usize) {
    let p = pts_soa(n);
    bencher
        .counter(divan::counter::ItemsCount::new(n))
        .bench_local(|| {
            let mut count = 0u32;
            for i in 0..n {
                let (dx, dy, dz) = (p.x[i] - 50.0, p.y[i] - 40.0, p.z[i]);
                count += u32::from((dx * dx + dy * dy) + dz * dz < 900.0);
            }
            black_box(count)
        });
}
#[divan::bench(args = SIZES)]
fn within_soa_f32(bencher: divan::Bencher<'_, '_>, n: usize) {
    let p = pts_soa32(n);
    bencher
        .counter(divan::counter::ItemsCount::new(n))
        .bench_local(|| {
            let mut count = 0u32;
            for i in 0..n {
                let (dx, dy, dz) = (p.x[i] - 50.0, p.y[i] - 40.0, p.z[i]);
                count += u32::from((dx * dx + dy * dy) + dz * dz < 900.0);
            }
            black_box(count)
        });
}

// ---- C: dot product reduction ----
#[divan::bench(args = SIZES)]
fn dot_sum_aos_f64(bencher: divan::Bencher<'_, '_>, n: usize) {
    let p = pts_aos(n);
    bencher
        .counter(divan::counter::ItemsCount::new(n))
        .bench_local(|| {
            let mut s = 0.0f64;
            for v in &p {
                s += v.dot(*v);
            }
            black_box(s)
        });
}
#[divan::bench(args = SIZES)]
fn dot_sum_soa_f64_8lanes(bencher: divan::Bencher<'_, '_>, n: usize) {
    let p = pts_soa(n);
    bencher
        .counter(divan::counter::ItemsCount::new(n))
        .bench_local(|| {
            let mut acc = [0.0f64; 8];
            for ((cx, cy), cz) in
                p.x.chunks_exact(8)
                    .zip(p.y.chunks_exact(8))
                    .zip(p.z.chunks_exact(8))
            {
                for l in 0..8 {
                    acc[l] += (cx[l] * cx[l] + cy[l] * cy[l]) + cz[l] * cz[l];
                }
            }
            let s =
                ((acc[0] + acc[1]) + (acc[2] + acc[3])) + ((acc[4] + acc[5]) + (acc[6] + acc[7]));
            black_box(s)
        });
}

// ---- D: normalisation ----
#[divan::bench(args = SIZES)]
fn normalize_aos_f64(bencher: divan::Bencher<'_, '_>, n: usize) {
    let p = pts_aos(n);
    let mut out = vec![DVec3::ZERO; n];
    bencher
        .counter(divan::counter::ItemsCount::new(n))
        .bench_local(|| {
            for (o, v) in out.iter_mut().zip(&p) {
                *o = v.normalize_or_zero();
            }
            black_box(&mut out);
        });
}
#[divan::bench(args = SIZES)]
fn normalize_soa_f64(bencher: divan::Bencher<'_, '_>, n: usize) {
    let p = pts_soa(n);
    let (mut ox, mut oy, mut oz) = (vec![0.0f64; n], vec![0.0f64; n], vec![0.0f64; n]);
    bencher
        .counter(divan::counter::ItemsCount::new(n))
        .bench_local(|| {
            for i in 0..n {
                let len = ((p.x[i] * p.x[i] + p.y[i] * p.y[i]) + p.z[i] * p.z[i]).sqrt();
                let inv = if len > 0.0 { 1.0 / len } else { 0.0 };
                ox[i] = p.x[i] * inv;
                oy[i] = p.y[i] * inv;
                oz[i] = p.z[i] * inv;
            }
            black_box((&mut ox, &mut oy, &mut oz));
        });
}

// ---- E: hashing 8 MiB of state ----
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}
fn hash_words_4lanes(words: &[u64]) -> u64 {
    const K: [u64; 4] = [
        0x9E37_79B9_7F4A_7C15,
        0xC2B2_AE3D_27D4_EB4F,
        0x1656_67B1_9E37_79F9,
        0x27D4_EB2F_1656_67C5,
    ];
    let mut acc = [1u64, 2, 3, 4];
    let mut chunks = words.chunks_exact(4);
    for c in &mut chunks {
        for l in 0..4 {
            acc[l] = (acc[l] ^ c[l].wrapping_mul(K[l]))
                .rotate_left(29)
                .wrapping_mul(K[(l + 1) & 3]);
        }
    }
    let mut h = acc[0] ^ acc[1].rotate_left(16) ^ acc[2].rotate_left(32) ^ acc[3].rotate_left(48);
    for &w in chunks.remainder() {
        h = (h ^ w).wrapping_mul(K[0]).rotate_left(31);
    }
    h ^ (h >> 32)
}
#[divan::bench]
fn hash_fnv1a64_8mib(bencher: divan::Bencher<'_, '_>) {
    let bytes: Vec<u8> = (0..(8usize << 20)).map(|i| (i * 31) as u8).collect();
    bencher
        .counter(divan::counter::BytesCount::new(bytes.len()))
        .bench_local(|| black_box(fnv1a64(&bytes)));
}
#[divan::bench]
fn hash_4lane_words_8mib(bencher: divan::Bencher<'_, '_>) {
    let words: Vec<u64> = (0..(1usize << 20))
        .map(|i| (i as u64).wrapping_mul(0x9E37_79B9))
        .collect();
    bencher
        .counter(divan::counter::BytesCount::new(words.len() * 8))
        .bench_local(|| black_box(hash_words_4lanes(&words)));
}

#[divan::bench]
fn hash_state_hasher_8mib(bencher: divan::Bencher<'_, '_>) {
    let bytes: Vec<u8> = (0..(8usize << 20)).map(|i| (i * 31) as u8).collect();
    bencher
        .counter(divan::counter::BytesCount::new(bytes.len()))
        .bench_local(|| {
            let mut hasher = atlas_math::StateHasher::new();
            hasher.write(&bytes);
            black_box(hasher.finish())
        });
}

/// The shape replay uses: many small writes (one eight-byte value at a time).
#[divan::bench]
fn hash_state_hasher_small_writes_8mib(bencher: divan::Bencher<'_, '_>) {
    let words: Vec<u64> = (0..(1usize << 20))
        .map(|i| (i as u64).wrapping_mul(0x9E37_79B9))
        .collect();
    bencher
        .counter(divan::counter::BytesCount::new(words.len() * 8))
        .bench_local(|| {
            let mut hasher = atlas_math::StateHasher::new();
            for &word in &words {
                hasher.write_u64(word);
            }
            black_box(hasher.finish())
        });
}

/// The same small writes through byte-wise FNV-1a, for comparison.
#[divan::bench]
fn hash_fnv_small_writes_8mib(bencher: divan::Bencher<'_, '_>) {
    let words: Vec<u64> = (0..(1usize << 20))
        .map(|i| (i as u64).wrapping_mul(0x9E37_79B9))
        .collect();
    bencher
        .counter(divan::counter::BytesCount::new(words.len() * 8))
        .bench_local(|| {
            let mut hasher = atlas_math::Fnv1a64::new();
            for &word in &words {
                hasher.write(&word.to_le_bytes());
            }
            black_box(hasher.finish())
        });
}

/// Arguments of `powf` in its stated range.
fn pow_args() -> Vec<(f64, f64)> {
    let rng = atlas_math::CounterRng::new(0x90f0);
    (0..1024)
        .map(|i| {
            (
                rng.f64(0, i) * 20.0 + 1e-3,
                (rng.f64(1, i) * 2.0 - 1.0) * 10.0,
            )
        })
        .collect()
}

fn bench_pow(bencher: divan::Bencher<'_, '_>, pow: impl Fn(f64, f64) -> f64) {
    let args = pow_args();
    bencher
        .counter(divan::counter::ItemsCount::new(args.len()))
        .bench_local(|| {
            let mut s = 0.0;
            for &(x, y) in black_box(&args) {
                s += pow(x, y);
            }
            black_box(s)
        });
}

#[divan::bench]
fn powf_det(bencher: divan::Bencher<'_, '_>) {
    bench_pow(bencher, atlas_math::det::powf);
}

/// The form `powf` had before its logarithm carried extra precision (TG-14), without the special
/// cases.
#[divan::bench]
fn powf_as_exp_of_ln(bencher: divan::Bencher<'_, '_>) {
    use atlas_math::det::{exp, ln};
    bench_pow(bencher, |x, y| exp(y * ln(x)));
}
