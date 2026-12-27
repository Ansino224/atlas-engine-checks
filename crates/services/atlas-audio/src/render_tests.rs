//! The offline render of a small scene against the stored reference, the engine's frame clock
//! and outputs, and the sample ring of the device output.

#![expect(clippy::float_cmp, reason = "these values are exact")]

use std::path::PathBuf;
use std::sync::Arc;

use atlas_math::{Quat, Real, Vec3};

use crate::{
    decode, frames_for_tick, AudioEngine, Bus, Emitter, Listener, MixerConfig, NullOutput,
    OfflineOutput, PlayParams, SampleRing, Sound,
};

const TONE: &[u8] = include_bytes!("../tests/data/tone_pcm16_mono.wav");
const CHORD: &[u8] = include_bytes!("../tests/data/chord_f32_stereo.wav");
/// The largest difference allowed from the reference, per sample (the mix uses only IEEE
/// additions, multiplications, divisions and square roots, so it is expected to be exact).
const TOLERANCE: f32 = 1e-6;

/// Renders the scene: a looping tone 3 m to the front right on the effects bus, the chord on
/// the music bus at half gain, the listener turning a quarter between ticks; 6 ticks at 60 Hz,
/// 16 kHz.
fn render_scene() -> Vec<f32> {
    let rate = 16_000;
    let output = OfflineOutput::new(rate);
    let mut engine = AudioEngine::new(Box::new(output), MixerConfig::new(rate)).unwrap();
    let tone = Arc::new(decode("tone_pcm16_mono.wav", TONE).unwrap());
    let chord = Arc::new(decode("chord_f32_stereo.wav", CHORD).unwrap());
    let mixer = engine.mixer_mut();
    mixer
        .play(
            Sound::Clip(tone),
            PlayParams {
                looping: true,
                emitter: Some(Emitter {
                    position: Vec3::new(2.0, 0.0, -2.0),
                    min_distance: 1.0,
                    range: 20.0,
                }),
                ..PlayParams::default()
            },
        )
        .unwrap();
    mixer
        .play(
            Sound::Clip(chord),
            PlayParams {
                gain: 0.5,
                bus: Bus::Music,
                ..PlayParams::default()
            },
        )
        .unwrap();
    mixer.set_bus_gain(Bus::Effects, 0.8).unwrap();
    for tick in 0..6 {
        let yaw = (tick as Real * 15.0).to_radians();
        engine.mixer_mut().set_listener(Listener {
            position: Vec3::ZERO,
            rotation: Quat::from_rotation_y(yaw),
        });
        engine.advance(frames_for_tick(rate, 60, tick)).unwrap();
    }
    engine.output_samples().unwrap().to_vec()
}

#[test]
fn offline_render_of_a_scene_matches_reference() {
    let rendered = render_scene();
    assert_eq!(rendered.len(), 1600 * 2, "0.1 s of stereo at 16 kHz");
    assert_eq!(rendered, render_scene(), "the render is deterministic");
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/scene_reference.f32");
    if std::env::var("ATLAS_UPDATE_REFERENCES").is_ok_and(|v| v == "1") {
        let bytes: Vec<u8> = rendered.iter().flat_map(|s| s.to_le_bytes()).collect();
        std::fs::write(&path, bytes).unwrap();
    }
    let stored = std::fs::read(&path).unwrap();
    let reference: Vec<f32> = stored
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    assert_eq!(reference.len(), rendered.len());
    let worst = rendered
        .iter()
        .zip(&reference)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(worst <= TOLERANCE, "worst difference {worst}");
    assert!(
        rendered.iter().any(|s| s.abs() > 0.1),
        "the scene is audible"
    );
}

#[test]
fn the_frame_clock_and_the_null_output_count_exactly() {
    // 44.1 kHz at 60 Hz is 735 frames a tick; 48 kHz at 7 Hz alternates and sums exactly.
    assert!((0..60).all(|t| frames_for_tick(44_100, 60, t) == 735));
    let sum: usize = (0..7).map(|t| frames_for_tick(48_000, 7, t)).sum();
    assert_eq!(sum, 48_000);
    let mut engine =
        AudioEngine::new(Box::new(NullOutput::new(48_000)), MixerConfig::new(48_000)).unwrap();
    for tick in 0..60 {
        engine.advance(frames_for_tick(48_000, 60, tick)).unwrap();
    }
    assert_eq!(engine.stats().frames, 48_000);
    assert_eq!(engine.stats().peak, 0.0);
}

#[test]
fn the_sample_ring_keeps_order_refuses_overflow_and_reports_underrun() {
    let ring = SampleRing::new(4);
    assert_eq!(ring.pop(), None);
    for v in [1.0, 2.0, 3.0, 4.0] {
        assert!(ring.push(v));
    }
    assert!(!ring.push(5.0));
    assert_eq!(ring.len(), 4);
    assert_eq!((ring.pop(), ring.pop()), (Some(1.0), Some(2.0)));
    assert!(ring.push(6.0));
    let rest: Vec<_> = std::iter::from_fn(|| ring.pop()).collect();
    assert_eq!(rest, [3.0, 4.0, 6.0]);
    // Across threads, every sample arrives once and in order.
    let ring = Arc::new(SampleRing::new(64));
    let producer = Arc::clone(&ring);
    let writer = std::thread::spawn(move || {
        let mut next = 0u32;
        while next < 10_000 {
            if producer.push(next as f32) {
                next += 1;
            } else {
                std::thread::yield_now();
            }
        }
    });
    let mut expected = 0u32;
    while expected < 10_000 {
        match ring.pop() {
            Some(v) => {
                assert_eq!(v, expected as f32);
                expected += 1;
            }
            None => std::thread::yield_now(),
        }
    }
    writer.join().unwrap();
}
