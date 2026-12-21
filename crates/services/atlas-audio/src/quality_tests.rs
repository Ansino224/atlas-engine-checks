//! Sound quality of the mixer (L-audio-02): click-free ramps of gain, pan, position and pitch,
//! fades at start and stop, the band-limited resampler, resampling once at load, and a mix
//! that is the same in every thread and in a replay.

#![expect(clippy::float_cmp, reason = "the settled values are exact")]

use std::sync::Arc;

use atlas_math::Vec3;

use crate::ramp::{frame_value, frames_for_ms, Ramp};
use crate::{
    Bus, Clip, Emitter, Listener, Mixer, MixerConfig, PlayParams, Sound, VoiceId, FADE_MS, RAMP_MS,
};

const RATE: u32 = 48_000;
/// Error of a voice's resampler (pitch) on an in-band sine, against the ideal sine, in dB.
const VOICE_IN_BAND_DB: f64 = -80.0;
/// What is left of a tone that a voice's pitch moves above the output's Nyquist, in dB.
const VOICE_ALIAS_DB: f64 = -75.0;
/// Error of the resampler at load on an in-band sine, against the ideal sine, in dB.
const LOAD_IN_BAND_DB: f64 = -100.0;
/// What is left of a tone above the output's Nyquist after the resampler at load, in dB.
const LOAD_ALIAS_DB: f64 = -110.0;

fn mixer() -> Mixer {
    Mixer::new(MixerConfig::new(RATE)).unwrap()
}

/// A looping mono clip at `rate` that holds `value`.
fn dc(value: f32) -> Sound {
    Sound::Clip(Arc::new(
        Clip::new(RATE, 1, vec![value; RATE as usize]).unwrap(),
    ))
}

/// One second of a full-scale mono sine of `hz` at `rate`.
fn sine(rate: u32, hz: f64) -> Arc<Clip> {
    let samples = (0..rate)
        .map(|n| (std::f64::consts::TAU * hz * f64::from(n) / f64::from(rate)).sin() as f32)
        .collect();
    Arc::new(Clip::new(rate, 1, samples).unwrap())
}

fn render(mixer: &mut Mixer, n: usize) -> Vec<[f32; 2]> {
    let mut out = vec![0.0; n * 2];
    mixer.render(&mut out).unwrap();
    out.chunks(2).map(|f| [f[0], f[1]]).collect()
}

fn left_looping() -> PlayParams {
    PlayParams {
        pan: -1.0,
        looping: true,
        ..PlayParams::default()
    }
}

/// Checks that `values` move from about `from` to exactly `to` by at most `|to - from| / len`
/// per frame (plus rounding), and rest at `to` from the first sub-block edge after `len`
/// frames (a ramp is read at the edges of sub-blocks of 32 frames).
fn assert_ramps(values: &[f32], from: f32, to: f32, len: usize, what: &str) {
    let rest = len.div_ceil(crate::ramp::SUB_FRAMES) * crate::ramp::SUB_FRAMES;
    let slope = (to - from).abs() / len as f32;
    let mut previous = from;
    for (i, v) in values.iter().enumerate() {
        let jump = (v - previous).abs();
        assert!(
            jump <= slope * 1.001 + 1e-6,
            "{what}: frame {i} jumps by {jump} (slope {slope})"
        );
        let (lo, hi) = (from.min(to), from.max(to));
        assert!(*v >= lo && *v <= hi, "{what}: frame {i} is {v}");
        previous = *v;
    }
    assert!(
        values[rest..].iter().all(|v| *v == to),
        "{what}: rests at {to} after {rest} frames"
    );
}

