//! Tests of the deflate writer: what it gives is read back by the own inflate (written apart from
//! it, and itself checked on files of other programs), and it is small.

use proptest::prelude::*;

use super::{deflate, deflate_chunk, CHUNK, WINDOW};
use crate::inflate::inflate;

/// A fixed generator (SplitMix64): the same bytes on every machine.
fn random(seed: u64, count: usize) -> Vec<u8> {
    let mut state = seed;
    let mut out = Vec::with_capacity(count + 8);
    while out.len() < count {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        out.extend_from_slice(&(z ^ (z >> 31)).to_le_bytes());
    }
    out.truncate(count);
    out
}

/// Text of words in an order a seed gives.
fn text(seed: u64, count: usize) -> Vec<u8> {
    const WORDS: [&str; 16] = [
        "the ", "runner ", "of ", "a ", "game ", "reads ", "its ", "pack ", "and ", "draws ",
        "each ", "frame ", "with ", "no ", "file ", "more\n",
    ];
    let mut out = Vec::new();
    for byte in random(seed, count) {
        out.extend_from_slice(WORDS[usize::from(byte % 16)].as_bytes());
        if out.len() >= count {
            break;
        }
    }
    out.truncate(count);
    out
}

#[track_caller]
fn round_trip(data: &[u8]) -> usize {
    let small = deflate(data);
    assert!(
        inflate(&small, data.len()).unwrap() == data,
        "{} bytes do not read back",
        data.len()
    );
    small.len()
}

#[test]
fn text_gets_at_least_three_times_smaller() {
    let data = text(1, 300_000);
    let size = round_trip(&data);
    assert!(size * 3 < data.len(), "{size} of {}", data.len());
}

#[test]
fn equal_bytes_take_next_to_nothing() {
    // The longest match is 258 bytes, so a run costs about 2 bits per 258.
    let size = round_trip(&vec![0; 1_000_000]);
    assert!(size < 2_000, "{size}");
}

#[test]
fn what_does_not_shrink_grows_by_its_block_headers_only() {
    for count in [1, 100, 65_535, 65_536, CHUNK, CHUNK + 1, 2 * CHUNK + 77] {
        let size = round_trip(&random(7, count));
        // Five bytes a stored block of 65 535, one of them possibly more at each piece.
        let blocks = count.div_ceil(65_535) + count.div_ceil(CHUNK);
        assert!(size <= count + 6 * blocks, "{size} of {count}");
    }
    // Too short to be told from its counts: the block is stored because that is the least.
    assert_eq!(round_trip(&random(8, 2_000)), 2_000 + 5);
}

#[test]
fn every_length_and_small_alphabet_reads_back() {
    round_trip(b"");
    for count in 0..600 {
        round_trip(&random(count as u64, count));
        round_trip(&vec![b'a'; count]);
        let few: Vec<u8> = random(9, count).iter().map(|b| b % 3).collect();
        round_trip(&few);
    }
}

#[test]
fn matches_at_the_edges_of_the_window_read_back() {
    let block = random(3, 300);
    for gap in [
        WINDOW - 301,
        WINDOW - 300,
        WINDOW - 299,
        WINDOW - 1,
        WINDOW,
        WINDOW + 1,
    ] {
        let mut data = block.clone();
        data.extend((0..gap).map(|i| (i % 7) as u8));
        data.extend_from_slice(&block);
        round_trip(&data);
    }
    // A repeat exactly one window back is found; one byte farther it cannot be.
    let at = |distance: usize| {
        let mut data = random(4, distance);
        let again = data[..4000].to_vec();
        data.extend_from_slice(&again);
        // Flat at the end, so the piece is not taken for noise.
        data.resize(data.len() + 40_000, 0);
        round_trip(&data)
    };
    assert!(at(WINDOW) + 3_000 < at(WINDOW + 1));
}

#[test]
fn code_lengths_over_the_limit_are_brought_back() {
    // Frequencies that double give codes longer than the 15 bits deflate allows.
    let mut data = Vec::new();
    for symbol in 0..20_u8 {
        data.extend(std::iter::repeat_n(symbol, 1 << symbol.min(17)));
    }
    // Mixed, so it is literals and not runs.
    let order = random(5, data.len() * 4);
    for i in (1..data.len()).rev() {
        let pick = u32::from_le_bytes([order[4 * i], order[4 * i + 1], order[4 * i + 2], 0]);
        data.swap(i, pick as usize % (i + 1));
    }
    let size = round_trip(&data);
    assert!(size * 2 < data.len(), "{size} of {}", data.len());
}

#[test]
fn pieces_made_apart_are_the_whole_stream() {
    let mut data = text(11, CHUNK + 5_000);
    data.extend(random(12, CHUNK));
    data.extend(text(13, CHUNK));
    let mut joined = Vec::new();
    for start in (0..data.len()).step_by(CHUNK) {
        let end = data.len().min(start + CHUNK);
        // All that comes before may be given: only the window counts.
        joined.extend(deflate_chunk(&data[..end], start, end == data.len()));
    }
    let whole = deflate(&data);
    assert!(joined.iter().eq(&whole), "the pieces are not the stream");
    round_trip(&data);
    // The second piece points back into the first: letters that come again only there.
    let again: Vec<u8> = random(14, 20_000).iter().map(|byte| byte % 64).collect();
    let alone = deflate_chunk(&again, 0, true).len();
    let twice = [again.clone(), again].concat();
    assert!(deflate_chunk(&twice, 20_000, true).len() * 20 < alone);
}

#[test]
fn the_bytes_are_the_same_everywhere() {
    // Written on one machine, asked of all: no hash seed, no float, no thread in the output.
    let data = [text(21, 70_000), random(22, 3_000), vec![9; 5_000]].concat();
    let sum = crate::inflate::crc32(&deflate(&data));
    assert_eq!(sum, 0xb0f0_1f09, "{sum:#010x}");
}

proptest! {
    #[test]
    fn any_bytes_round_trip(data in proptest::collection::vec(any::<u8>(), 0..3000), alphabet in 1u8..=255) {
        let small: Vec<u8> = data.iter().map(|b| b % alphabet).collect();
        prop_assert_eq!(inflate(&deflate(&small), small.len()).unwrap(), small);
    }

    /// Pieces copied from what came before, at any distance and length.
    #[test]
    fn copies_round_trip(
        seed in any::<u64>(),
        copies in proptest::collection::vec((0usize..40_000, 1usize..600), 1..60),
    ) {
        let mut data = random(seed, 500);
        for (back, length) in copies {
            let from = data.len() - 1 - back % data.len();
            for i in 0..length {
                data.push(data[from + i]);
            }
        }
        prop_assert!(inflate(&deflate(&data), data.len()).unwrap() == data);
    }
}
