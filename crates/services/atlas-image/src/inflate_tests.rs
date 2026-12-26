//! Tests of `inflate`.

use atlas_core::fuzz::mutations;
use proptest::prelude::*;

use super::{adler32, inflate, zlib_decompress};

const CORPUS: &[u8] = include_bytes!("../tests/data/corpus.bin");

/// Writes bits least significant first, as deflate does.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    used: u32,
}

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        for i in 0..count {
            if self.used.is_multiple_of(8) {
                self.bytes.push(0);
            }
            let last = self.bytes.len() - 1;
            self.bytes[last] |= (((value >> i) & 1) as u8) << (self.used % 8);
            self.used += 1;
        }
    }

    /// A Huffman code, most significant bit first.
    fn code(&mut self, value: u32, count: u32) {
        for i in (0..count).rev() {
            self.put((value >> i) & 1, 1);
        }
    }

    /// A fixed-Huffman literal.
    fn literal(&mut self, byte: u8) {
        if byte < 144 {
            self.code(0x30 + u32::from(byte), 8);
        } else {
            self.code(0x190 + u32::from(byte) - 144, 9);
        }
    }

    /// Starts a final block of the given type.
    fn block(kind: u32) -> Self {
        let mut bits = Self::default();
        bits.put(1, 1);
        bits.put(kind, 2);
        bits
    }
}

fn corpus() -> Vec<(Vec<u8>, Vec<u8>)> {
    fn take(at: &mut usize) -> Vec<u8> {
        let length = u32::from_be_bytes(CORPUS[*at..*at + 4].try_into().unwrap()) as usize;
        let bytes = CORPUS[*at + 4..*at + 4 + length].to_vec();
        *at += 4 + length;
        bytes
    }
    let mut at = 0;
    let mut cases = Vec::new();
    while at < CORPUS.len() {
        let packed = take(&mut at);
        let raw = take(&mut at);
        cases.push((packed, raw));
    }
    cases
}

