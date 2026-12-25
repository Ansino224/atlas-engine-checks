//! The own Ogg Vorbis decoder (AU-P3): against `lewton` (the test oracle, a dev-dependency) on
//! fixtures encoded by libvorbis, the parts against the specification (bit order, codewords, the
//! inverse MDCT against its definition), page checksums, the length from the last granule, the
//! output bits pinned, and fuzz-lite of the container and of the packets.

#![allow(
    clippy::unwrap_used,
    reason = "the helpers unwrap what the fixtures must give"
)]

use std::f64::consts::PI;

use crate::vorbis::bits::BitReader;
use crate::vorbis::codebook::{assign_codewords, BookBudget, Codebook};
use crate::vorbis::mdct::Imdct;
use crate::vorbis::ogg::OggReader;
use crate::vorbis::Stream;
use crate::{decode, decode_with_limit};

const SWEEP: &[u8] = include_bytes!("../tests/data/sweep_mono.ogg");
const CHORD: &[u8] = include_bytes!("../tests/data/chord_stereo.ogg");

/// Every packet of the first logical stream of `bytes`.
fn packets(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut reader = OggReader::new("x.ogg", bytes);
    let mut out = Vec::new();
    let mut packet = Vec::new();
    while reader.next_packet(&mut packet).unwrap().is_some() {
        out.push(packet.clone());
    }
    out
}

/// What lewton decodes from the same packets, interleaved and not cut at the last granule.
fn oracle(packets: &[Vec<u8>]) -> (u16, Vec<f32>) {
    let ident = lewton::header::read_header_ident(&packets[0]).unwrap();
    let setup = lewton::header::read_header_setup(
        &packets[2],
        ident.audio_channels,
        (ident.blocksize_0, ident.blocksize_1),
    )
    .unwrap();
    let mut window = lewton::audio::PreviousWindowRight::new();
    let mut out = Vec::new();
    for packet in &packets[3..] {
        let channels: Vec<Vec<f32>> =
            lewton::audio::read_audio_packet_generic(&ident, &setup, packet, &mut window).unwrap();
        for i in 0..channels[0].len() {
            out.extend(channels.iter().map(|c| c[i]));
        }
    }
    (u16::from(ident.audio_channels), out)
}

#[test]
fn vorbis_decodes_the_fixture_like_the_oracle() {
    for (name, bytes, frames) in [
        ("sweep_mono.ogg", SWEEP, 13_230),
        ("chord_stereo.ogg", CHORD, 22_050),
    ] {
        let clip = decode(name, bytes).unwrap();
        // The last page's granule is the source length the encoder was given.
        assert_eq!(clip.frames(), frames, "{name}");
        let (channels, reference) = oracle(&packets(bytes));
        assert_eq!(clip.channels(), channels);
        assert!(reference.len() >= clip.samples().len());
        let mut worst = 0.0f32;
        for (a, b) in clip.samples().iter().zip(&reference) {
            worst = worst.max((a - b).abs());
        }
        assert!(
            worst < 1e-5,
            "{name}: worst difference from lewton {worst:e}"
        );
        let peak = clip.samples().iter().fold(0.0f32, |m, s| m.max(s.abs()));
        assert!(peak > 0.25, "{name}: peak {peak}");
    }
}

