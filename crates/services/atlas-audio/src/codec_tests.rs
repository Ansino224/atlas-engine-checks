//! The decoders behind one trait (AU-P3): the other PCM widths of WAV, IMA ADPCM against an
//! independent decoder (`FFmpeg`), the format found from the bytes, and fuzz-lite of every reader
//! (truncations and byte flips are coded errors, never a panic, with bounded memory).

use crate::{decode, decode_with_limit, open_decoder, Clip, Decoder, SoundFormat};

const PCM8: &[u8] = include_bytes!("../tests/data/pcm8_mono.wav");
const PCM24: &[u8] = include_bytes!("../tests/data/pcm24_stereo.wav");
const PCM32: &[u8] = include_bytes!("../tests/data/pcm32_mono_extensible.wav");
const ADPCM_MONO: &[u8] = include_bytes!("../tests/data/tone_ima_adpcm_mono.wav");
const ADPCM_MONO_REF: &[u8] = include_bytes!("../tests/data/tone_ima_adpcm_mono.s16");
const ADPCM_STEREO: &[u8] = include_bytes!("../tests/data/chord_ima_adpcm_stereo.wav");
const ADPCM_STEREO_REF: &[u8] = include_bytes!("../tests/data/chord_ima_adpcm_stereo.s16");
const QOA: &[u8] = include_bytes!("../tests/fixtures/formats/qoa/v1/tone_stereo.qoa");
const OGG: &[u8] = include_bytes!("../tests/data/sweep_mono.ogg");

fn code<T: std::fmt::Debug>(result: crate::Result<T>) -> String {
    result.unwrap_err().code().to_string()
}

fn s16(bytes: &[u8]) -> Vec<i16> {
    bytes
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect()
}

#[test]
fn wav_8_24_32_bit_integer_decode() {
    let clip = decode("pcm8_mono.wav", PCM8).unwrap();
    assert_eq!((clip.rate(), clip.channels(), clip.frames()), (8000, 1, 5));
    let expected = [0u8, 128, 255, 1, 127].map(|v| (f32::from(v) - 128.0) / 128.0);
    assert_eq!(clip.samples(), &expected);

    let clip = decode("pcm24_stereo.wav", PCM24).unwrap();
    assert_eq!((clip.rate(), clip.channels(), clip.frames()), (44100, 2, 3));
    let expected =
        [0, 4_194_304, -8_388_608, 8_388_607, -1, 1].map(|v: i32| v as f32 / 8_388_608.0);
    assert_eq!(clip.samples(), &expected);

    let clip = decode("pcm32_mono_extensible.wav", PCM32).unwrap();
    assert_eq!((clip.rate(), clip.channels(), clip.frames()), (48000, 1, 5));
    let expected = [0, 1_073_741_824, i32::MIN, i32::MAX, -1].map(|v| v as f32 / 2_147_483_648.0);
    assert_eq!(clip.samples(), &expected);
    // Every sample is in [-1, 1].
    assert!(clip.samples().iter().all(|s| (-1.0..=1.0).contains(s)));
}

#[test]
fn ima_adpcm_matches_the_independent_decoder() {
    for (wav, reference, channels) in [
        (ADPCM_MONO, ADPCM_MONO_REF, 1u16),
        (ADPCM_STEREO, ADPCM_STEREO_REF, 2),
    ] {
        let clip = decode("adpcm.wav", wav).unwrap();
        assert_eq!(clip.channels(), channels);
        let reference = s16(reference);
        // FFmpeg decodes whole blocks; the fact chunk says how many frames are sound.
        let n = clip.samples().len();
        assert!(n <= reference.len() && n + 2048 * 2 > reference.len());
        for (i, (got, want)) in clip.samples().iter().zip(&reference).enumerate() {
            assert_eq!(
                got.to_bits(),
                (f32::from(*want) / 32_768.0).to_bits(),
                "sample {i}"
            );
        }
    }
    let mono = decode("tone.wav", ADPCM_MONO).unwrap();
    assert_eq!((mono.rate(), mono.frames()), (16000, 4000));
}

