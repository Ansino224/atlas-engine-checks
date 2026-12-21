//! 3D sound: the distance curve and the pan from the listener's orientation, alone and through
//! the mixer.

#![expect(clippy::float_cmp, reason = "these values are exact")]

use std::sync::Arc;

use atlas_math::{Quat, Real, Vec3};

use crate::{
    attenuation, spatial_pan, Clip, Emitter, Listener, Mixer, MixerConfig, PlayParams, Sound,
};

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn attenuation_follows_inverse_distance_within_range() {
    let (min, range) = (1.0, 10.0);
    // Full inside the minimum distance, silent at and beyond the range.
    for d in [0.0, 0.25, 1.0] {
        assert_eq!(attenuation(d, min, range), 1.0);
    }
    for d in [10.0, 11.0, 1e9] {
        assert_eq!(attenuation(d, min, range), 0.0);
    }
    // Between: inverse distance, shifted and scaled so it reaches 0 at the range.
    let curve = |d: Real| ((min / d - min / range) / (1.0 - min / range)) as f32;
    for d in [1.5, 2.0, 4.0, 7.5, 9.99] {
        assert!(close(attenuation(d, min, range), curve(d)), "{d}");
    }
    assert!(close(attenuation(2.0, min, range), 4.0 / 9.0));
    // Never rises with distance.
    let mut last = 1.0;
    for step in 0..2000 {
        let g = attenuation(Real::from(step) * 0.01, min, range);
        assert!(g <= last);
        last = g;
    }
    // Through the mixer: a mono emitter 2 m straight ahead is centred and attenuated.
    let mut mixer = Mixer::new(MixerConfig::new(48_000)).unwrap();
    let clip = Arc::new(Clip::new(48_000, 1, vec![1.0; 1000]).unwrap());
    let params = PlayParams {
        emitter: Some(Emitter {
            position: Vec3::new(0.0, 0.0, -2.0),
            min_distance: min,
            range,
        }),
        ..PlayParams::default()
    };
    mixer.play(Sound::Clip(clip), params).unwrap();
    // Past the fade-in (`FADE_MS`).
    mixer.render(&mut [0.0; 1024]).unwrap();
    let mut out = vec![0.0; 8];
    mixer.render(&mut out).unwrap();
    let side = 4.0 / 9.0 * 0.5f32.sqrt();
    assert!(out.iter().all(|s| close(*s, side)), "{out:?}");
    // An emitter with a range below its minimum distance is refused.
    let bad = PlayParams {
        emitter: Some(Emitter {
            position: Vec3::ZERO,
            min_distance: 2.0,
            range: 1.0,
        }),
        ..PlayParams::default()
    };
    let clip = Arc::new(Clip::new(48_000, 1, vec![1.0; 10]).unwrap());
    let error = mixer.play(Sound::Clip(clip), bad).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-AUDIO-0003");
}

#[test]
fn panning_follows_listener_orientation() {
    let east = Vec3::new(5.0, 0.0, 0.0);
    let at = |yaw_degrees: Real| Listener {
        position: Vec3::ZERO,
        rotation: Quat::from_rotation_y(yaw_degrees.to_radians()),
    };
    // Looking down -Z, +X is to the right.
    assert!((spatial_pan(&at(0.0), east) - 1.0).abs() < 1e-6);
    // Turned around, it is to the left.
    assert!((spatial_pan(&at(180.0), east) + 1.0).abs() < 1e-6);
    // Turned left by 90 degrees (looking down -X), it is behind: centred.
    assert!(spatial_pan(&at(90.0), east).abs() < 1e-6);
    // Turned right by 45 degrees: half way between ahead and right.
    let half = (0.5f32).sqrt();
    assert!((spatial_pan(&at(-45.0), east) - half).abs() < 1e-6);
    // On the listener itself: centred.
    assert_eq!(spatial_pan(&at(0.0), Vec3::ZERO), 0.0);
    // A moved listener counts from where it is.
    let moved = Listener {
        position: Vec3::new(10.0, 0.0, 0.0),
        rotation: Quat::IDENTITY,
    };
    assert!((spatial_pan(&moved, east) + 1.0).abs() < 1e-6);

    // Through the mixer: right only, then left only after the listener turns.
    let mut mixer = Mixer::new(MixerConfig::new(48_000)).unwrap();
    let clip = Arc::new(Clip::new(48_000, 1, vec![1.0; 48_000]).unwrap());
    let params = PlayParams {
        emitter: Some(Emitter {
            position: Vec3::new(0.5, 0.0, 0.0),
            min_distance: 1.0,
            range: 20.0,
        }),
        ..PlayParams::default()
    };
    mixer.play(Sound::Clip(clip), params).unwrap();
    // Each change is heard after its ramp (`FADE_MS`, `RAMP_MS`).
    let mut out = vec![0.0; 1024];
    mixer.render(&mut out).unwrap();
    mixer.render(&mut out).unwrap();
    assert!(out.chunks(2).all(|f| close(f[0], 0.0) && close(f[1], 1.0)));
    mixer.set_listener(at(180.0));
    mixer.render(&mut out).unwrap();
    mixer.render(&mut out).unwrap();
    assert!(out.chunks(2).all(|f| close(f[0], 1.0) && close(f[1], 0.0)));
}
