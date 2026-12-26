//! The mixer: sums of voices with gain and pan, the bus graph, the resampler and the voice
//! budget.

#![expect(
    clippy::float_cmp,
    reason = "the mixer's sums are exact for these values"
)]

use std::sync::Arc;

use crate::{Bus, Clip, Mixer, MixerConfig, PlayParams, Sound};

const RATE: u32 = 48_000;

/// A mono clip at the mixer rate that holds `value` for one second.
fn dc(value: f32) -> Sound {
    Sound::Clip(Arc::new(
        Clip::new(RATE, 1, vec![value; RATE as usize]).unwrap(),
    ))
}

fn frames(mixer: &mut Mixer, n: usize) -> Vec<[f32; 2]> {
    let mut out = vec![0.0; n * 2];
    mixer.render(&mut out).unwrap();
    out.chunks(2).map(|f| [f[0], f[1]]).collect()
}

/// Mixes past the fade-in of new voices and the ramps of changes (`FADE_MS`, `RAMP_MS`).
fn settle(mixer: &mut Mixer) {
    frames(mixer, 512);
}

#[test]
fn mixer_sums_voices_with_gain_and_pan() {
    let mut mixer = Mixer::new(MixerConfig::new(RATE)).unwrap();
    let left = PlayParams {
        gain: 0.5,
        pan: -1.0,
        ..PlayParams::default()
    };
    let right = PlayParams {
        gain: 1.0,
        pan: 1.0,
        ..PlayParams::default()
    };
    mixer.play(dc(0.25), left).unwrap();
    mixer.play(dc(0.5), right).unwrap();
    settle(&mut mixer);
    for frame in frames(&mut mixer, 300) {
        assert_eq!(frame, [0.125, 0.5]);
    }
    // A centred mono voice is at -3 dB on each side (constant power).
    let mut mixer = Mixer::new(MixerConfig::new(RATE)).unwrap();
    mixer.play(dc(1.0), PlayParams::default()).unwrap();
    settle(&mut mixer);
    let side = 0.5f32.sqrt();
    assert_eq!(frames(&mut mixer, 4), vec![[side, side]; 4]);
    // A stereo voice keeps its channels at the centre and loses the far one at a side.
    let stereo = || {
        Sound::Clip(Arc::new(
            Clip::new(RATE, 2, [0.25, 0.75].repeat(RATE as usize)).unwrap(),
        ))
    };
    let mut mixer = Mixer::new(MixerConfig::new(RATE)).unwrap();
    mixer.play(stereo(), PlayParams::default()).unwrap();
    settle(&mut mixer);
    assert_eq!(frames(&mut mixer, 4), vec![[0.25, 0.75]; 4]);
    let mut mixer = Mixer::new(MixerConfig::new(RATE)).unwrap();
    let half_right = PlayParams {
        pan: 0.5,
        ..PlayParams::default()
    };
    mixer.play(stereo(), half_right).unwrap();
    settle(&mut mixer);
    assert_eq!(frames(&mut mixer, 4), vec![[0.125, 0.75]; 4]);
    // A voice that ends stops adding (its first frames are on the fade-in); a stopped one that
    // was never heard is silent at once.
    let mut mixer = Mixer::new(MixerConfig::new(RATE)).unwrap();
    let short = Sound::Clip(Arc::new(Clip::new(RATE, 1, vec![1.0; 10]).unwrap()));
    let id = mixer.play(short, left_only()).unwrap();
    let out = frames(&mut mixer, 20);
    assert!(out[1..10].iter().all(|f| f[0] > 0.0));
    assert!(out[10..].iter().all(|f| *f == [0.0, 0.0]));
    assert!(!mixer.is_playing(id));
    let id = mixer.play(dc(1.0), left_only()).unwrap();
    assert!(mixer.stop(id));
    assert!(frames(&mut mixer, 4).iter().all(|f| *f == [0.0, 0.0]));
    assert_eq!(
        mixer.set_gain(id, 1.0).unwrap_err().code().to_string(),
        "ATL-AUDIO-0004"
    );
}

fn left_only() -> PlayParams {
    PlayParams {
        pan: -1.0,
        ..PlayParams::default()
    }
}

