//! The batch kernels must give the same bits on every CPU tier (ADR 0025, math performance
//! design section 5). The checksum was produced by the baseline x86-64 build; CI runs this test
//! again with `-C target-cpu=native`. If it fails on one tier only, a kernel started depending
//! on the hardware (a contracted multiply-add, a reduction whose shape follows the vector width).

use atlas_math::batch::{
    aabb_overlap, bounds, dist2_filter, dot_sum, points_in_aabb, transform_points, Affine, SoaVec3,
};

/// Checksum of every kernel below, in `f64` and `f32`.
const GOLDEN: u64 = 0xcd92_ad82_1cf7_90c3;

fn mix(h: u64, bits: u64) -> u64 {
    (h ^ bits)
        .wrapping_mul(0x0000_0100_0000_01b3)
        .rotate_left(23)
}

fn points64(n: usize) -> Vec<[f64; 3]> {
    (0..n)
        .map(|i| {
            [
                i as f64 * 0.001 + 0.1,
                (i % 97) as f64 * 0.37,
                (i % 13) as f64 - 6.1,
            ]
        })
        .collect()
}

fn checksum() -> u64 {
    let n = 100_003;
    let p64 = points64(n);
    let p32: Vec<[f32; 3]> = p64.iter().map(|p| p.map(|v| v as f32)).collect();
    let m64 = Affine {
        columns: [
            [0.8_f64, 0.1, 0.3],
            [-0.2, 0.9, 0.05],
            [0.4, -0.5, 0.7],
            [1.0, 2.0, 3.0],
        ],
    };
    let m32 = Affine {
        columns: m64.columns.map(|c| c.map(|v| v as f32)),
    };
    let mut h = 0_u64;
    let (a64, a32) = (SoaVec3::from_points(&p64), SoaVec3::from_points(&p32));

    let mut moved64 = SoaVec3::new();
    transform_points(&m64, &a64, &mut moved64);
    for p in moved64.iter() {
        for v in p {
            h = mix(h, v.to_bits());
        }
    }
    let mut moved32 = SoaVec3::new();
    transform_points(&m32, &a32, &mut moved32);
    for p in moved32.iter() {
        for v in p {
            h = mix(h, u64::from(v.to_bits()));
        }
    }

    let mut hits = Vec::new();
    dist2_filter(&a64, [50.0, 10.0, 0.0], 900.0, &mut hits);
    h = hits
        .iter()
        .fold(mix(h, hits.len() as u64), |h, i| mix(h, *i as u64));
    dist2_filter(&a32, [50.0, 10.0, 0.0], 900.0, &mut hits);
    h = hits
        .iter()
        .fold(mix(h, hits.len() as u64), |h, i| mix(h, *i as u64));
    points_in_aabb(&a64, [20.0, 5.0, -3.0], [60.0, 20.0, 3.0], &mut hits);
    h = hits
        .iter()
        .fold(mix(h, hits.len() as u64), |h, i| mix(h, *i as u64));
    points_in_aabb(&a32, [20.0, 5.0, -3.0], [60.0, 20.0, 3.0], &mut hits);
    h = hits
        .iter()
        .fold(mix(h, hits.len() as u64), |h, i| mix(h, *i as u64));

    let shifted: Vec<[f64; 3]> = p64
        .iter()
        .map(|p| [p[0] + 1.5, p[1] + 1.5, p[2] + 1.5])
        .collect();
    aabb_overlap(
        &a64,
        &SoaVec3::from_points(&shifted),
        [30.0, 8.0, -1.0],
        [40.0, 12.0, 1.0],
        &mut hits,
    );
    h = hits
        .iter()
        .fold(mix(h, hits.len() as u64), |h, i| mix(h, *i as u64));

    h = mix(h, dot_sum(&a64, &moved64).to_bits());
    h = mix(h, u64::from(dot_sum(&a32, &moved32).to_bits()));
    if let Some((lo, hi)) = bounds(&moved64) {
        for v in lo.into_iter().chain(hi) {
            h = mix(h, v.to_bits());
        }
    }
    if let Some((lo, hi)) = bounds(&moved32) {
        for v in lo.into_iter().chain(hi) {
            h = mix(h, u64::from(v.to_bits()));
        }
    }
    h
}

#[test]
fn batch_kernels_are_bit_identical_on_every_cpu_tier() {
    assert_eq!(checksum(), GOLDEN, "{:#018x}", checksum());
}