/// A zlib stream of stored blocks of at most `block` bytes.
fn stored_zlib(raw: &[u8], block: usize) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let chunks: Vec<&[u8]> = if raw.is_empty() {
        vec![&[]]
    } else {
        raw.chunks(block).collect()
    };
    for (i, chunk) in chunks.iter().enumerate() {
        let length = u16::try_from(chunk.len()).unwrap();
        out.push(u8::from(i + 1 == chunks.len()));
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(&(!length).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(&adler32(raw).to_be_bytes());
    out
}

fn reason(result: atlas_core::Result<Vec<u8>>) -> String {
    let error = result.unwrap_err().to_string();
    assert!(error.contains("ATL-IMAGE-0006"), "{error}");
    error
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn inflate_stored_block() {
    let mut raw = vec![1, 0x05, 0x00, 0xfa, 0xff];
    raw.extend_from_slice(b"hello");
    assert_eq!(inflate(&raw, 100).unwrap(), b"hello");
    // Two blocks: not final, then final and empty.
    let two = [0, 2, 0, 0xfd, 0xff, b'h', b'i', 1, 0, 0, 0xff, 0xff];
    assert_eq!(inflate(&two, 100).unwrap(), b"hi");
}

#[test]
fn inflate_fixed_huffman_known_stream() {
    // Python: compressobj(9, DEFLATED, -15, 8, Z_FIXED) over "hello hello hello".
    let stream = [0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0x40, 0x90, 0x00];
    assert_eq!(inflate(&stream, 100).unwrap(), b"hello hello hello");
    // Literals 144..=255 use nine bits.
    let mut bits = Bits::block(1);
    bits.literal(0x41);
    bits.literal(0xff);
    bits.code(0, 7);
    assert_eq!(inflate(&bits.bytes, 100).unwrap(), [0x41, 0xff]);
}

#[test]
fn inflate_dynamic_huffman_known_stream() {
    let text = [
        b"the quick brown fox jumps over the lazy dog. ".repeat(8),
        b"pack my box with five dozen liquor jugs.".to_vec(),
    ]
    .concat();
    let stream = hex(
        "edcbc91180201044d1543a027202451845875585e89d3204cf1ebbfeebea2d52a36983c97c1d58f8c6daf658c0a7cda892831e1d333bf5ae1f7fc2518bdb3b8ca08baac742a79534ec8140a97196af2bea01",
    );
    assert_eq!(
        (stream[0] >> 1) & 3,
        2,
        "the sample must be a dynamic block"
    );
    assert_eq!(inflate(&stream, 1000).unwrap(), text);
}

#[test]
fn inflate_matches_python_zlib_on_corpus() {
    let cases = corpus();
    assert!(cases.len() >= 80, "{} cases", cases.len());
    for (index, (packed, raw)) in cases.iter().enumerate() {
        let out =
            zlib_decompress(packed, raw.len()).unwrap_or_else(|e| panic!("case {index}: {e}"));
        assert!(out == *raw, "case {index} differs");
        // The same stream without its wrapper, as raw deflate.
        let body = &packed[2..packed.len() - 4];
        assert!(inflate(body, raw.len()).unwrap() == *raw, "raw {index}");
    }
}

#[test]
fn inflate_refuses_output_over_limit() {
    let cases = corpus();
    let (packed, raw) = cases.iter().find(|(_, r)| r.len() == 100_000).unwrap();
    assert!(reason(zlib_decompress(packed, raw.len() - 1)).contains("limit"));
    assert!(zlib_decompress(packed, raw.len()).is_ok());
    assert!(reason(zlib_decompress(packed, 0)).contains("limit"));
    // A stored byte against a limit of zero.
    assert!(reason(inflate(&[1, 1, 0, 0xfe, 0xff, b'a'], 0)).contains("limit"));
}

#[test]
fn inflate_refuses_bad_distance() {
    // Fixed block: literal 'a', length 3 (symbol 257), distance symbol 4 (5 or 6, one extra bit).
    let mut bits = Bits::block(1);
    bits.literal(b'a');
    bits.code(1, 7);
    bits.code(4, 5);
    bits.put(0, 1);
    bits.code(0, 7);
    assert!(reason(inflate(&bits.bytes, 100)).contains("distance"));
    // Distance symbol 0 (distance 1) works: "aaaa".
    let mut ok = Bits::block(1);
    ok.literal(b'a');
    ok.code(1, 7);
    ok.code(0, 5);
    ok.code(0, 7);
    assert_eq!(inflate(&ok.bytes, 100).unwrap(), b"aaaa");
    // A distance exactly as far back as the output goes is fine.
    let mut edge = Bits::block(1);
    for byte in b"abcde" {
        edge.literal(*byte);
    }
    edge.code(1, 7);
    edge.code(4, 5);
    edge.put(0, 1); // distance 5
    edge.code(0, 7);
    assert_eq!(inflate(&edge.bytes, 100).unwrap(), b"abcdeabc");
    // Distance symbols 30 and 31 do not exist.
    let mut bad = Bits::block(1);
    bad.literal(b'a');
    bad.code(1, 7);
    bad.code(30, 5);
    bad.code(0, 7);
    assert!(reason(inflate(&bad.bytes, 100)).contains("distance"));
}

#[test]
fn inflate_refuses_truncated_stream() {
    let cases = corpus();
    let (packed, raw) = cases.iter().find(|(_, r)| r.len() == 5000).unwrap();
    for cut in [
        0,
        1,
        2,
        3,
        packed.len() / 2,
        packed.len() - 5,
        packed.len() - 1,
    ] {
        let error = reason(zlib_decompress(&packed[..cut], raw.len()));
        assert!(
            error.contains("ends") || error.contains("zlib"),
            "{cut}: {error}"
        );
    }
    let body = &packed[2..packed.len() - 4];
    assert!(reason(inflate(&body[..body.len() / 2], raw.len())).contains("ends"));
    assert!(reason(inflate(&[], 10)).contains("ends"));
    // A fixed block cut before its end-of-block code.
    assert!(reason(inflate(&[0x03], 10)).contains("ends"));
}

#[test]
fn zlib_wrapper_checks_adler32() {
    let good = stored_zlib(b"checksummed", 100);
    assert_eq!(zlib_decompress(&good, 100).unwrap(), b"checksummed");
    for flip in 1..=4 {
        let mut bad = good.clone();
        let at = bad.len() - flip;
        bad[at] ^= 1;
        assert!(reason(zlib_decompress(&bad, 100)).contains("checksum"));
    }
    let mut extra = good.clone();
    extra.push(0);
    assert!(reason(zlib_decompress(&extra, 100)).contains("after"));
    assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    assert_eq!(adler32(b""), 1);
    // Long inputs cross the deferred-modulo boundary.
    let long = vec![0xff_u8; 100_000];
    let (mut a, mut b) = (1_u64, 0_u64);
    for byte in &long {
        a = (a + u64::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    assert_eq!(u64::from(adler32(&long)), (b << 16) | a);
}

#[test]
fn zlib_wrapper_refuses_bad_header() {
    let good = stored_zlib(b"x", 10);
    let with = |a: u8, b: u8| {
        let mut bytes = good.clone();
        bytes[0] = a;
        bytes[1] = b;
        bytes
    };
    assert_eq!(zlib_decompress(&with(0x78, 0x01), 10).unwrap(), b"x");
    assert!(reason(zlib_decompress(&with(0x79, 0x01), 10)).contains("zlib")); // method 9
    assert!(reason(zlib_decompress(&with(0x78, 0x02), 10)).contains("zlib")); // check bits
    assert!(reason(zlib_decompress(&with(0x88, 0x1c), 10)).contains("zlib")); // window 2^16
    assert!(reason(zlib_decompress(&with(0x78, 0x20), 10)).contains("dictionary"));
    assert!(reason(zlib_decompress(&[0x78], 10)).contains("zlib"));
}

#[test]
fn malformed_deflate_blocks_are_named() {
    // Block type 3.
    assert!(reason(inflate(&[0x07], 10)).contains("block type"));
    // Stored block with a wrong complement.
    assert!(reason(inflate(&[1, 1, 0, 0, 0, b'a'], 10)).contains("length"));
    // Dynamic block with HLIT 30 (more than 286 literal codes).
    let mut bits = Bits::block(2);
    bits.put(30, 5);
    bits.put(0, 5);
    bits.put(0, 4);
    bits.put(0, 32);
    assert!(reason(inflate(&bits.bytes, 10)).contains("code"));
    // Fixed block using literal/length symbol 286.
    let mut bits = Bits::block(1);
    bits.code(0xc0 + 6, 8);
    bits.put(0, 32);
    assert!(reason(inflate(&bits.bytes, 10)).contains("symbol"));
}

proptest! {
    #[test]
    fn inflate_of_stored_blocks_is_the_input(
        raw in proptest::collection::vec(any::<u8>(), 0..3000),
        block in 1_usize..700,
    ) {
        let zlib = stored_zlib(&raw, block);
        prop_assert_eq!(zlib_decompress(&zlib, raw.len()).unwrap(), raw.clone());
        prop_assert_eq!(inflate(&zlib[2..zlib.len() - 4], raw.len()).unwrap(), raw);
    }
}

#[test]
fn damaged_streams_never_panic_and_never_pass_the_limit() {
    let cases = corpus();
    let picks: Vec<&(Vec<u8>, Vec<u8>)> = cases
        .iter()
        .filter(|(_, r)| (1..=5000).contains(&r.len()) || r.len() == 30_000)
        .step_by(5)
        .take(8)
        .collect();
    assert!(picks.len() >= 6);
    let limit = 40_000;
    let per = 20_000 / picks.len() as u64 + 1;
    let mut total = 0_u64;
    for (packed, _) in picks {
        for bytes in mutations(packed, per) {
            total += 1;
            if let Ok(out) = zlib_decompress(&bytes, limit) {
                assert!(out.len() <= limit);
            }
            if let Ok(out) = inflate(&bytes, limit) {
                assert!(out.len() <= limit);
            }
        }
    }
    assert!(total >= 20_000, "{total}");
}

/// `ATLAS_INFLATE_BENCH=<zlib file> <raw length>` prints the fastest of five runs.
#[test]
#[ignore = "measurement, run by hand"]
fn inflate_speed_report() {
    let Ok(spec) = std::env::var("ATLAS_INFLATE_BENCH") else {
        return;
    };
    let (path, length) = spec.split_once(' ').unwrap();
    let packed = std::fs::read(path).unwrap();
    let length: usize = length.parse().unwrap();
    let best = (0..5)
        .map(|_| {
            let start = std::time::Instant::now();
            assert_eq!(zlib_decompress(&packed, length).unwrap().len(), length);
            start.elapsed().as_secs_f64()
        })
        .fold(f64::MAX, f64::min);
    println!("inflate: {:.1} MB/s", length as f64 / best / 1e6);
}