#[test]
fn bus_gains_apply_in_order() {
    let mut mixer = Mixer::new(MixerConfig::new(RATE)).unwrap();
    let music = PlayParams {
        gain: 0.5,
        bus: Bus::Music,
        ..left_only()
    };
    let effect = PlayParams {
        gain: 0.25,
        bus: Bus::Effects,
        ..left_only()
    };
    let direct = PlayParams {
        gain: 1.0,
        bus: Bus::Master,
        ..left_only()
    };
    mixer.play(dc(0.5), music).unwrap();
    mixer.play(dc(0.5), effect).unwrap();
    mixer.play(dc(0.125), direct).unwrap();
    mixer.set_bus_gain(Bus::Music, 0.5).unwrap();
    mixer.set_bus_gain(Bus::Effects, 2.0).unwrap();
    mixer.set_bus_gain(Bus::Master, 0.75).unwrap();
    settle(&mut mixer);
    // voice gain, then its bus, then the sum of the buses through the master.
    let expected = 0.75 * (0.125 + 0.5 * (0.5 * 0.5) + 2.0 * (0.5 * 0.25));
    for frame in frames(&mut mixer, 200) {
        assert_eq!(frame, [expected, 0.0]);
    }
    // A muted bus silences only its own voices.
    mixer.set_bus_gain(Bus::Music, 0.0).unwrap();
    settle(&mut mixer);
    let expected = 0.75 * (0.125 + 2.0 * (0.5 * 0.25));
    assert_eq!(frames(&mut mixer, 1)[0], [expected, 0.0]);
    assert_eq!(
        mixer
            .set_bus_gain(Bus::Master, f32::NAN)
            .unwrap_err()
            .code()
            .to_string(),
        "ATL-AUDIO-0003"
    );
}

#[test]
fn resampler_keeps_a_sine_within_tolerance() {
    // A 1 kHz sine at 44.1 kHz, played at 48 kHz: output frame n is the source at
    // n * 44100 / 48000, so it must be sin(2 pi 1000 n / 48000) within the error of the
    // resampler at load (linear interpolation reached 0.0025 at full scale), after the fade-in
    // and the edge of the sound.
    let source_rate = 44_100u32;
    let tone: Vec<f32> = (0..source_rate)
        .flat_map(|n| {
            let s = (std::f64::consts::TAU * 1000.0 * f64::from(n) / f64::from(source_rate)).sin();
            [s as f32, s as f32]
        })
        .collect();
    let clip = Clip::new(source_rate, 2, tone).unwrap();
    let mut mixer = Mixer::new(MixerConfig::new(RATE)).unwrap();
    mixer
        .play(Sound::Clip(Arc::new(clip)), PlayParams::default())
        .unwrap();
    let out = frames(&mut mixer, 4800);
    let mut worst = 0.0f64;
    for (n, frame) in out.iter().enumerate().skip(512) {
        let want = (std::f64::consts::TAU * 1000.0 * n as f64 / f64::from(RATE)).sin();
        worst = worst.max((f64::from(frame[0]) - want).abs());
        assert_eq!(frame[0], frame[1]);
    }
    assert!(worst < 1e-4, "worst error {worst}");
    assert!(
        worst > 0.0,
        "the source and device rates differ, so this is interpolated"
    );
}

#[test]
fn voice_limit_virtualises_the_quietest() {
    let mut config = MixerConfig::new(RATE);
    config.max_real_voices = 2;
    config.max_voices = 3;
    let mut mixer = Mixer::new(config).unwrap();
    let gain = |gain| PlayParams {
        gain,
        ..left_only()
    };
    let loud = mixer.play(dc(1.0), gain(1.0)).unwrap();
    let quiet = mixer.play(dc(1.0), gain(0.125)).unwrap();
    let middle = mixer.play(dc(1.0), gain(0.5)).unwrap();
    settle(&mut mixer);
    let out = frames(&mut mixer, 256);
    assert!(out.iter().all(|f| *f == [1.5, 0.0]), "{:?}", out[0]);
    assert_eq!(mixer.is_virtual(quiet), Some(true));
    assert_eq!(mixer.is_virtual(loud), Some(false));
    assert_eq!(mixer.is_virtual(middle), Some(false));
    let stats = mixer.stats();
    assert_eq!((stats.playing, stats.real, stats.virtual_voices), (3, 2, 1));

    // The virtual voice kept its place: when a louder one stops it plays from where it is.
    assert!(mixer.stop(loud));
    settle(&mut mixer);
    let out = frames(&mut mixer, 128);
    assert!(out.iter().all(|f| *f == [0.625, 0.0]));
    assert_eq!(mixer.is_virtual(quiet), Some(false));

    // Beyond the whole budget the quietest voice is stolen.
    let _ = mixer.play(dc(1.0), gain(1.0)).unwrap();
    let _ = mixer.play(dc(1.0), gain(0.75)).unwrap();
    assert!(!mixer.is_playing(quiet));
    assert_eq!(mixer.stats().stolen, 1);
}

