//! Kernel results must be bit-identical on every CPU tier (ADR 0025, math performance design).
//!
//! The checksum below was produced by the baseline x86-64 build and is asserted here. CI runs
//! this same test again with `-C target-cpu=native`: wider SIMD lanes and newer instruction sets
//! must not change a single bit, which holds as long as no fused multiply-add is contracted into
//! the code and reductions have a fixed shape. If this test fails on one tier only, a kernel
//! started depending on the hardware.
// Short names mirror the mathematical notation of the kernels (coordinates, matrix, hash state).
#![expect(
    clippy::many_single_char_names,
    reason = "Short names mirror the mathematical notation of the kernels (coordinates, matrix, hash state)"
)]

use atlas_math::CounterRng;

/// Checksum of the kernels below (see the module documentation for what it guards).
const GOLDEN: u64 = 0x0b24_455e_cbdd_dfca;

fn mix(h: u64, bits: u64) -> u64 {
    (h ^ bits)
        .wrapping_mul(0x0000_0100_0000_01b3)
        .rotate_left(23)
}

fn checksum() -> u64 {
    let n = 100_003_usize;
    let x: Vec<f64> = (0..n).map(|i| i as f64 * 0.001 + 0.1).collect();
    let y: Vec<f64> = (0..n).map(|i| (i % 97) as f64 * 0.37).collect();
    let z: Vec<f64> = (0..n).map(|i| (i % 13) as f64 - 6.1).collect();
    let m = [
        [0.8_f64, 0.1, 0.3],
        [-0.2, 0.9, 0.05],
        [0.4, -0.5, 0.7],
        [1.0, 2.0, 3.0],
    ];
    let mut h = 0_u64;
    // f64 transform with a fixed operation order.
    for ((x, y), z) in x.iter().zip(&y).zip(&z) {
        let a = ((m[0][0] * x + m[1][0] * y) + m[2][0] * z) + m[3][0];
        let b = ((m[0][1] * x + m[1][1] * y) + m[2][1] * z) + m[3][1];
        let c = ((m[0][2] * x + m[1][2] * y) + m[2][2] * z) + m[3][2];
        h = mix(mix(mix(h, a.to_bits()), b.to_bits()), c.to_bits());
    }
    // f32 transform.
    let m32: Vec<[f32; 3]> = m
        .iter()
        .map(|r| [r[0] as f32, r[1] as f32, r[2] as f32])
        .collect();
    for ((x, y), z) in x.iter().zip(&y).zip(&z) {
        let (x, y, z) = (*x as f32, *y as f32, *z as f32);
        let a = ((m32[0][0] * x + m32[1][0] * y) + m32[2][0] * z) + m32[3][0];
        h = mix(h, u64::from(a.to_bits()));
    }
    // Eight-lane reduction with a fixed tree: the shape does not depend on the hardware width.
    let mut acc = [0.0_f64; 8];
    for ((cx, cy), cz) in x
        .chunks_exact(8)
        .zip(y.chunks_exact(8))
        .zip(z.chunks_exact(8))
    {
        for lane in 0..8 {
            acc[lane] += (cx[lane] * cx[lane] + cy[lane] * cy[lane]) + cz[lane] * cz[lane];
        }
    }
    let sum = ((acc[0] + acc[1]) + (acc[2] + acc[3])) + ((acc[4] + acc[5]) + (acc[6] + acc[7]));
    h = mix(h, sum.to_bits());
    // Square root and division are correctly rounded on every target.
    for ((x, y), z) in x.iter().zip(&y).zip(&z) {
        let len = ((x * x + y * y) + z * z).sqrt();
        h = mix(h, (x / len).to_bits());
    }
    h
}

#[test]
fn kernel_results_are_bit_identical_on_every_cpu_tier() {
    assert_eq!(
        checksum(),
        GOLDEN,
        "checksum {:016x}: a kernel result depends on the CPU tier or the operation order changed",
        checksum()
    );
}

