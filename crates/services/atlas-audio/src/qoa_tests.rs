//! The own QOA codec (AU-P3): the tables of the specification, a hand-made vector, the decode of
//! an independent decoder (`FFmpeg`) over the encoder's fixtures, the round-trip error bound, and
//! fuzz-lite of the reader.

use atlas_math::det;

use crate::qoa::{decode_i16, encode_i16, DEQUANT, SCALEFACTOR};
use crate::{decode, decode_with_limit, encode_qoa, Clip};

const TONE: &[u8] = include_bytes!("../tests/fixtures/formats/qoa/v1/tone_stereo.qoa");
const TONE_REF: &[u8] = include_bytes!("../tests/data/tone_stereo_qoa.s16");
const BURST: &[u8] = include_bytes!("../tests/fixtures/formats/qoa/v1/burst_mono.qoa");
const BURST_REF: &[u8] = include_bytes!("../tests/data/burst_mono_qoa.s16");

fn s16(bytes: &[u8]) -> Vec<i16> {
    bytes
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect()
}

fn to_i16(x: f64) -> i16 {
    (x * 32_767.0).round().clamp(-32_768.0, 32_767.0) as i16
}

/// The source of `tone_stereo.qoa`: 6003 frames at 44100 Hz (a whole QOA frame of 5120 and a cut
/// last slice), a 440 Hz tone on the left and a rising chirp on the right.
pub(crate) fn tone_source() -> Vec<i16> {
    let rate = 44_100.0;
    let mut out = Vec::new();
    for n in 0..6003 {
        let t = f64::from(n) / rate;
        out.push(to_i16(0.5 * det::sin(std::f64::consts::TAU * 440.0 * t)));
        out.push(to_i16(
            0.4 * det::sin(std::f64::consts::TAU * (300.0 + 2000.0 * t) * t),
        ));
    }
    out
}

/// The source of `burst_mono.qoa`: 6000 frames at 22050 Hz of quiet noise, a full-scale square
/// burst (the clamp to 16 bits) and silence.
pub(crate) fn burst_source() -> Vec<i16> {
    let mut state = 0x1234_5678_u32;
    (0..6000)
        .map(|n| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = ((state >> 16) as i16) / 16;
            match n {
                2000..=2999 => {
                    if (n / 25) % 2 == 0 {
                        i16::MAX
                    } else {
                        i16::MIN
                    }
                }
                4000..=4499 => 0,
                _ => noise,
            }
        })
        .collect()
}

#[test]
fn qoa_tables_follow_the_spec() {
    // scalefactor = round((s + 1) ^ 2.75), checked exactly: (2r - 1)^4 <= 16 x^11 < (2r + 1)^4.
    for (s, &r) in SCALEFACTOR.iter().enumerate() {
        let x = s as u128 + 1;
        let r = u128::try_from(r).unwrap();
        let lhs = 16 * x.pow(11);
        assert!(
            (2 * r - 1).pow(4) <= lhs && lhs < (2 * r + 1).pow(4),
            "scalefactor {s}"
        );
        // dequant = round(scalefactor * [0.75, -0.75, 2.5, -2.5, 4.5, -4.5, 7, -7]), half away
        // from zero.
        let sf = r as f64;
        for (q, d) in [0.75, -0.75, 2.5, -2.5, 4.5, -4.5, 7.0, -7.0]
            .iter()
            .enumerate()
        {
            let want = (sf * d).round();
            assert!(
                (f64::from(DEQUANT[s][q]) - want).abs() < 0.5,
                "dequant {s} {q}"
            );
        }
    }
}

/// A file of one mono frame of one slice, every byte written by hand from the specification.
fn hand_file(slice: u64) -> Vec<u8> {
    let mut f = b"qoaf".to_vec();
    f.extend_from_slice(&20u32.to_be_bytes()); // samples per channel
    f.push(1); // channels
    f.extend_from_slice(&[0x00, 0xac, 0x44]); // 44100 Hz
    f.extend_from_slice(&20u16.to_be_bytes()); // samples in the frame
    f.extend_from_slice(&(8u16 + 16 + 8).to_be_bytes()); // frame size
    for h in [0i16; 4] {
        f.extend_from_slice(&h.to_be_bytes());
    }
    for w in [0i16, 0, -(1 << 13), 1 << 14] {
        f.extend_from_slice(&w.to_be_bytes());
    }
    f.extend_from_slice(&slice.to_be_bytes());
    f
}

