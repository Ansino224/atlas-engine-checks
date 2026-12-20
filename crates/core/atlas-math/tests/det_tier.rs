//! The deterministic functions must give the same bits on every CPU tier. The checksum was
//! produced by the baseline x86-64 build; CI runs this test again with `-C target-cpu=native`
//! (wider SIMD lanes, newer instruction sets, and the freedom to contract multiply-adds if the
//! code allowed it). If it fails on one tier only, a function started depending on the hardware.

use atlas_math::det::{acos, asin, atan, atan2, cos, exp, ln, powf, powi, sin, sin_cos, tan};
use atlas_math::CounterRng;

/// Checksum of every function over a fixed set of inputs.
const GOLDEN: u64 = 0x42ad_9815_9c3d_15d6;

fn mix(h: u64, bits: u64) -> u64 {
    (h ^ bits)
        .wrapping_mul(0x0000_0100_0000_01b3)
        .rotate_left(23)
}

fn checksum() -> u64 {
    let rng = CounterRng::new(0xde7e_0001);
    let mut h = 0_u64;
    for i in 0..50_000_u64 {
        let wide = (rng.f64(0, i) * 2.0 - 1.0) * 2000.0;
        let huge = (rng.f64(1, i) * 2.0 - 1.0) * 1e12;
        let unit = rng.f64(2, i) * 2.0 - 1.0;
        let positive = rng.f64(3, i) * 1000.0 + 1e-6;
        let (s, c) = sin_cos(wide);
        for v in [
            s,
            c,
            sin(huge),
            cos(huge),
            tan(unit * 1.5),
            atan(wide),
            atan2(wide, unit),
            asin(unit),
            acos(unit),
            exp(unit * 700.0),
            exp(wide * 0.01),
            ln(positive),
            ln(unit.abs() + 1e-300),
            powf(positive * 0.01, unit * 5.0),
            powi(unit * 3.0, (i % 17) as i32 - 8),
        ] {
            h = mix(h, v.to_bits());
        }
    }
    h
}

#[test]
fn deterministic_functions_are_bit_identical_on_every_cpu_tier() {
    assert_eq!(checksum(), GOLDEN, "{:#018x}", checksum());
}
