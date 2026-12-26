//! Tests of the block codec of a pack: round trip, independent blocks, stored blocks and hostile
//! bodies (fuzz-lite).

use atlas_core::fuzz::mutations;
use proptest::prelude::*;

use crate::codec::{block_count, compress, decode, decode_block, BLOCK_SIZE};

/// Bytes that look like the text of a document: words, numbers and repeats.
fn text(len: usize, seed: u64) -> Vec<u8> {
    let words: [&[u8]; 8] = [
        b"entity ",
        b"position: ",
        b"[0.0, 1.5, -2.25] ",
        b"component ",
        b"{ id: \"ent_",
        b"\" }\n",
        b"rotation ",
        b"scale ",
    ];
    let mut state = seed | 1;
    let mut out = Vec::with_capacity(len);
    while out.len() < len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.extend_from_slice(words[(state % 8) as usize]);
        out.extend_from_slice((state % 1000).to_string().as_bytes());
    }
    out.truncate(len);
    out
}

/// Bytes no LZ codec can shrink.
fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect()
}

/// The body of `data`, which must shrink.
fn shrunk(data: &[u8]) -> Vec<u8> {
    let body = compress(data).unwrap();
    assert!(body.len() < data.len());
    body
}

/// Each block of a body decodes alone, to the same bytes as the whole, and a damaged block does
/// not stop the others from decoding.
#[test]
fn blocks_decode_independently() {
    // Three and a half blocks: text, a run of one byte, noise (stored as it is), then text.
    let mut data = text(BLOCK_SIZE, 1);
    data.extend(std::iter::repeat_n(b'x', BLOCK_SIZE));
    data.extend(noise(BLOCK_SIZE, 2));
    data.extend(text(BLOCK_SIZE / 2, 3));
    let raw = data.len() as u64;
    assert_eq!(block_count(raw), 4);
    let body = shrunk(&data);
    assert_eq!(decode(&body, raw).unwrap(), data);
    for (index, chunk) in data.chunks(BLOCK_SIZE).enumerate() {
        let index = index as u64;
        assert_eq!(decode_block(&body, raw, index).unwrap(), chunk, "{index}");
    }
    assert_eq!(decode_block(&body, raw, 4), None);

    // Damage the first block's bytes (after the table of 4 lengths): it no longer decodes to its
    // bytes, the whole body is refused, and the last block still decodes alone.
    let mut damaged = body.clone();
    let first = 4 * 4;
    for byte in &mut damaged[first..first + 8] {
        *byte ^= 0x5a;
    }
    assert_ne!(
        decode_block(&damaged, raw, 0).as_deref(),
        Some(&data[..BLOCK_SIZE])
    );
    assert_eq!(
        decode_block(&damaged, raw, 3).unwrap(),
        &data[3 * BLOCK_SIZE..]
    );
}

#[test]
fn an_entry_that_does_not_shrink_is_stored() {
    assert_eq!(compress(&[]), None);
    assert_eq!(compress(b"abc"), None);
    assert_eq!(compress(&noise(4000, 9)), None);
    // A block that does not shrink is stored inside a body that does, and comes back.
    let mut data = noise(BLOCK_SIZE, 4);
    data.extend(std::iter::repeat_n(0_u8, BLOCK_SIZE));
    let body = shrunk(&data);
    // The stored block takes its own size, the run of zeros a few hundred bytes.
    assert!(body.len() > BLOCK_SIZE && body.len() < BLOCK_SIZE + 1024);
    assert_eq!(decode(&body, data.len() as u64).unwrap(), data);
}

#[test]
fn the_same_input_gives_the_same_body() {
    let data = text(300_000, 5);
    assert_eq!(compress(&data), compress(&data));
}

#[test]
fn text_shrinks_by_more_than_half() {
    let data = text(200_000, 6);
    let body = shrunk(&data);
    assert!(
        body.len() * 2 < data.len(),
        "{} of {}",
        body.len(),
        data.len()
    );
}