/// A mono 16-bit WAV at 44.1 kHz whose frame n holds n (a ramp, linear between frames).
fn ramp_wav(frames: u16) -> Vec<u8> {
    let data: Vec<u8> = (0..frames).flat_map(u16::to_le_bytes).collect();
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    for (v, n) in [
        (16u32, 4),
        (1, 2),
        (1, 2),
        (44_100, 4),
        (88_200, 4),
        (2, 2),
        (16, 2),
    ] {
        out.extend_from_slice(&v.to_le_bytes()[..n]);
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    out
}

#[test]
fn a_virtual_voice_resumes_where_it_would_be() {
    let bytes = ramp_wav(20_000);
    let held = || Sound::Clip(Arc::new(crate::decode("ramp.wav", &bytes).unwrap()));
    let streamed = || {
        let stream = crate::WavStream::open("ramp.wav", std::io::Cursor::new(bytes.clone()));
        Sound::Stream(stream.unwrap().with_chunk_frames(300))
    };
    for (name, sound) in [("held", held()), ("streamed", streamed())] {
        let mut config = MixerConfig::new(RATE);
        config.max_real_voices = 1;
        let mut mixer = Mixer::new(config).unwrap();
        let quiet = PlayParams {
            gain: 0.5,
            ..left_only()
        };
        let loud = PlayParams {
            pan: 1.0,
            ..PlayParams::default()
        };
        mixer.play(sound, quiet).unwrap();
        let loud = mixer.play(dc(0.0), loud).unwrap();
        // 1000 frames (not a whole number of blocks) with the ramp virtual: nothing on the left.
        assert!(frames(&mut mixer, 1000).iter().all(|f| f[0] == 0.0));
        assert!(mixer.stop(loud));
        // Then it plays from where 1000 output frames took it: source frame 1000 * 44100 / 48000,
        // fading in over the first `FADE_MS` (rounded up to a sub-block).
        let step = 44_100.0 / 48_000.0;
        let fade = crate::ramp::frames_for_ms(RATE, crate::FADE_MS) as usize;
        let faded = fade.div_ceil(crate::ramp::SUB_FRAMES) * crate::ramp::SUB_FRAMES;
        for (i, f) in frames(&mut mixer, 300).iter().enumerate() {
            let want = 0.5 * (1000.0 + i as f64) * step / 32_768.0;
            let got = f64::from(f[0]);
            if i < faded {
                assert!(got >= 0.0 && got <= want + 1e-5, "{name} {i}: {got} {want}");
            } else {
                assert!((got - want).abs() < 1e-5, "{name} {i}: {got} {want}");
            }
        }
    }
}

/// Looping left-only voices at `gain`, so a voice never ends.
fn looping(gain: f32) -> PlayParams {
    PlayParams {
        gain,
        looping: true,
        ..left_only()
    }
}

#[test]
fn rank_is_skipped_under_the_real_voice_budget() {
    let mut config = MixerConfig::new(RATE);
    config.max_real_voices = 4;
    config.max_voices = 8;
    let mut mixer = Mixer::new(config).unwrap();
    let ids: Vec<_> = (0..4)
        .map(|i| mixer.play(dc(0.25), looping(0.25 * i as f32)).unwrap())
        .collect();
    for block in 0..20 {
        mixer.set_gain(ids[block % 4], 0.1 * block as f32).unwrap();
        frames(&mut mixer, crate::BLOCK_FRAMES);
    }
    assert_eq!(mixer.ranks(), 0, "every voice is real without a ranking");
    assert_eq!(mixer.stats().real, 4);
    // Over the budget an unchanged set is ranked once, not once per block.
    mixer.play(dc(0.25), looping(1.0)).unwrap();
    for _ in 0..20 {
        frames(&mut mixer, crate::BLOCK_FRAMES);
    }
    assert_eq!(mixer.ranks(), 1);
    assert_eq!(mixer.stats().real, 4);
    // A moving listener ranks at most every `RERANK_BLOCKS` blocks.
    for block in 0..20_u8 {
        mixer.set_listener(crate::Listener {
            position: atlas_math::Vec3::new(atlas_math::Real::from(block), 0.0, 0.0),
            ..crate::Listener::default()
        });
        frames(&mut mixer, crate::BLOCK_FRAMES);
    }
    let most = 1 + 20_u64.div_ceil(u64::from(crate::mixer::RERANK_BLOCKS));
    assert!(mixer.ranks() <= most, "{} rankings", mixer.ranks());
    assert!(mixer.ranks() > 1, "a change is ranked again");
}

#[test]
fn ranking_at_the_budget_boundary_matches_the_full_sort() {
    const REAL: usize = 4;
    let mut config = MixerConfig::new(RATE);
    config.max_real_voices = REAL;
    config.max_voices = 64;
    let mut mixer = Mixer::new(config).unwrap();
    // The voices and their gains, oldest first; the oracle is the full sort of `rank`.
    let mut live: Vec<(crate::VoiceId, f32)> = Vec::new();
    let mut seed = 0x2545_f491_u64;
    let mut next = |n: u64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) % n
    };
    for step in 0..400 {
        let gain = next(8) as f32 * 0.125;
        match next(4) {
            0 | 1 if live.len() < 12 => {
                live.push((mixer.play(dc(0.25), looping(gain)).unwrap(), gain));
            }
            2 if !live.is_empty() => {
                let (id, _) = live.remove(next(live.len() as u64) as usize);
                assert!(mixer.stop(id));
            }
            _ if !live.is_empty() => {
                let at = next(live.len() as u64) as usize;
                mixer.set_gain(live[at].0, gain).unwrap();
                live[at].1 = gain;
            }
            _ => {}
        }
        let mut sorted = live.clone();
        sorted.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        // A change of the voice set is ranked in the next block; a change of gain within
        // `RERANK_BLOCKS` blocks.
        for _ in 0..crate::mixer::RERANK_BLOCKS {
            frames(&mut mixer, crate::BLOCK_FRAMES);
        }
        for (rank, (id, _)) in sorted.iter().enumerate() {
            let want = rank >= REAL;
            assert_eq!(mixer.is_virtual(*id), Some(want), "step {step} rank {rank}");
        }
        assert_eq!(mixer.stats().real, live.len().min(REAL), "step {step}");
    }
    // Crossing the boundary by one voice is ranked in the very next block.
    let mut mixer = Mixer::new(config).unwrap();
    let quiet = mixer.play(dc(0.25), looping(0.25)).unwrap();
    for _ in 1..REAL {
        mixer.play(dc(0.25), looping(0.5)).unwrap();
    }
    frames(&mut mixer, crate::BLOCK_FRAMES);
    assert_eq!(mixer.is_virtual(quiet), Some(false));
    let loud = mixer.play(dc(0.25), looping(1.0)).unwrap();
    frames(&mut mixer, crate::BLOCK_FRAMES);
    assert_eq!(mixer.is_virtual(quiet), Some(true));
    assert_eq!(mixer.is_virtual(loud), Some(false));
    assert!(mixer.stop(loud));
    frames(&mut mixer, crate::BLOCK_FRAMES);
    assert_eq!(mixer.is_virtual(quiet), Some(false));
}

