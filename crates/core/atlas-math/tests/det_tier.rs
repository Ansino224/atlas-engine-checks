//! The deterministic functions must give the same bits on every CPU tier. The checksum was
//! produced by the baseline x86-64 build; CI runs this test again with `-C target-cpu=native`
//! (wider SIMD lanes, newer instruction sets, and the freedom to contract multiply-adds if the
//! code allowed it). If it fails on one tier only, a function started depending on the hardware.

use atlas_math::det::{acos, asin, atan, atan2, cos, exp, ln, powf, powi, sin, sin_cos, tan};
use atlas_math::CounterRng;

/// Checksum of every function but `powf` over a fixed set of inputs.
const GOLDEN: u64 = 0xb9f0_ea9f_329d_130f;
/// Checksum of `powf` alone, so a change of its algorithm shows that nothing else moved.
const POWF_GOLDEN: u64 = 0x9ac9_9a31_2aeb_a50b;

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

#[test]
fn powf_is_the_same_on_every_cpu_tier() {
    let rng = CounterRng::new(0xde7e_0002);
    let mut h = 0_u64;
    for i in 0..50_000_u64 {
        let base = rng.f64(0, i) * 20.0 + 1e-3;
        let unit = rng.f64(1, i) * 2.0 - 1.0;
        for v in [
            powf(base, unit * 10.0),
            powf(base * 1e-300, unit),
            powf(1.0 + unit * 1e-6, unit * 1e8),
            powf(base, unit * 400.0),
            powf(-base, (i % 23) as f64 - 11.0),
        ] {
            h = mix(h, v.to_bits());
        }
    }
    assert_eq!(h, POWF_GOLDEN, "{h:#018x}");
}