#[test]
fn decode_finds_the_format_from_the_bytes() {
    assert_eq!(SoundFormat::detect(PCM8), Some(SoundFormat::Wav));
    assert_eq!(SoundFormat::detect(QOA), Some(SoundFormat::Qoa));
    assert_eq!(SoundFormat::detect(OGG), Some(SoundFormat::OggVorbis));
    assert_eq!(SoundFormat::detect(b"fLaC\0\0"), None);
    // QOA decodes through the same entry as WAV.
    let clip = decode("tone_stereo.qoa", QOA).unwrap();
    assert_eq!(clip.channels(), 2);
    // Known formats that are not decoded are named, not called damaged WAV files.
    assert_eq!(code(decode("x.flac", b"fLaC\0\0\0\x22")), "ATL-AUDIO-0012");
    assert_eq!(
        code(decode("x.mp3", b"ID3\x04\0\0\0\0\0\0")),
        "ATL-AUDIO-0012"
    );
    // A file that is nothing known reads as a damaged WAV file, as before.
    assert_eq!(code(decode("x", b"")), "ATL-AUDIO-0001");
}

/// Decodes all of `decoder` through the trait, `max` frames at most.
fn drain(decoder: &mut dyn Decoder) -> Vec<f32> {
    let mut out = Vec::new();
    while decoder.decode_next(&mut out).unwrap() > 0 {}
    out
}

#[test]
fn decoders_share_one_trait_and_rewind() {
    let mut files: Vec<(&str, &[u8])> =
        vec![("a.wav", PCM24), ("b.wav", ADPCM_STEREO), ("c.qoa", QOA)];
    if cfg!(feature = "vorbis") {
        files.push(("d.ogg", OGG));
    }
    for (name, bytes) in files {
        let whole = decode(name, bytes).unwrap();
        let mut decoder = open_decoder(name, bytes).unwrap();
        assert_eq!(
            (decoder.rate(), decoder.channels()),
            (whole.rate(), whole.channels())
        );
        let first = drain(decoder.as_mut());
        assert_eq!(first, whole.samples(), "{name}");
        if let Some(frames) = decoder.frames() {
            assert_eq!(frames, whole.frames(), "{name}");
        }
        decoder.rewind().unwrap();
        assert_eq!(drain(decoder.as_mut()), first, "{name} after rewind");
    }
}

#[test]
fn a_decode_limit_bounds_the_output() {
    let clip = decode_with_limit("b.wav", ADPCM_STEREO, 100);
    assert_eq!(code(clip), "ATL-AUDIO-0012");
    let clip: Clip = decode_with_limit("b.wav", ADPCM_STEREO, 1 << 20).unwrap();
    assert!(clip.frames() > 100);
}

/// xorshift32, a fixed stream of flips.
fn next(state: &mut u32) -> u32 {
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    *state
}

#[test]
fn readers_never_panic_on_damaged_files() {
    let mut files: Vec<&[u8]> = vec![PCM8, PCM24, PCM32, ADPCM_MONO, ADPCM_STEREO, QOA];
    if cfg!(feature = "vorbis") {
        files.push(OGG);
    }
    for valid in files {
        let step = (valid.len() / 300).max(1);
        for len in (0..valid.len()).step_by(step) {
            if let Err(e) = decode_with_limit("x", &valid[..len], 1 << 20) {
                assert!(e.code().to_string().starts_with("ATL-AUDIO-"), "{e}");
            }
        }
        let mut state = 0x2545_f491_u32;
        for _ in 0..400 {
            let mut bytes = valid.to_vec();
            let at = next(&mut state) as usize % bytes.len();
            bytes[at] ^= (next(&mut state) & 0xff) as u8 | 1;
            if let Err(e) = decode_with_limit("x", &bytes, 1 << 20) {
                assert!(e.code().to_string().starts_with("ATL-AUDIO-"), "{e}");
            }
        }
    }
}