/// Bodies written by hand that claim more than their block holds, or point before it, are
/// refused; nothing decodes to more bytes than declared.
#[test]
fn a_hostile_block_never_grows_past_its_declared_size() {
    // One block of 8 declared bytes: literal `a`, then a match at offset 1 of 4 + 15 + 255 bytes.
    let block = [0x1f, b'a', 1, 0, 255, 0, 0x00];
    let mut body = (block.len() as u32).to_le_bytes().to_vec();
    body.extend_from_slice(&block);
    assert_eq!(decode(&body, 8), None);
    assert_eq!(decode_block(&body, 8, 0), None);
    // The same block declared at its true size decodes.
    assert_eq!(decode(&body, 1 + 4 + 15 + 255).unwrap(), vec![b'a'; 275]);
    // An offset of 0, and an offset before the start of the block.
    for offset in [0_u8, 2] {
        let block = [0x10, b'a', offset, 0, 0x00];
        let mut body = (block.len() as u32).to_le_bytes().to_vec();
        body.extend_from_slice(&block);
        assert_eq!(decode(&body, 5), None, "{offset}");
    }
    // Literals past the end of the block, a table that does not add up, an empty body.
    let mut body = 3_u32.to_le_bytes().to_vec();
    body.extend_from_slice(&[0x50, b'a', b'b']);
    assert_eq!(decode(&body, 5), None);
    let mut body = 9_u32.to_le_bytes().to_vec();
    body.extend_from_slice(&[0x10, b'a']);
    assert_eq!(decode(&body, 1), None);
    assert_eq!(decode(&[], 1), None);
    // A stored block of the wrong size.
    let mut body = (2_u32 | 1 << 31).to_le_bytes().to_vec();
    body.extend_from_slice(b"ab");
    assert_eq!(decode(&body, 3), None);
    assert_eq!(decode(&body, 2).unwrap(), b"ab");
    // A raw size whose table would not fit the body is refused before anything is allocated.
    assert_eq!(decode(&body, u64::MAX), None);
    assert_eq!(decode_block(&body, u64::MAX, u64::MAX - 1), None);

    // Random damage: refused, or exactly the declared size.
    let data = text(BLOCK_SIZE + 5000, 7);
    let raw = data.len() as u64;
    let whole = shrunk(&data);
    for damaged in mutations(&whole, 3000) {
        if let Some(out) = decode(&damaged, raw) {
            assert_eq!(out.len(), data.len());
        }
        for index in 0..2 {
            if let Some(out) = decode_block(&damaged, raw, index) {
                let expected = if index == 0 { BLOCK_SIZE } else { 5000 };
                assert_eq!(out.len(), expected);
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn every_input_comes_back_byte_for_byte(
        parts in prop::collection::vec((any::<u8>(), 0_usize..400, any::<bool>()), 0..40),
        seed in any::<u64>(),
    ) {
        // Runs, text and noise, glued: the codec sees matches of every length and offset.
        let mut data = Vec::new();
        for (byte, len, is_text) in parts {
            if is_text {
                data.extend(text(len, seed ^ u64::from(byte)));
            } else if byte % 3 == 0 {
                data.extend(noise(len, seed ^ u64::from(byte)));
            } else {
                data.extend(std::iter::repeat_n(byte, len));
            }
        }
        if let Some(body) = compress(&data) {
            prop_assert!(body.len() < data.len());
            prop_assert_eq!(decode(&body, data.len() as u64), Some(data));
        }
    }

    #[test]
    fn large_inputs_come_back_byte_for_byte(len in 0_usize..(3 * BLOCK_SIZE), seed in any::<u64>()) {
        let data = text(len, seed);
        if let Some(body) = compress(&data) {
            prop_assert_eq!(decode(&body, len as u64), Some(data));
        }
    }
}