#[test]
fn vorbis_output_bits_are_pinned() {
    // The decode uses only IEEE operations and tables from `atlas_math::det`, so it is the same
    // bits on every target; this hash was measured on x86_64 (aarch64: see the module page).
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for bytes in [SWEEP, CHORD] {
        for s in decode("x.ogg", bytes).unwrap().samples() {
            for b in s.to_bits().to_le_bytes() {
                hash = (hash ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
            }
        }
    }
    assert_eq!(
        hash, 0x89c0_d5a9_bb96_78a7,
        "decoded bits changed: {hash:#x}"
    );
}

#[test]
fn ogg_pages_with_bad_crc_are_a_coded_error() {
    let code = |bytes: &[u8]| decode("x.ogg", bytes).unwrap_err().code().to_string();
    // A flipped byte in the body of the second page, and in the checksum of the first.
    let mut body = SWEEP.to_vec();
    // The first page is 27 + 1 + 30 bytes; the second has 14 lacing values.
    body[58 + 27 + 14 + 40] ^= 0x01;
    assert_eq!(code(&body), "ATL-AUDIO-0010");
    let mut crc = SWEEP.to_vec();
    crc[22] ^= 0x80;
    assert_eq!(code(&crc), "ATL-AUDIO-0010");
    assert!(decode("x.ogg", &body)
        .unwrap_err()
        .to_string()
        .contains("checksum"));
    // Not a page at all after the first, and a file cut inside a page.
    let mut capture = SWEEP.to_vec();
    capture[58] = b'X';
    assert_eq!(code(&capture), "ATL-AUDIO-0010");
    assert_eq!(code(&SWEEP[..SWEEP.len() - 10]), "ATL-AUDIO-0010");
}

#[test]
fn bits_are_read_least_significant_first() {
    let bytes = [0b1011_0001, 0xff];
    let mut r = BitReader::new(&bytes);
    assert_eq!(r.read(1), Some(1));
    assert_eq!(r.read(3), Some(0));
    assert_eq!(r.read(4), Some(0b1011));
    assert_eq!(r.read(8), Some(0xff));
    // Past the end is the end-of-packet condition, and stays so.
    assert_eq!(r.read(1), None);
    assert_eq!(r.read(0), None);
    let mut r = BitReader::new(&[0x78, 0x56, 0x34, 0x12, 0xab]);
    assert_eq!(r.read(32), Some(0x1234_5678));
    assert_eq!(r.read(8), Some(0xab));
}

#[test]
fn codewords_follow_the_spec_example() {
    // Section 3.2.1: lengths 2 4 4 4 4 2 3 3 give 00 0100 0101 0110 0111 10 110 111.
    let words = assign_codewords(&[2, 4, 4, 4, 4, 2, 3, 3]).unwrap();
    assert_eq!(
        words,
        vec![0b00, 0b0100, 0b0101, 0b0110, 0b0111, 0b10, 0b110, 0b111]
    );
    // Unused entries (length 0) take no codeword.
    let words = assign_codewords(&[1, 0, 2, 2]).unwrap();
    assert_eq!(words, vec![0b0, 0, 0b10, 0b11]);
    // Underspecified and overspecified trees are refused; a single entry of length 1 is allowed.
    assert!(assign_codewords(&[2, 4, 4, 4, 2, 3, 3]).is_none());
    assert!(assign_codewords(&[2, 4, 4, 4, 4, 2, 3, 3, 3]).is_none());
    assert_eq!(assign_codewords(&[0, 1, 0]).unwrap(), vec![0, 0, 0]);
    assert!(assign_codewords(&[0, 2, 0]).is_none());
}

/// Bits written least significant first, as the Vorbis packer reads them.
fn pack(fields: &[(u32, u32)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut at = 0usize;
    for &(value, bits) in fields {
        for b in 0..bits {
            if at.is_multiple_of(8) {
                out.push(0);
            }
            if value >> b & 1 == 1 {
                *out.last_mut().unwrap() |= 1 << (at % 8);
            }
            at += 1;
        }
    }
    out
}

#[test]
fn single_entry_book_reads_one_bit() {
    // Sync, 1 dimension, 1 entry, not ordered, not sparse, length 1 (stored as 0), no lookup.
    let setup = pack(&[
        (0x56_4342, 24),
        (1, 16),
        (1, 24),
        (0, 1),
        (0, 1),
        (0, 5),
        (0, 4),
    ]);
    let mut budget = BookBudget::default();
    let book = Codebook::read(&mut BitReader::new(&setup), &mut budget).unwrap();
    // Either bit value decodes to the entry, and exactly one bit is used.
    let stream = [0b0000_0110u8];
    let mut r = BitReader::new(&stream);
    assert_eq!(book.decode(&mut r), Some(0));
    assert_eq!(book.decode(&mut r), Some(0));
    assert_eq!(r.read(2), Some(0b01));
    // A book of length 2 for its single entry is refused.
    let setup = pack(&[
        (0x56_4342, 24),
        (1, 16),
        (1, 24),
        (0, 1),
        (0, 1),
        (1, 5),
        (0, 4),
    ]);
    assert!(Codebook::read(&mut BitReader::new(&setup), &mut budget).is_err());
}

#[test]
fn imdct_matches_its_definition() {
    for n in [64usize, 256, 2048] {
        let mut state = 0x9e37_79b9_u32;
        let input: Vec<f32> = (0..n / 2)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state as f32 / u32::MAX as f32) * 2.0 - 1.0
            })
            .collect();
        let mut out = vec![0.0f32; n];
        Imdct::new(n).unwrap().inverse(&input, &mut out);
        let mut worst = 0.0f64;
        for (i, &got) in out.iter().enumerate() {
            let want: f64 = input
                .iter()
                .enumerate()
                .map(|(k, &x)| {
                    let a =
                        2.0 * PI / n as f64 * (i as f64 + 0.5 + n as f64 / 4.0) * (k as f64 + 0.5);
                    f64::from(x) * a.cos()
                })
                .sum();
            worst = worst.max((f64::from(got) - want).abs());
        }
        assert!(worst < 1e-3 * (n as f64).sqrt(), "n {n}: worst {worst:e}");
    }
}

