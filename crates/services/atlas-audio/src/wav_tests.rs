//! The WAV reader: exact samples of the fixtures, coded errors for every damaged file (fuzz-lite:
//! every truncation and byte flips across the header), and streaming that reads a long sound a
//! chunk at a time.

use std::io::{Cursor, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use crate::{decode, Bus, Mixer, MixerConfig, PlayParams, Sound, WavStream};

const PCM16_STEREO: &[u8] = include_bytes!("../tests/data/pcm16_stereo.wav");
const F32_MONO: &[u8] = include_bytes!("../tests/data/f32_mono_extensible.wav");
const TONE: &[u8] = include_bytes!("../tests/data/tone_pcm16_mono.wav");
const CHORD: &[u8] = include_bytes!("../tests/data/chord_f32_stereo.wav");

fn code(result: crate::Result<crate::Clip>) -> String {
    result.unwrap_err().code().to_string()
}

#[test]
fn wav_pcm16_and_float_decode_exactly() {
    let clip = decode("pcm16_stereo.wav", PCM16_STEREO).unwrap();
    assert_eq!((clip.rate(), clip.channels(), clip.frames()), (8000, 2, 3));
    let expected = [0, 16384, -32768, 32767, -1, 1].map(|v: i32| v as f32 / 32768.0);
    assert_eq!(clip.samples(), &expected);

    let clip = decode("f32_mono_extensible.wav", F32_MONO).unwrap();
    assert_eq!((clip.rate(), clip.channels(), clip.frames()), (11025, 1, 5));
    assert_eq!(clip.samples(), &[0.0, 0.5, -1.0, 0.25, 1.0]);

    let clip = decode("tone_pcm16_mono.wav", TONE).unwrap();
    assert_eq!(
        (clip.rate(), clip.channels(), clip.frames()),
        (16000, 1, 1600)
    );
    let clip = decode("chord_f32_stereo.wav", CHORD).unwrap();
    assert_eq!(
        (clip.rate(), clip.channels(), clip.frames()),
        (22050, 2, 1102)
    );
}

/// `bytes` with the little-endian u16 at `at` replaced.
fn with_u16(bytes: &[u8], at: usize, value: u16) -> Vec<u8> {
    let mut out = bytes.to_vec();
    out[at..at + 2].copy_from_slice(&value.to_le_bytes());
    out
}

#[test]
fn bad_wav_is_a_coded_error_never_a_panic() {
    // Named cases: each is the right code.
    assert_eq!(code(decode("x", b"")), "ATL-AUDIO-0001");
    assert_eq!(code(decode("x", b"RIFX\0\0\0\0WAVE")), "ATL-AUDIO-0001");
    assert_eq!(code(decode("x", &PCM16_STEREO[..30])), "ATL-AUDIO-0001");
    // The fmt chunk of pcm16_stereo starts at 12: tag at 20, channels at 22, bits at 34.
    assert_eq!(
        code(decode("x", &with_u16(PCM16_STEREO, 20, 2))),
        "ATL-AUDIO-0002"
    );
    assert_eq!(
        code(decode("x", &with_u16(PCM16_STEREO, 22, 6))),
        "ATL-AUDIO-0002"
    );
    assert_eq!(
        code(decode("x", &with_u16(PCM16_STEREO, 34, 12))),
        "ATL-AUDIO-0002"
    );
    // A data chunk that claims more bytes than the file has.
    let mut long = PCM16_STEREO.to_vec();
    let data = long.len() - 12 - 4;
    long[data..data + 4].copy_from_slice(&1000u32.to_le_bytes());
    assert_eq!(code(decode("x", &long)), "ATL-AUDIO-0001");
    // A stream refuses it at open, not later in the middle of playing.
    let error = WavStream::open("x", Cursor::new(long)).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-AUDIO-0001");
    // A float sample that is not finite.
    let mut nan = F32_MONO.to_vec();
    let last = nan.len() - 4;
    nan[last..].copy_from_slice(&f32::NAN.to_le_bytes());
    assert_eq!(code(decode("x", &nan)), "ATL-AUDIO-0001");

    // Fuzz-lite: every truncation, and byte flips at every header position, of both formats.
    for valid in [PCM16_STEREO, F32_MONO] {
        for len in 0..valid.len() {
            if let Err(e) = decode("x", &valid[..len]) {
                assert!(e.code().to_string().starts_with("ATL-AUDIO-"), "{e}");
            }
            let _ = WavStream::open("x", Cursor::new(valid[..len].to_vec()));
        }
        let mut state = 0x2545_f491_u32;
        for at in 0..valid.len().min(80) {
            for _ in 0..8 {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                let mut bytes = valid.to_vec();
                bytes[at] ^= (state & 0xff) as u8 | 1;
                if let Err(e) = decode("x", &bytes) {
                    assert!(e.code().to_string().starts_with("ATL-AUDIO-"), "{e}");
                }
            }
        }
    }
}

/// A reader that counts the bytes read through it.
struct Counting {
    inner: Cursor<Vec<u8>>,
    read: Arc<AtomicUsize>,
}

impl Read for Counting {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read.fetch_add(n, Ordering::Relaxed);
        Ok(n)
    }
}

impl Seek for Counting {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(pos)
    }
}

/// A 16-bit mono WAV of `frames` frames of a ramp at `rate`.
fn long_wav(rate: u32, frames: usize) -> Vec<u8> {
    let data: Vec<u8> = (0..frames)
        .flat_map(|n| ((n * 37 % 65_536) as u16).to_le_bytes())
        .collect();
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    out
}

#[test]
fn streaming_plays_a_long_sound_without_loading_it_all() {
    let rate = 48_000;
    let bytes = long_wav(rate, rate as usize * 10);
    let read = Arc::new(AtomicUsize::new(0));
    let reader = Counting {
        inner: Cursor::new(bytes.clone()),
        read: Arc::clone(&read),
    };
    let stream = WavStream::open("long.wav", reader)
        .unwrap()
        .with_chunk_frames(1024);
    assert_eq!(stream.info().frames, u64::from(rate) * 10);

    let params = PlayParams {
        bus: Bus::Music,
        ..PlayParams::default()
    };
    let mut streamed = Mixer::new(MixerConfig::new(rate)).unwrap();
    streamed
        .play(Sound::Stream(stream), params.clone())
        .unwrap();
    let mut held = Mixer::new(MixerConfig::new(rate)).unwrap();
    let clip = Arc::new(decode("long.wav", &bytes).unwrap());
    held.play(Sound::Clip(clip), params).unwrap();

    // Half a second of output is the same sound as from the decoded clip...
    let mut a = vec![0.0; rate as usize];
    let mut b = vec![0.0; rate as usize];
    streamed.render(&mut a).unwrap();
    held.render(&mut b).unwrap();
    assert_eq!(a, b);
    // ...and only about that much of the ten-second file was read.
    let used = read.load(Ordering::Relaxed);
    assert!(
        used < bytes.len() / 10,
        "read {used} of {} bytes",
        bytes.len()
    );
}