/// Checksum of `precise` and `robust` over a fixed set of inputs (error-free transformations,
/// compensated sums, double-double, and the signs of all four predicates through both stages).
const GOLDEN_PRECISE: u64 = 0xc603_b591_f3b9_8105;

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "mirrors the reference-taking helpers of the other tier tests"
)]
fn wide(rng: &CounterRng, stream: u64, i: u64) -> f64 {
    let bits = rng.u64(stream, i);
    let e = i64::from(rng.u32(stream + 100, i) % 60) - 30;
    f64::from_bits((bits & (1 << 63)) | (((1023 + e) as u64) << 52) | (bits & ((1 << 52) - 1)))
}

fn precise_checksum() -> u64 {
    use atlas_math::precise::{
        dot2, neumaier_sum, pairwise_sum, sum2, two_product, two_sum, DoubleDouble,
    };
    use atlas_math::robust::{
        incircle, incircle_exact, insphere, insphere_exact, orient2d, orient2d_exact, orient3d,
        orient3d_exact,
    };
    let rng = CounterRng::new(0x9ec1_5e00);
    let mut h = 0_u64;
    for i in 0..20_000_u64 {
        let (a, b, c) = (wide(&rng, 0, i), wide(&rng, 1, i), wide(&rng, 2, i));
        let (s, e) = two_sum(a, b);
        let (p, q) = two_product(a, c);
        h = mix(
            mix(mix(mix(h, s.to_bits()), e.to_bits()), p.to_bits()),
            q.to_bits(),
        );
        let xs = [a, b, c, -a, wide(&rng, 3, i), 1.0, -c];
        let ys = [b, c, a, b, 0.5, wide(&rng, 4, i), 3.0];
        for v in [
            neumaier_sum(&xs),
            sum2(&xs),
            pairwise_sum(&xs),
            dot2(&xs, &ys),
        ] {
            h = mix(h, v.to_bits());
        }
        let x = DoubleDouble::from_sum(a, b * 1e-17);
        let y = DoubleDouble::from_product(c, 1.0 + 1e-9);
        for v in [x + y, x - y, x * y, x / y, x.abs().sqrt()] {
            h = mix(mix(h, v.hi.to_bits()), v.lo.to_bits());
        }
    }
    // Predicates: a lattice with many exact degeneracies, so both stages run.
    for i in 0..4_000_u64 {
        let g = |s: u64, k: u64| {
            let v = f64::from(rng.u32(10 + s, i * 4 + k) % 7) - 3.0;
            if rng.u32(20 + s, i * 4 + k).is_multiple_of(3) {
                f64::from_bits((v * 0.1).to_bits() + 1)
            } else {
                v
            }
        };
        let p2 = |s: u64| [g(s, 0), g(s + 1, 1)];
        let p3 = |s: u64| [g(s, 0), g(s + 1, 1), g(s + 2, 2)];
        let signs = [
            orient2d(p2(0), p2(2), p2(4)).as_i8(),
            orient2d_exact(p2(0), p2(2), p2(4)).as_i8(),
            incircle(p2(0), p2(2), p2(4), p2(6)).as_i8(),
            incircle_exact(p2(0), p2(2), p2(4), p2(6)).as_i8(),
            orient3d(p3(0), p3(3), p3(6), p3(9)).as_i8(),
            orient3d_exact(p3(0), p3(3), p3(6), p3(9)).as_i8(),
            insphere(p3(0), p3(3), p3(6), p3(9), p3(12)).as_i8(),
            insphere_exact(p3(0), p3(3), p3(6), p3(9), p3(12)).as_i8(),
        ];
        for s in signs {
            h = mix(h, (s + 1) as u64);
        }
    }
    h
}

#[test]
fn precise_and_robust_are_bit_identical_on_every_cpu_tier() {
    assert_eq!(
        precise_checksum(),
        GOLDEN_PRECISE,
        "checksum {:016x}: precise or robust depends on the CPU tier or the operation order changed",
        precise_checksum()
    );
}