#[test]
fn a_voice_that_ends_frees_its_real_slot_in_the_next_block() {
    let mut config = MixerConfig::new(RATE);
    config.max_real_voices = 1;
    let mut mixer = Mixer::new(config).unwrap();
    let middle = mixer.play(dc(0.25), looping(0.5)).unwrap();
    let quiet = mixer.play(dc(0.25), looping(0.25)).unwrap();
    let short = Sound::Clip(Arc::new(Clip::new(RATE, 1, vec![1.0; 100]).unwrap()));
    let loud = mixer.play(short, left_only()).unwrap();
    frames(&mut mixer, crate::BLOCK_FRAMES);
    assert!(
        !mixer.is_playing(loud),
        "the short voice ended in the first block"
    );
    assert_eq!(mixer.is_virtual(middle), Some(true));
    // The end changed the set of voices (still over the budget): the next block ranks again.
    frames(&mut mixer, crate::BLOCK_FRAMES);
    assert_eq!(mixer.is_virtual(middle), Some(false));
    assert_eq!(mixer.is_virtual(quiet), Some(true));
    settle(&mut mixer);
    let out = frames(&mut mixer, crate::BLOCK_FRAMES);
    assert!(out.iter().all(|f| *f == [0.125, 0.0]), "{:?}", out[0]);
}
