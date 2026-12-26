//! Tests of `counter`.

use super::{philox4x32_10, CounterRng};

/// Known-answer vectors of Philox4x32-10 from its specification (counter, key, output).
#[test]
fn known_answers_of_the_reference_implementation() {
    assert_eq!(
        philox4x32_10([0, 0, 0, 0], [0, 0]),
        [0x6627_e8d5, 0xe169_c58d, 0xbc57_ac4c, 0x9b00_dbd8]
    );
    assert_eq!(
        philox4x32_10([u32::MAX; 4], [u32::MAX; 2]),
        [0x408f_276d, 0x41c8_3b0e, 0xa20b_c7c6, 0x6d54_51fd]
    );
    assert_eq!(
        philox4x32_10(
            [0x243f_6a88, 0x85a3_08d3, 0x1319_8a2e, 0x0370_7344],
            [0xa409_3822, 0x299f_31d0]
        ),
        [0xd16c_fe09, 0x94fd_cceb, 0x5001_e420, 0x2412_6ea1]
    );
}

#[test]
fn a_value_depends_only_on_seed_stream_and_index_never_on_call_order() {
    let rng = CounterRng::new(42);
    let forward: Vec<u64> = (0..100).map(|i| rng.u64(7, i)).collect();
    let backward: Vec<u64> = (0..100).rev().map(|i| rng.u64(7, i)).collect();
    let mut backward = backward;
    backward.reverse();
    assert_eq!(forward, backward);
    let again = CounterRng::new(42);
    assert_eq!(again.u64(7, 99), forward[99]);
    assert_ne!(
        CounterRng::new(43).u64(7, 0),
        forward[0],
        "the seed matters"
    );
    assert_ne!(rng.u64(8, 0), forward[0], "the stream matters");
}

#[test]
fn no_repeats_across_streams_and_indices() {
    let rng = CounterRng::new(1);
    let mut seen = std::collections::BTreeSet::new();
    for stream in 0..50_u64 {
        for index in 0..200_u64 {
            assert!(
                seen.insert(rng.u64(stream, index)),
                "repeat at {stream},{index}"
            );
        }
    }
}

#[test]
fn floats_stay_in_the_unit_interval() {
    let rng = CounterRng::new(9);
    for i in 0..10_000_u64 {
        let (a, b) = (rng.f64(0, i), rng.f32(1, i));
        assert!((0.0..1.0).contains(&a), "{a}");
        assert!((0.0..1.0).contains(&b), "{b}");
    }
}

#[test]
fn draws_are_uniform() {
    // Chi-square over 64 buckets (63 degrees of freedom; 103 is the 0.1 percent limit).
    let rng = CounterRng::new(2024);
    let n = 200_000_u64;
    let mut buckets = [0_u32; 64];
    for i in 0..n {
        buckets[(rng.f64(3, i) * 64.0) as usize] += 1;
    }
    let expected = n as f64 / 64.0;
    let chi2: f64 = buckets
        .iter()
        .map(|&c| (f64::from(c) - expected).powi(2) / expected)
        .sum();
    assert!(chi2 < 103.0, "chi-square {chi2}");
}

#[test]
fn every_output_bit_is_balanced() {
    let rng = CounterRng::new(5);
    let n = 100_000_u64;
    let mut ones = [0_u32; 64];
    for i in 0..n {
        let v = rng.u64(0, i);
        for (bit, count) in ones.iter_mut().enumerate() {
            *count += ((v >> bit) & 1) as u32;
        }
    }
    for (bit, &count) in ones.iter().enumerate() {
        let p = f64::from(count) / n as f64;
        assert!((p - 0.5).abs() < 0.01, "bit {bit} set with probability {p}");
    }
}

#[test]
fn neighbouring_indices_and_streams_are_uncorrelated() {
    fn correlation(a: &[f64], b: &[f64]) -> f64 {
        let n = a.len() as f64;
        let (ma, mb) = (a.iter().sum::<f64>() / n, b.iter().sum::<f64>() / n);
        let cov: f64 = a.iter().zip(b).map(|(x, y)| (x - ma) * (y - mb)).sum();
        let (va, vb): (f64, f64) = (
            a.iter().map(|x| (x - ma).powi(2)).sum(),
            b.iter().map(|y| (y - mb).powi(2)).sum(),
        );
        cov / (va * vb).sqrt()
    }
    let rng = CounterRng::new(77);
    let n = 100_000_u64;
    let a: Vec<f64> = (0..n).map(|i| rng.f64(0, i)).collect();
    let next: Vec<f64> = (0..n).map(|i| rng.f64(0, i + 1)).collect();
    let other: Vec<f64> = (0..n).map(|i| rng.f64(1, i)).collect();
    assert!(correlation(&a, &next).abs() < 0.01, "adjacent indices");
    assert!(correlation(&a, &other).abs() < 0.01, "adjacent streams");
}

#[test]
fn filling_a_slice_equals_drawing_one_by_one() {
    let rng = CounterRng::new(11);
    // An odd length and a start that is not a multiple of four test the block alignment.
    let mut filled = vec![0_u32; 103];
    rng.fill_u32(5, 7, &mut filled);
    for (offset, value) in filled.iter().enumerate() {
        assert_eq!(*value, rng.u32(5, 7 + offset as u64), "element {offset}");
    }
}
