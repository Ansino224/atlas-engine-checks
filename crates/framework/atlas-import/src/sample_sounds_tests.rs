//! The sounds of the sample `samples/third-person` (TP-2): a step and an impact, written by the
//! generator below with integer maths only (so the bytes are the same on every target and in the
//! `f32` and `f64` builds), pinned by fingerprint and equal to the checked-in WAV files.

use crate::gltf::mannequin_tests::check_sample_file;
use crate::gltf::testkit::fnv;

/// The fingerprints of the generator's output; they change only on purpose (regenerate the files
/// with `ATLAS_UPDATE_GOLDEN=1` and listen to them).
const STEP_FNV: u64 = 5_063_530_331_000_688_305;
const IMPACT_FNV: u64 = 16_623_899_620_973_702_540;

/// Frames a second.
const RATE: i64 = 44_100;
/// Frames of the fade-in (1 ms), so a sound never starts with a click.
const ATTACK: i64 = 44;

/// One generated sound: a triangle tone gliding from `from_hz` to `to_hz` mixed with white noise
/// through a one-pole low-pass (a larger `smooth` is darker), under a quadratic decay.
struct Voice {
    frames: i64,
    seed: u32,
    from_hz: i64,
    to_hz: i64,
    smooth: i64,
    /// The share of noise in the mix, in percent.
    noise: i64,
    /// The level, in percent of full scale.
    gain: i64,
}

impl Voice {
    /// The sound as a 16-bit mono WAV file.
    fn wav(&self) -> Vec<u8> {
        let mut data = Vec::with_capacity(2 * self.frames as usize);
        let (mut state, mut low, mut phase) = (self.seed, 0_i64, 0_i64);
        for n in 0..self.frames {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let white = i64::from(state >> 16) - 32_768;
            low += (white - low) / self.smooth;
            let hz = self.from_hz + (self.to_hz - self.from_hz) * n / self.frames;
            phase = (phase + hz * 65_536 / RATE) % 65_536;
            let tone = if phase < 32_768 {
                phase * 2 - 32_768
            } else {
                98_304 - phase * 2
            };
            let mix = (low * self.noise + tone * (100 - self.noise)) / 100;
            let left = self.frames - n;
            let decayed = mix * left * left / (self.frames * self.frames);
            let sample = decayed * n.min(ATTACK) / ATTACK * self.gain / 100;
            let sample = i16::try_from(sample.clamp(-32_768, 32_767)).unwrap();
            data.extend_from_slice(&sample.to_le_bytes());
        }
        let size = u32::try_from(data.len()).unwrap();
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&(36 + size).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16_u32.to_le_bytes());
        out.extend_from_slice(&[1, 0, 1, 0]); // PCM, one channel
        let rate = u32::try_from(RATE).unwrap();
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(2 * rate).to_le_bytes());
        out.extend_from_slice(&[2, 0, 16, 0]); // two bytes a frame, 16 bits a sample
        out.extend_from_slice(b"data");
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&data);
        out
    }
}

/// The step: a short scuff, mostly filtered noise (0.1 s).
fn step_wav() -> Vec<u8> {
    Voice {
        frames: 4_410,
        seed: 0x5eed_0001,
        from_hz: 140,
        to_hz: 90,
        smooth: 3,
        noise: 70,
        gain: 70,
    }
    .wav()
}

/// The impact: a low thump falling in pitch, with a burst of dark noise (0.25 s).
fn impact_wav() -> Vec<u8> {
    Voice {
        frames: 11_025,
        seed: 0x5eed_0002,
        from_hz: 90,
        to_hz: 40,
        smooth: 8,
        noise: 35,
        gain: 85,
    }
    .wav()
}

#[test]
fn sample_sounds_are_byte_stable() {
    let sounds = [
        ("sounds/step.wav", step_wav(), step_wav(), STEP_FNV, 4_410),
        (
            "sounds/impact.wav",
            impact_wav(),
            impact_wav(),
            IMPACT_FNV,
            11_025,
        ),
    ];
    for (name, bytes, again, pinned, frames) in sounds {
        assert_eq!(bytes, again, "{name}: the generator is a pure function");
        assert_eq!(&bytes[..4], b"RIFF", "{name}");
        assert_eq!(bytes.len() as u64, 44 + 2 * frames, "{name}: 16-bit mono");
        assert_eq!(fnv(&bytes), pinned, "{name}");
        check_sample_file(name, &bytes);
        #[cfg(feature = "audio")]
        {
            let clip = atlas_audio::decode(name, &bytes).unwrap();
            assert_eq!((clip.rate(), clip.channels()), (44_100, 1), "{name}");
            assert_eq!(clip.frames(), frames, "{name}");
            let peak = clip.samples().iter().fold(0.0_f32, |m, s| m.max(s.abs()));
            assert!(peak > 0.25 && peak < 0.9, "{name}: peak {peak}");
            let first = clip.samples()[0];
            assert!(first.abs() < 1e-6, "{name}: it fades in, no click");
            let tail = &clip.samples()[clip.samples().len() - 8..];
            assert!(tail.iter().all(|s| s.abs() < 0.01), "{name}: it fades out");
        }
    }
}