#[test]
fn gain_change_ramps_without_a_step() {
    let ramp = frames_for_ms(RATE, RAMP_MS) as usize;
    let mut mixer = mixer();
    let id = mixer.play(dc(1.0), left_looping()).unwrap();
    render(&mut mixer, 1024);
    assert_eq!(render(&mut mixer, 1)[0], [1.0, 0.0]);
    mixer.set_gain(id, 0.0).unwrap();
    let out = render(&mut mixer, 1024);
    let left: Vec<f32> = out.iter().map(|f| f[0]).collect();
    assert!(left[0] > 0.9, "the change does not jump: {}", left[0]);
    assert_ramps(&left, 1.0, 0.0, ramp, "down");
    mixer.set_gain(id, 0.5).unwrap();
    let left: Vec<f32> = render(&mut mixer, 1024).iter().map(|f| f[0]).collect();
    assert_ramps(&left, 0.0, 0.5, ramp, "up");
    // The bus gains ramp too.
    mixer.set_bus_gain(Bus::Effects, 0.0).unwrap();
    let left: Vec<f32> = render(&mut mixer, 1024).iter().map(|f| f[0]).collect();
    assert_ramps(&left, 0.5, 0.0, ramp, "bus");
}

#[test]
fn pan_change_ramps_without_a_step() {
    let ramp = frames_for_ms(RATE, RAMP_MS) as usize;
    let mut mixer = mixer();
    let id = mixer.play(dc(1.0), left_looping()).unwrap();
    render(&mut mixer, 1024);
    mixer.set_pan(id, 1.0).unwrap();
    let out = render(&mut mixer, 1024);
    let left: Vec<f32> = out.iter().map(|f| f[0]).collect();
    let right: Vec<f32> = out.iter().map(|f| f[1]).collect();
    assert_ramps(&left, 1.0, 0.0, ramp, "left");
    assert_ramps(&right, 0.0, 1.0, ramp, "right");
    // An emitter that jumps from the left to the right of the listener moves smoothly.
    let mut mixer = mixer_with_listener();
    let at = |x| Emitter {
        position: Vec3::new(x, 0.0, 0.0),
        min_distance: 4.0,
        range: 20.0,
    };
    let params = PlayParams {
        looping: true,
        emitter: Some(at(-2.0)),
        ..PlayParams::default()
    };
    let id = mixer.play(dc(1.0), params).unwrap();
    let settled = render(&mut mixer, 1024)[1023];
    assert_eq!(settled[1], 0.0, "hard left");
    mixer
        .set_emitter_position(id, Vec3::new(2.0, 0.0, 0.0))
        .unwrap();
    let out = render(&mut mixer, 1024);
    let left: Vec<f32> = out.iter().map(|f| f[0]).collect();
    let right: Vec<f32> = out.iter().map(|f| f[1]).collect();
    assert_ramps(&left, settled[0], 0.0, ramp, "emitter left");
    assert_ramps(&right, 0.0, settled[0], ramp, "emitter right");
}

fn mixer_with_listener() -> Mixer {
    let mut mixer = mixer();
    mixer.set_listener(Listener::default());
    mixer
}

