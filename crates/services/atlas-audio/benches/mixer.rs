//! Mixer cost per block of 128 frames (T-42: 128 real and 4 096 virtual voices under 3 ms on
//! one core): spatial voices of a looping clip at 64, 256 and 4 096 voices with a budget of 128
//! real ones, with the listener still, with the listener moving every block (the worst case
//! for the voice ranking) and with every voice at pitch 1.5 (the worst case for the resampler).
//! And the decision of one play of a sound asset (AU-P5a) over other live plays.

use std::sync::Arc;

use atlas_audio::{
    Clip, ClipTime, Emitter, Listener, Mixer, MixerConfig, Owner, PickMode, PlayParams, Sound,
    SoundAsset, SoundBook, SoundClip, SoundHandle, SoundStart, Span, StealRule, BLOCK_FRAMES,
};
use atlas_math::{Real, Vec3};

const RATE: u32 = 48_000;

fn main() {
    divan::main();
}

/// A mixer playing `voices` spatial voices at `pitch` spread on a spiral around the listener.
fn mixer(voices: usize, pitch: f32) -> Option<Mixer> {
    let mut mixer = Mixer::new(MixerConfig {
        sample_rate: RATE,
        max_real_voices: 128,
        max_voices: 4096,
    })
    .ok()?;
    let samples = (0..RATE).map(|n| ((n % 97) as f32 / 97.0) - 0.5).collect();
    let clip = Arc::new(Clip::new(RATE, 1, samples).ok()?);
    for i in 0..voices {
        let angle = i as Real * 0.37;
        let distance = 1.0 + (i % 50) as Real;
        let params = PlayParams {
            gain: 0.5 + (i % 7) as f32 * 0.05,
            looping: true,
            pitch,
            emitter: Some(Emitter {
                position: Vec3::new(angle.cos() * distance, 0.0, angle.sin() * distance),
                min_distance: 1.0,
                range: 60.0,
            }),
            ..PlayParams::default()
        };
        mixer.play(Sound::Clip(Arc::clone(&clip)), params).ok()?;
    }
    Some(mixer)
}

#[divan::bench(args = [64, 256, 4096])]
fn render_block(bencher: divan::Bencher<'_, '_>, voices: usize) {
    let Some(mut mixer) = mixer(voices, 1.0) else {
        return;
    };
    let mut out = vec![0.0_f32; BLOCK_FRAMES * 2];
    bencher.bench_local(|| mixer.render(&mut out).is_ok());
}

/// Every voice at pitch 1.5: each real voice runs the resampler (the worst case for it).
#[divan::bench(args = [64, 256, 4096])]
fn render_block_pitched(bencher: divan::Bencher<'_, '_>, voices: usize) {
    let Some(mut mixer) = mixer(voices, 1.5) else {
        return;
    };
    let mut out = vec![0.0_f32; BLOCK_FRAMES * 2];
    bencher.bench_local(|| mixer.render(&mut out).is_ok());
}

#[divan::bench(args = [64, 256, 4096])]
fn render_block_moving_listener(bencher: divan::Bencher<'_, '_>, voices: usize) {
    let Some(mut mixer) = mixer(voices, 1.0) else {
        return;
    };
    let mut out = vec![0.0_f32; BLOCK_FRAMES * 2];
    let mut step: Real = 0.0;
    bencher.bench_local(|| {
        step += 0.01;
        mixer.set_listener(Listener {
            position: Vec3::new(step.sin() * 5.0, 0.0, step.cos() * 5.0),
            ..Listener::default()
        });
        mixer.render(&mut out).is_ok()
    });
}

/// A play of a shuffled asset of eight clips at its limit of `live` plays: every play looks at
/// all of them twice, for the count and for the quietest, and steals one.
#[divan::bench(args = [1, 16, 256])]
fn sound_asset_play(bencher: divan::Bencher<'_, '_>, live: u32) {
    let clips = (0..8).map(|i| SoundClip::new(format!("sounds/{i}.wav")));
    let asset = SoundAsset {
        mode: PickMode::Shuffle,
        volume: Span { min: 0.5, max: 1.0 },
        pitch: Span { min: 0.9, max: 1.1 },
        max_instances: Some(live),
        steal: StealRule::Quietest,
        ..SoundAsset::new(clips.collect())
    };
    let times = [ClipTime {
        frames: u64::from(RATE),
        rate: RATE,
    }; 8];
    let mut book = SoundBook::new(1, 60);
    book.begin(0, Vec3::ZERO);
    let mut handle = 0;
    let mut play = || {
        handle += 1;
        let params = PlayParams {
            emitter: Some(Emitter {
                position: Vec3::new((handle % 50) as Real, 0.0, 0.0),
                min_distance: 1.0,
                range: 60.0,
            }),
            ..PlayParams::default()
        };
        book.start(&SoundStart {
            owner: Owner::Code(SoundHandle(handle)),
            path: "sounds/steps.atl",
            asset: &asset,
            times: &times,
            params: &params,
        })
        .is_ok()
    };
    for _ in 0..live {
        play();
    }
    bencher.bench_local(play);
}
