//! The import settings of a sound: each one's formula, the order of them, and what does not fit.

#![expect(clippy::float_cmp, reason = "the values are exact")]

use crate::{Clip, LoadType, SoundSettings, StoredAs, AUTO_DECODED_BYTES};

const RATE: u32 = 8_000;

/// A stereo ramp: frame `n` is `n / 1000` left and its negative half right.
fn ramp(frames: u16) -> Clip {
    let samples = (0..frames).flat_map(|n| {
        let left = f32::from(n) / 1000.0;
        [left, left * -0.5]
    });
    Clip::new(RATE, 2, samples.collect()).unwrap()
}

fn applied(settings: &SoundSettings, clip: &Clip) -> Clip {
    settings.apply("a.wav", clip).unwrap()
}

/// The left channel.
fn left(clip: &Clip) -> Vec<f32> {
    let channels = usize::from(clip.channels());
    clip.samples().iter().step_by(channels).copied().collect()
}

#[test]
fn each_setting_changes_the_samples_as_its_formula_says() {
    let clip = ramp(800);
    let whole = SoundSettings::default();
    assert_eq!(applied(&whole, &clip), clip, "the defaults change nothing");

    let louder = SoundSettings {
        gain_db: 20.0,
        ..whole.clone()
    };
    for (a, b) in clip.samples().iter().zip(applied(&louder, &clip).samples()) {
        assert!((b - a * 10.0).abs() < 1e-5, "{a} {b}");
    }
    let quieter = SoundSettings {
        gain_db: -60.0,
        ..whole.clone()
    };
    let last = applied(&quieter, &clip).samples()[1598];
    assert!((last - 0.000_799).abs() < 1e-8, "{last}");

    // A frame is 0.125 ms: 0.01 s is the frame 80, 0.05 s the frame 400, which is not kept.
    let part = SoundSettings {
        trim: Some([0.01, 0.05]),
        ..whole.clone()
    };
    let kept = applied(&part, &clip);
    assert_eq!(kept.frames(), 320);
    assert_eq!(kept.samples(), &clip.samples()[160..800]);

    let faded = SoundSettings {
        fade_in: 0.01,
        fade_out: 0.02,
        ..whole.clone()
    };
    let flat = Clip::new(RATE, 1, vec![0.5; 800]).unwrap();
    let out = applied(&faded, &flat);
    let at = |n: usize| out.samples()[n];
    assert_eq!((at(0), at(40), at(80), at(400)), (0.0, 0.25, 0.5, 0.5));
    assert_eq!((at(639), at(719), at(799)), (0.5, 0.25, 0.0));

    let mono = SoundSettings {
        force_mono: true,
        ..whole.clone()
    };
    let out = applied(&mono, &clip);
    assert_eq!((out.channels(), out.frames()), (1, 800));
    assert_eq!(out.samples()[400], (0.4 - 0.2) * 0.5);

    let looped = SoundSettings {
        loop_points: Some([100, 300]),
        ..whole
    };
    let out = applied(&looped, &clip);
    assert_eq!(out.loop_points(), Some([100, 300]));
    assert_eq!(out.samples(), clip.samples());
}

#[test]
fn the_trim_comes_before_the_fades_and_moves_the_loop() {
    let settings = SoundSettings {
        gain_db: 20.0,
        trim: Some([0.0125, 0.0625]),
        fade_in: 0.0125,
        loop_points: Some([150, 500]),
        force_mono: true,
        ..SoundSettings::default()
    };
    let out = applied(&settings, &ramp(800));
    assert_eq!((out.frames(), out.channels()), (400, 1));
    assert_eq!(out.loop_points(), Some([50, 400]));
    // Frame 50 is frame 150 of the source: 0.15 and -0.075, half way in.
    assert!((out.samples()[50] - 0.0375 * 10.0 * 0.5).abs() < 1e-5);
}