#[test]
fn start_and_stop_ramp_in_and_out() {
    let fade = frames_for_ms(RATE, FADE_MS) as usize;
    let mut mixer = mixer();
    let id = mixer.play(dc(1.0), left_looping()).unwrap();
    let left: Vec<f32> = render(&mut mixer, 1024).iter().map(|f| f[0]).collect();
    assert_eq!(left[0], 0.0, "a voice starts from silence");
    assert_ramps(&left, 0.0, 1.0, fade, "fade in");
    assert!(mixer.stop(id));
    assert!(!mixer.is_playing(id), "a stopped voice is gone at once");
    assert_eq!(mixer.stats().playing, 0);
    let left: Vec<f32> = render(&mut mixer, 1024).iter().map(|f| f[0]).collect();
    assert!(left[0] > 0.9, "the stop does not jump: {}", left[0]);
    assert_ramps(&left, 1.0, 0.0, fade, "fade out");
    // A voice stopped before it was ever heard is silent at once.
    let id = mixer.play(dc(1.0), left_looping()).unwrap();
    assert!(mixer.stop(id));
    assert!(render(&mut mixer, 256).iter().all(|f| *f == [0.0, 0.0]));
    // A virtual voice that becomes real fades in; a real one that becomes virtual fades out.
    let mut config = MixerConfig::new(RATE);
    config.max_real_voices = 1;
    let mut mixer = Mixer::new(config).unwrap();
    let half = PlayParams {
        gain: 0.5,
        ..left_looping()
    };
    let quiet = mixer.play(dc(1.0), half).unwrap();
    render(&mut mixer, 1024);
    let loud = PlayParams {
        pan: 1.0,
        looping: true,
        ..PlayParams::default()
    };
    let loud = mixer.play(dc(1.0), loud).unwrap();
    let out = render(&mut mixer, 1024);
    let left: Vec<f32> = out.iter().map(|f| f[0]).collect();
    assert_eq!(mixer.is_virtual(quiet), Some(true));
    assert_ramps(&left, 0.5, 0.0, fade, "demoted");
    assert!(mixer.stop(loud));
    let left: Vec<f32> = render(&mut mixer, 1024).iter().map(|f| f[0]).collect();
    assert_ramps(&left, 0.0, 0.5, fade, "promoted");
}

#[test]
fn pitch_change_ramps() {
    let ramp = f64::from(frames_for_ms(RATE, RAMP_MS));
    let sub = 32;
    let mut mixer = mixer();
    let id = mixer.play(dc(0.5), left_looping()).unwrap();
    render(&mut mixer, 256);
    assert_eq!(mixer.position(id), Some(256.0));
    mixer.set_pitch(id, 2.0).unwrap();
    let mut moves = Vec::new();
    let mut at = mixer.position(id).unwrap();
    for _ in 0..16 {
        render(&mut mixer, sub);
        let now = mixer.position(id).unwrap();
        moves.push(now - at);
        at = now;
    }
    assert!(
        moves[0] > 32.0 && moves[0] < 64.0,
        "the first sub-block is on the ramp: {moves:?}"
    );
    assert!(moves.windows(2).all(|w| w[1] >= w[0]), "{moves:?}");
    assert!(moves.iter().all(|m| *m <= 64.0), "{moves:?}");
    let settled = (ramp / f64::from(sub as u32)).ceil() as usize;
    assert!(moves[settled..].iter().all(|m| *m == 64.0), "{moves:?}");
}

/// The level in dB of `error` against a full-scale sine.
fn db(error: &[f64]) -> f64 {
    let mean = error.iter().map(|e| e * e).sum::<f64>() / error.len() as f64;
    10.0 * (mean / 0.5).log10()
}

/// The left channel of `n` frames of `clip` played at `pitch` (looping, left only) by a mixer
/// at `rate`, after the first `skip` frames.
fn play_left(clip: Arc<Clip>, rate: u32, pitch: f32, n: usize, skip: usize) -> Vec<f64> {
    let mut mixer = Mixer::new(MixerConfig::new(rate)).unwrap();
    let params = PlayParams {
        pitch,
        ..left_looping()
    };
    mixer.play(Sound::Clip(clip), params).unwrap();
    render(&mut mixer, n)[skip..]
        .iter()
        .map(|f| f64::from(f[0]))
        .collect()
}