#[test]
fn qoa_decoder_matches_the_spec_vectors() {
    // By hand: scale factor 15 (2048) and every residual 6 (dequant +14336). Sample 0 is
    // 0 + 14336; the weights then grow by 14336 >> 4 = 896, so sample 1 predicts
    // (17280 * 14336) >> 13 = 30240 and clamps 30240 + 14336 to 32767; sample 2 predicts
    // (-6400 * 14336 + 18176 * 32767) >> 13 = 61501 and clamps too.
    let mut slice = 15u64 << 60;
    for i in 0..20 {
        slice |= 6u64 << (57 - 3 * i);
    }
    let (rate, channels, samples) = decode_i16("hand.qoa", &hand_file(slice)).unwrap();
    assert_eq!((rate, channels), (44_100, 1));
    assert_eq!(&samples[..3], &[14_336, 32_767, 32_767]);

    // The encoder's fixtures decode exactly as FFmpeg's independent decoder does.
    for (file, reference, channels) in [(TONE, TONE_REF, 2), (BURST, BURST_REF, 1)] {
        let (_, ch, samples) = decode_i16("fixture.qoa", file).unwrap();
        assert_eq!(ch, channels);
        assert_eq!(samples, s16(reference));
    }
}

#[test]
fn qoa_fixture_is_what_the_encoder_writes() {
    let files = [
        (
            "tone_stereo.qoa",
            TONE,
            encode_i16(44_100, 2, &tone_source()).unwrap(),
        ),
        (
            "burst_mono.qoa",
            BURST,
            encode_i16(22_050, 1, &burst_source()).unwrap(),
        ),
    ];
    for (name, fixture, encoded) in files {
        if std::env::var_os("ATLAS_WRITE_FIXTURES").is_some() {
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/formats/qoa/v1");
            std::fs::write(dir.join(name), &encoded).unwrap();
            continue;
        }
        assert_eq!(
            encoded, fixture,
            "{name}: the encoder changed; see make_codec_fixtures.py"
        );
    }
}

/// Signal-to-noise ratio of `got` against `want`, in dB.
fn snr_db(want: &[i16], got: &[i16]) -> f64 {
    let signal: f64 = want.iter().map(|&s| f64::from(s).powi(2)).sum();
    let noise: f64 = want
        .iter()
        .zip(got)
        .map(|(&a, &b)| (f64::from(a) - f64::from(b)).powi(2))
        .sum();
    10.0 * (signal / noise).log10()
}

#[test]
fn qoa_round_trip_within_bound() {
    let tone = tone_source();
    let (_, _, back) = decode_i16("t.qoa", &encode_i16(44_100, 2, &tone).unwrap()).unwrap();
    assert_eq!(back.len(), tone.len());
    let snr = snr_db(&tone, &back);
    assert!(snr > 50.0, "tone SNR {snr:.1} dB");

    // White noise is not predictable: 3 bits a sample give about 15.5 dB (measured), as any
    // QOA encoder. A full-scale square moves faster than the largest residual (7 * 2048 a
    // sample), so the burst itself is coarse; the predictor recovers within 100 samples after
    // it, and silence after it is silence.
    let burst = burst_source();
    let (_, _, back) = decode_i16("b.qoa", &encode_i16(22_050, 1, &burst).unwrap()).unwrap();
    let noise = snr_db(&burst[..2000], &back[..2000]);
    assert!(noise > 14.0, "noise SNR {noise:.1} dB");
    let after = snr_db(&burst[3100..4000], &back[3100..4000]);
    assert!(after > 14.0, "noise after the burst {after:.1} dB");
    assert!(back[4100..4499].iter().all(|s| s.abs() < 64));

    // Through the clip API: a clip encodes and decodes to the same length and layout.
    let samples: Vec<f32> = tone.iter().map(|&s| f32::from(s) / 32_768.0).collect();
    let clip = Clip::new(44_100, 2, samples).unwrap();
    let back = decode("t.qoa", &encode_qoa(&clip).unwrap()).unwrap();
    assert_eq!(
        (back.rate(), back.channels(), back.frames()),
        (44_100, 2, 6003)
    );
}

#[test]
fn bad_qoa_is_a_coded_error_never_a_panic() {
    let code = |bytes: &[u8]| decode("x.qoa", bytes).unwrap_err().code().to_string();
    // Cut inside the first frame, a frame header that names another channel count, and a frame
    // size that does not match its samples.
    assert_eq!(code(&TONE[..30]), "ATL-AUDIO-0009");
    let mut other = TONE.to_vec();
    other[8] = 3;
    assert_eq!(code(&other), "ATL-AUDIO-0012");
    let mut size = TONE.to_vec();
    size[14] ^= 0x10;
    assert_eq!(code(&size), "ATL-AUDIO-0009");
    // Fuzz-lite: every truncation and flips across the headers and slices.
    for file in [TONE, BURST] {
        for len in (0..file.len()).step_by(7) {
            if let Err(e) = decode_with_limit("x.qoa", &file[..len], 1 << 20) {
                assert!(e.code().to_string().starts_with("ATL-AUDIO-"), "{e}");
            }
        }
        for at in 0..file.len().min(200) {
            let mut bytes = file.to_vec();
            bytes[at] ^= 0x5a;
            if let Err(e) = decode_with_limit("x.qoa", &bytes, 1 << 20) {
                assert!(e.code().to_string().starts_with("ATL-AUDIO-"), "{e}");
            }
        }
    }
}
