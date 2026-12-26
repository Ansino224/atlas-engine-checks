//! Tests of `hash`.

use std::hint::black_box;

use proptest::prelude::*;

use super::{hash_bytes, one_nan_bits, one_nan_bits_f32, StateHasher};

/// Outputs of version 2 of the hash, pinned the day it was introduced: changing any of
/// them changes the version.
const GOLDEN: [(&[u8], u64); 5] = [
    (b"", 0x4dbe_98a4_e004_116a),
    (b"a", 0x3090_c066_b6ca_54b1),
    (b"abc", 0xfdeb_4d31_347a_f618),
    (
        b"The quick brown fox jumps over the lazy dog",
        0x1591_0fa9_b8af_772c,
    ),
    (&[0; 33], 0x6cdf_522f_ada4_f570),
];

#[test]
fn golden_vectors_are_pinned() {
    for (input, expected) in GOLDEN {
        assert_eq!(hash_bytes(input), expected, "input {input:?}");
    }
}

#[test]
fn the_version_is_two() {
    assert_eq!(StateHasher::VERSION, 2);
}

#[test]
fn different_inputs_give_different_hashes() {
    let mut seen = std::collections::BTreeSet::new();
    for n in 0..300_u32 {
        let bytes: Vec<u8> = (0..n).map(|i| (i * 7 + n) as u8).collect();
        assert!(seen.insert(hash_bytes(&bytes)), "collision at length {n}");
    }
    assert_ne!(hash_bytes(b"a"), hash_bytes(b"a\0"), "trailing zeros count");
    assert_ne!(hash_bytes(&[0; 32]), hash_bytes(&[0; 33]));
    assert_ne!(hash_bytes(b""), hash_bytes(&[0; 32]));
}

#[test]
fn flipping_any_input_bit_changes_about_half_of_the_output_bits() {
    let input: Vec<u8> = (0..64_u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    let base = hash_bytes(&input);
    let mut total = 0_u32;
    let mut least = 64_u32;
    for bit in 0..(input.len() * 8) {
        let mut flipped = input.clone();
        flipped[bit / 8] ^= 1 << (bit % 8);
        let changed = (hash_bytes(&flipped) ^ base).count_ones();
        total += changed;
        least = least.min(changed);
    }
    let mean = f64::from(total) / (input.len() * 8) as f64;
    assert!((28.0..=36.0).contains(&mean), "mean changed bits {mean}");
    assert!(least >= 14, "weakest flip changed only {least} bits");
}

proptest! {
    #[test]
    fn how_the_bytes_are_split_does_not_matter(
        bytes in proptest::collection::vec(any::<u8>(), 0..200),
        cuts in proptest::collection::vec(0_usize..200, 0..6),
    ) {
        let mut points: Vec<usize> = cuts.into_iter().map(|c| c.min(bytes.len())).collect();
        points.sort_unstable();
        let mut hasher = StateHasher::new();
        let mut start = 0;
        for p in points {
            hasher.write(&bytes[start..p]);
            start = p;
        }
        hasher.write(&bytes[start..]);
        prop_assert_eq!(hasher.finish(), hash_bytes(&bytes));
    }

    #[test]
    fn typed_writers_equal_their_little_endian_bytes(a in any::<u64>(), b in any::<u32>(), c in any::<u8>()) {
        let mut typed = StateHasher::new();
        typed.write_u64(a);
        typed.write_u32(b);
        typed.write_u8(c);
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&a.to_le_bytes());
        bytes.extend_from_slice(&b.to_le_bytes());
        bytes.push(c);
        prop_assert_eq!(typed.finish(), hash_bytes(&bytes));
    }
}