#[test]
fn resampler_aliasing_is_below_the_bound() {
    let (n, skip) = (8192, 1024);
    let ideal = |rate: u32, hz: f64| {
        move |i: usize| (std::f64::consts::TAU * hz * (i + skip) as f64 / f64::from(rate)).sin()
    };
    // A voice's pitch (1 kHz at 1.5): the sine at 1.5 kHz.
    let out = play_left(sine(RATE, 1000.0), RATE, 1.5, n, skip);
    let want = ideal(RATE, 1500.0);
    let error: Vec<f64> = out.iter().enumerate().map(|(i, s)| s - want(i)).collect();
    let voice_in_band = db(&error);
    // A voice's pitch that moves 18 kHz to 36 kHz, above the 24 kHz Nyquist: filtered out.
    let voice_alias = db(&play_left(sine(RATE, 18_000.0), RATE, 2.0, n, skip));
    // At load: 1 kHz at 44.1 kHz played at 48 kHz.
    let out = play_left(sine(44_100, 1000.0), RATE, 1.0, n, skip);
    let want = ideal(RATE, 1000.0);
    let error: Vec<f64> = out.iter().enumerate().map(|(i, s)| s - want(i)).collect();
    let load_in_band = db(&error);
    // At load: 20 kHz at 48 kHz played at 16 kHz (Nyquist 8 kHz): filtered out.
    let load_alias = db(&play_left(sine(RATE, 20_000.0), 16_000, 1.0, n, skip));
    eprintln!(
        "voice in band {voice_in_band:.1} dB, voice alias {voice_alias:.1} dB, load in band \
         {load_in_band:.1} dB, load alias {load_alias:.1} dB"
    );
    assert!(voice_in_band < VOICE_IN_BAND_DB, "{voice_in_band} dB");
    assert!(voice_alias < VOICE_ALIAS_DB, "{voice_alias} dB");
    assert!(load_in_band < LOAD_IN_BAND_DB, "{load_in_band} dB");
    assert!(load_alias < LOAD_ALIAS_DB, "{load_alias} dB");
}

#[test]
fn source_at_another_rate_is_resampled_once_at_load() {
    let clip = sine(44_100, 1000.0);
    let mut mixer = mixer();
    mixer.preload(&clip, false);
    assert_eq!(mixer.resamples(), 1);
    let ids: Vec<VoiceId> = (0..3)
        .map(|_| {
            let params = PlayParams {
                pan: -1.0,
                ..PlayParams::default()
            };
            mixer.play(Sound::Clip(Arc::clone(&clip)), params).unwrap()
        })
        .collect();
    assert_eq!(
        mixer.resamples(),
        1,
        "three voices share one resampled clip"
    );
    render(&mut mixer, 1000);
    for id in &ids {
        assert_eq!(
            mixer.position(*id),
            Some(1000.0),
            "a voice reads the resampled clip frame by frame"
        );
    }
    // A looping play needs the version whose ends join; a second play reuses it.
    let looping = PlayParams {
        looping: true,
        ..PlayParams::default()
    };
    mixer
        .play(Sound::Clip(Arc::clone(&clip)), looping.clone())
        .unwrap();
    mixer.play(Sound::Clip(Arc::clone(&clip)), looping).unwrap();
    assert_eq!(mixer.resamples(), 2);
    // At the clip's own rate nothing is resampled.
    mixer.set_sample_rate(44_100).unwrap();
    let id = mixer
        .play(Sound::Clip(Arc::clone(&clip)), PlayParams::default())
        .unwrap();
    render(&mut mixer, 100);
    assert_eq!(mixer.position(id), Some(100.0));
    assert_eq!(mixer.resamples(), 2);
}

#[test]
fn a_looping_clip_resampled_at_load_joins_its_ends() {
    // 441 whole periods of 441 Hz in one second at 44.1 kHz: looped, it is one endless sine.
    let mut mixer = mixer();
    mixer
        .play(Sound::Clip(sine(44_100, 441.0)), left_looping())
        .unwrap();
    let out = render(&mut mixer, 48_512);
    let worst = (47_744..48_512)
        .map(|n| {
            let want = (std::f64::consts::TAU * 441.0 * n as f64 / f64::from(RATE)).sin();
            (f64::from(out[n][0]) - want).abs()
        })
        .fold(0.0, f64::max);
    assert!(worst < 1e-4, "the loop point is heard: {worst}");
}