#[test]
fn a_setting_that_does_not_fit_the_sound_is_refused() {
    let whole = SoundSettings::default();
    let trimmed = |start, end| SoundSettings {
        trim: Some([start, end]),
        ..whole.clone()
    };
    let faded = |fade_in, fade_out| SoundSettings {
        fade_in,
        fade_out,
        ..whole.clone()
    };
    let looped = |start, end| SoundSettings {
        loop_points: Some([start, end]),
        trim: Some([0.0125, 0.0875]),
        ..whole.clone()
    };
    let gain = |gain_db| SoundSettings {
        gain_db,
        ..whole.clone()
    };
    let clip = ramp(800);
    for good in [
        trimmed(0.0, 0.1),
        faded(0.04, 0.06),
        looped(100, 700),
        gain(-60.0),
        gain(24.0),
    ] {
        assert!(good.apply("a.wav", &clip).is_ok(), "{good:?}");
    }
    for (bad, reason) in [
        (trimmed(0.0, 0.100_125), "after the sound"),
        (trimmed(0.05, 0.05), "the start first"),
        (trimmed(0.05, 0.050_01), "no frame"),
        (trimmed(-0.1, 0.05), "seconds"),
        (trimmed(0.0, f64::NAN), "seconds"),
        (faded(0.04, 0.060_125), "longer than the sound"),
        (faded(-0.01, 0.0), "0 to 86400"),
        (faded(0.0, f64::INFINITY), "0 to 86400"),
        (faded(86_400.1, 0.0), "0 to 86400"),
        (looped(99, 700), "kept sound"),
        (looped(100, 701), "kept sound"),
        (looped(300, 300), "the start first"),
        (gain(-60.1), "-60 to 24"),
        (gain(24.1), "-60 to 24"),
        (gain(f64::NAN), "-60 to 24"),
    ] {
        let error = bad.apply("a.wav", &clip).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-AUDIO-0014", "{bad:?}");
        let text = error.to_string();
        assert!(text.contains(reason) && text.contains("a.wav"), "{text}");
    }
}

#[test]
fn auto_decodes_up_to_one_mib() {
    let auto = SoundSettings::default();
    assert_eq!(auto.load_of(AUTO_DECODED_BYTES), LoadType::Decoded);
    assert_eq!(auto.load_of(AUTO_DECODED_BYTES + 1), LoadType::Streamed);
    for load in [LoadType::Decoded, LoadType::Compressed, LoadType::Streamed] {
        let named = SoundSettings {
            load,
            ..SoundSettings::default()
        };
        assert_eq!((named.load_of(0), named.load_of(u64::MAX)), (load, load));
    }
}

#[test]
fn what_is_kept_and_how_changes_no_sample() {
    let kept = SoundSettings {
        loop_points: Some([1, 2]),
        load: LoadType::Streamed,
        encoding: StoredAs::Pcm16,
        ..SoundSettings::default()
    };
    assert!(!kept.changes_samples());
    for change in [
        SoundSettings {
            gain_db: -0.1,
            ..kept.clone()
        },
        SoundSettings {
            trim: Some([0.0, 1.0]),
            ..kept.clone()
        },
        SoundSettings {
            fade_in: 0.1,
            ..kept.clone()
        },
        SoundSettings {
            fade_out: 0.1,
            ..kept.clone()
        },
        SoundSettings {
            force_mono: true,
            ..kept.clone()
        },
    ] {
        assert!(change.changes_samples(), "{change:?}");
    }
}

#[test]
fn loop_points_are_inside_the_clip() {
    let clip = ramp(10);
    assert_eq!(clip.loop_points(), None);
    let looped = clip.clone().with_loop([0, 10]).unwrap();
    assert_eq!(looped.loop_points(), Some([0, 10]));
    for bad in [[3, 3], [4, 3], [3, 11]] {
        let error = clip.clone().with_loop(bad).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-AUDIO-0003", "{bad:?}");
    }
}

/// A fade never makes a sample larger, the trim keeps what it says and the fades fit or are
/// refused.
#[test]
fn settings_keep_their_laws() {
    let seconds = |frames: u64| f64::from(frames as u32) / f64::from(RATE);
    let clip = ramp(800);
    let source = left(&clip);
    for n in 0..500_u64 {
        let (start, length) = (n * 7 % 400, 1 + n * 13 % 400);
        let (fade_in, fade_out) = (n * 3 % 200, n * 11 % 200);
        let settings = SoundSettings {
            trim: Some([seconds(start), seconds(start + length)]),
            fade_in: seconds(fade_in),
            fade_out: seconds(fade_out),
            ..SoundSettings::default()
        };
        let fits = fade_in + fade_out <= length;
        let out = settings.apply("a.wav", &clip);
        assert_eq!(out.is_ok(), fits, "{settings:?}");
        let Ok(out) = out else { continue };
        assert_eq!(out.frames(), length);
        for (n, sample) in left(&out).into_iter().enumerate() {
            assert!(sample.abs() <= source[start as usize + n].abs());
        }
        assert_eq!(settings.apply("a.wav", &clip).unwrap(), out);
    }
}