proptest! {
    #[test]
    fn any_mix_of_typed_writes_equals_the_concatenated_bytes(
        ops in proptest::collection::vec((0_u8..4, any::<u64>()), 0..120),
    ) {
        let mut typed = StateHasher::new();
        let mut bytes = Vec::new();
        for (kind, value) in ops {
            match kind {
                0 => { typed.write_u8(value as u8); bytes.push(value as u8); }
                1 => { typed.write_u32(value as u32); bytes.extend_from_slice(&(value as u32).to_le_bytes()); }
                2 => { typed.write_u64(value); bytes.extend_from_slice(&value.to_le_bytes()); }
                _ => { typed.write(&value.to_le_bytes()[..3]); bytes.extend_from_slice(&value.to_le_bytes()[..3]); }
            }
        }
        prop_assert_eq!(typed.finish(), hash_bytes(&bytes));
    }
}

#[test]
fn floats_hash_by_canonical_bits() {
    let hash = |v: f64| {
        let mut h = StateHasher::new();
        h.write_f64(v);
        h.finish()
    };
    assert_eq!(hash(0.0), hash(-0.0), "signed zeros are one value");
    assert_eq!(hash(f64::NAN), hash(-f64::NAN));
    assert_eq!(
        hash(f64::NAN),
        hash(f64::from_bits(0x7ff8_0000_0000_0001)),
        "all NaNs are one value"
    );
    assert_ne!(hash(1.0), hash(1.0 + f64::EPSILON));
    let hash32 = |v: f32| {
        let mut h = StateHasher::new();
        h.write_f32(v);
        h.finish()
    };
    assert_eq!(hash32(0.0), hash32(-0.0));
    assert_ne!(hash32(1.0), hash32(2.0));
}

#[test]
fn finishing_does_not_consume_the_state() {
    let mut hasher = StateHasher::new();
    hasher.write(b"abc");
    let first = hasher.finish();
    assert_eq!(first, hasher.finish());
    hasher.write(b"def");
    assert_eq!(hasher.finish(), hash_bytes(b"abcdef"));
}

/// The operations whose `NaN` the processor chooses, for one float type. The answers are read
/// twice, as a float and through a reference: the optimiser keeps the choice in one form and
/// dropped it in the other (llvm/llvm-project#235648).
macro_rules! one_pattern {
    ($float:ident, $of:ident, $nan:expr) => {
        let rows: [(&str, fn($float) -> $float, $float); 7] = [
            ("sqrt(-0.9)", |x| $float::from_bits($of(x.sqrt())), -0.9),
            // A NaN goes through a square root with its payload.
            (
                "sqrt(a NaN)",
                |x| $float::from_bits($of(x.sqrt())),
                $float::from_bits(!0),
            ),
            ("0 / 0", |x| $float::from_bits($of(x / x)), 0.0),
            (
                "inf - inf",
                |x| $float::from_bits($of(x - x)),
                $float::INFINITY,
            ),
            (
                "inf % 3",
                |x| $float::from_bits($of(x % 3.0)),
                $float::INFINITY,
            ),
            ("a NaN", |x| $float::from_bits($of(x)), $float::NAN),
            // The first pattern above the infinity.
            (
                "the lowest",
                |x| $float::from_bits($of(x)),
                $float::from_bits($float::INFINITY.to_bits() + 1),
            ),
        ];
        for (name, of, x) in rows {
            let found = black_box(of)(black_box(x)).to_bits();
            assert_eq!(found, $nan, "{name}: {found:#x}");
        }
        let read = $of(black_box(-0.9 as $float).sqrt());
        assert_eq!(*black_box(&read), $nan, "read through a reference");
        for x in [
            0.0,
            -0.0,
            0.1,
            -2.5,
            $float::MAX,
            $float::INFINITY,
            -$float::INFINITY,
        ] {
            assert_eq!($of(black_box(x)), x.to_bits(), "{x} is no NaN");
        }
    };
}

/// It proves the most with `--release`: only there does the optimiser see the operation and the
/// choice together.
#[test]
fn a_nan_has_one_pattern_in_a_release_build() {
    one_pattern!(f64, one_nan_bits, 0x7ff8_0000_0000_0000);
    one_pattern!(f32, one_nan_bits_f32, 0x7fc0_0000);
}