/// A scene with every kind of change: a clip at another rate, a spatial voice that moves, gain,
/// pan and pitch changes, a stop, and blocks of several sizes.
fn scene() -> Vec<u32> {
    let mut config = MixerConfig::new(RATE);
    config.max_real_voices = 3;
    let mut mixer = Mixer::new(config).unwrap();
    let tone = sine(44_100, 440.0);
    let music = mixer
        .play(Sound::Clip(Arc::clone(&tone)), left_looping())
        .unwrap();
    let spatial = PlayParams {
        looping: true,
        emitter: Some(Emitter {
            position: Vec3::new(-3.0, 0.0, -1.0),
            min_distance: 1.0,
            range: 30.0,
        }),
        ..PlayParams::default()
    };
    let moving = mixer.play(Sound::Clip(sine(RATE, 300.0)), spatial).unwrap();
    let others: Vec<VoiceId> = (0..4)
        .map(|i| {
            let params = PlayParams {
                gain: 0.1 * f32::from(i as u8),
                pitch: 0.75 + 0.25 * f32::from(i as u8),
                looping: true,
                ..PlayParams::default()
            };
            mixer.play(Sound::Clip(Arc::clone(&tone)), params).unwrap()
        })
        .collect();
    let mut out = Vec::new();
    for step in 0..24_u8 {
        let x = f64::from(step) * 0.5 - 3.0;
        mixer
            .set_emitter_position(moving, Vec3::new(x, 0.0, -1.0))
            .unwrap();
        mixer.set_gain(music, 1.0 - f32::from(step) / 30.0).unwrap();
        mixer
            .set_pitch(
                others[1 + usize::from(step) % 3],
                0.5 + f32::from(step) / 16.0,
            )
            .unwrap();
        mixer
            .set_pan(
                others[1 + usize::from(step + 1) % 3],
                f32::from(step % 3) - 1.0,
            )
            .unwrap();
        if step == 12 {
            assert!(mixer.stop(others[0]));
        }
        let mut block = vec![0.0; 2 * (37 + usize::from(step) * 23)];
        mixer.render(&mut block).unwrap();
        out.extend(block.iter().map(|s| s.to_bits()));
    }
    out
}

#[test]
fn mix_is_identical_across_threads_and_in_replay() {
    let reference = scene();
    assert!(reference.iter().any(|s| f32::from_bits(*s).abs() > 0.1));
    assert_eq!(scene(), reference, "a replay mixes the same bits");
    for threads in [2, 4, 8] {
        let runs: Vec<_> = (0..threads).map(|_| std::thread::spawn(scene)).collect();
        for run in runs {
            assert_eq!(run.join().unwrap(), reference, "{threads} threads");
        }
    }
}

#[test]
fn prop_ramp_never_overshoots_its_ends() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |n: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) % n
    };
    for case in 0..2000 {
        let start = next(4001) as f64 / 1000.0 - 2.0;
        let mut ramp = Ramp::at(start);
        let (mut from, mut to, mut len, mut since) = (start, start, 0_u32, 0_u32);
        for _ in 0..40 {
            if next(4) == 0 {
                let target = next(4001) as f64 / 1000.0 - 2.0;
                let frames = 1 + next(1000) as u32;
                // The same target keeps the ramp that runs.
                if target.to_bits() != ramp.target().to_bits() {
                    (from, to, len, since) = (ramp.value(), target, frames, 0);
                }
                ramp.set(target, frames);
            }
            let frames = 1 + next(64) as usize;
            let (a, b) = ramp.advance(frames);
            since = since.saturating_add(frames as u32);
            let (lo, hi) = (from.min(to), from.max(to));
            for v in [a, b] {
                assert!(v >= lo && v <= hi, "case {case}: {v} outside {lo} to {hi}");
            }
            if since >= len {
                assert_eq!(b, to, "case {case}: rests at the end");
            }
            let (fa, fb) = (a as f32, b as f32);
            for i in 0..frames {
                let v = frame_value(fa, fb, i, frames);
                assert!(
                    v >= fa.min(fb) && v <= fa.max(fb),
                    "case {case}: frame {i} is {v} between {fa} and {fb}"
                );
            }
        }
    }
}