/// xorshift32.
fn next(state: &mut u32) -> u32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    *state
}

#[test]
fn vorbis_packets_never_panic_when_damaged() {
    for bytes in [SWEEP, CHORD] {
        let packets = packets(bytes);
        let mut state = 0x1357_9bdf_u32;
        // Damaged setup headers: refused with a code or decoded, never a panic.
        for _ in 0..300 {
            let mut setup = packets[2].clone();
            let at = next(&mut state) as usize % setup.len();
            setup[at] ^= 1 << (next(&mut state) % 8);
            if let Err(e) = Stream::new("x.ogg", &packets[0], &packets[1], &setup) {
                assert!(e.code().to_string().starts_with("ATL-AUDIO-"), "{e}");
            }
        }
        // Damaged and cut audio packets on a good stream.
        let mut stream = Stream::new("x.ogg", &packets[0], &packets[1], &packets[2]).unwrap();
        let mut out = Vec::new();
        for (i, packet) in packets[3..].iter().enumerate() {
            let mut packet = packet.clone();
            if !packet.is_empty() {
                let at = next(&mut state) as usize % packet.len();
                packet[at] ^= 1 << (next(&mut state) % 8);
                if i % 3 == 0 {
                    packet.truncate(at);
                }
            }
            out.clear();
            if let Err(e) = stream.decode_packet(&packet, &mut out) {
                assert!(e.code().to_string().starts_with("ATL-AUDIO-"), "{e}");
            }
            assert!(out.len() <= 2 * 4096);
        }
    }
    // Whole damaged files: the container's checksum refuses most; none panics.
    for valid in [SWEEP, CHORD] {
        for len in (0..valid.len()).step_by(13) {
            if let Err(e) = decode_with_limit("x.ogg", &valid[..len], 1 << 20) {
                assert!(e.code().to_string().starts_with("ATL-AUDIO-"), "{e}");
            }
        }
    }
}

/// The three headers of a stream whose setup is `setup` after its type and signature.
fn setup_refusal(setup: &[(u32, u32)]) -> (String, usize) {
    let ident = packets(SWEEP);
    let mut packet = b"\x05vorbis".to_vec();
    packet.extend(pack(setup));
    let error = Stream::new("x.ogg", &ident[0], &ident[1], &packet)
        .err()
        .unwrap();
    assert_eq!(error.code().to_string(), "ATL-AUDIO-0011", "{error}");
    (error.to_string(), packet.len())
}

/// The largest table of entries or values the books of a file have together (`codebook.rs`).
const CAP: u32 = 1 << 20;

#[test]
fn a_vorbis_file_that_states_huge_codebooks_is_refused_before_allocating() {
    let book = |dimensions, entries| [(0x56_4342, 24), (dimensions, 16), (entries, 24)];
    // One book: the file ends after the number of entries, so an answer that names the cap was
    // given before the entries were read or had memory.
    let mut setup = vec![(0, 8)];
    setup.extend(book(1, CAP + 1));
    let (text, size) = setup_refusal(&setup);
    assert!(text.contains("codebooks have more entries"), "{text}");
    assert!(size < 32);
    // The cap itself is not refused for its entries.
    let mut setup = vec![(0, 8)];
    setup.extend(book(1, CAP));
    let (text, _) = setup_refusal(&setup);
    assert!(text.contains("ends inside a codebook"), "{text}");

    // The books count together: a sparse one with two used entries, then a second one.
    let first = 600_000;
    let mut setup = vec![(1, 8)];
    setup.extend(book(1, first));
    setup.extend([(0, 1), (1, 1), (1, 1), (0, 5), (1, 1), (0, 5)]);
    setup.extend(std::iter::repeat_n((0, 1), first as usize - 2));
    setup.push((0, 4));
    setup.extend(book(1, first));
    let (text, _) = setup_refusal(&setup);
    assert!(text.contains("codebooks have more entries"), "{text}");
}

#[test]
fn the_value_tables_of_all_codebooks_have_one_cap() {
    // Two entries of 65 535 values each, from one stored value: a few bytes a book.
    let books = CAP / (2 * 65_535) + 1;
    let mut setup = vec![(books - 1, 8)];
    for _ in 0..books {
        setup.extend([(0x56_4342, 24), (65_535, 16), (2, 24)]);
        setup.extend([(0, 1), (0, 1), (0, 5), (0, 5)]);
        setup.extend([(1, 4), (0, 32), (0, 32), (0, 4), (0, 1), (0, 1)]);
    }
    let (text, size) = setup_refusal(&setup);
    assert!(text.contains("codebooks have more values"), "{text}");
    assert!(size < 512, "{size}");
}
