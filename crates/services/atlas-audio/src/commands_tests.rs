//! Sounds started from code: the command list and its handles, and the voice changes it needs
//! (pitch, bus, the parameters read back).

#![expect(
    clippy::float_cmp,
    reason = "the mixer's sums are exact for these values"
)]

use std::sync::Arc;

use atlas_math::Vec3;

use crate::{
    Bus, Clip, Mixer, MixerConfig, PlayParams, Sound, SoundCommand, SoundCommands, SoundHandle,
    SoundPlay,
};

const RATE: u32 = 48_000;

/// A mono clip at the mixer rate holding `value` for `frames` frames.
fn dc(value: f32, frames: usize) -> Sound {
    Sound::Clip(Arc::new(Clip::new(RATE, 1, vec![value; frames]).unwrap()))
}

#[test]
fn commands_keep_their_order_and_handles_count_on() {
    let mut commands = SoundCommands::default();
    assert!(commands.is_empty());
    let a = commands.play(SoundPlay::new("a.wav"));
    let b = commands.play(SoundPlay::new("b.wav").at(Vec3::new(1.0, 2.0, 3.0)));
    commands.set_volume(a, 0.5);
    commands.stop(b);
    assert_eq!((a, b), (SoundHandle(1), SoundHandle(2)));
    let taken = commands.take();
    assert_eq!(taken.len(), 4);
    assert!(matches!(&taken[0], SoundCommand::Play(h, p) if *h == a && p.sound == "a.wav"));
    assert!(
        matches!(&taken[1], SoundCommand::Play(_, p) if p.position == Some(Vec3::new(1.0, 2.0, 3.0)))
    );
    assert_eq!(taken[2], SoundCommand::Volume(a, 0.5));
    assert_eq!(taken[3], SoundCommand::Stop(b));
    assert!(commands.is_empty());
    // Taking the list does not give a handle again.
    assert_eq!(commands.reserve(), SoundHandle(3));
    let play = SoundPlay::new("c.wav").looping(true);
    assert_eq!(
        (play.volume, play.pitch, play.bus),
        (1.0, 1.0, Bus::Effects)
    );
    assert!(play.looping && play.position.is_none());
}

#[test]
fn pitch_plays_the_sound_faster_and_the_bus_can_change() {
    let mut mixer = Mixer::new(MixerConfig::new(RATE)).unwrap();
    let fast = PlayParams {
        pitch: 2.0,
        ..PlayParams::default()
    };
    let voice = mixer.play(dc(0.5, 1000), fast).unwrap();
    let mut out = vec![0.0; 2 * 499];
    mixer.render(&mut out).unwrap();
    assert!(mixer.is_playing(voice), "998 of 1000 frames read");
    let mut out = vec![0.0; 2 * 2];
    mixer.render(&mut out).unwrap();
    assert!(
        !mixer.is_playing(voice),
        "twice as fast: 1000 frames in 500"
    );
    // A pitch is finite, above 0 and at most the maximum.
    let voice = mixer.play(dc(0.5, 1000), PlayParams::default()).unwrap();
    for bad in [0.0, -1.0, f32::NAN, crate::MAX_PITCH * 2.0] {
        assert!(mixer.set_pitch(voice, bad).is_err(), "{bad}");
        let params = PlayParams {
            pitch: bad,
            ..PlayParams::default()
        };
        assert!(mixer.play(dc(0.5, 10), params).is_err(), "{bad}");
    }
    mixer.set_pitch(voice, crate::MAX_PITCH).unwrap();
    mixer.set_pitch(voice, 0.5).unwrap();
    assert_eq!(mixer.params(voice).unwrap().pitch, 0.5);
    // A voice moved to a silent bus is not heard.
    mixer.set_bus_gain(Bus::Music, 0.0).unwrap();
    mixer.set_bus(voice, Bus::Music).unwrap();
    assert_eq!(mixer.params(voice).unwrap().bus, Bus::Music);
    // Past the ramp of the bus gain (`RAMP_MS`).
    mixer.render(&mut [0.0; 2 * 512]).unwrap();
    let mut out = vec![1.0; 2 * 64];
    mixer.render(&mut out).unwrap();
    assert!(out.iter().all(|s| *s == 0.0));
    mixer.set_bus(voice, Bus::Effects).unwrap();
    mixer.render(&mut out).unwrap();
    assert!(out.iter().any(|s| *s != 0.0));
    // A voice that does not play has no parameters and cannot change.
    assert!(mixer.stop(voice));
    assert!(mixer.params(voice).is_none());
    assert!(mixer.set_pitch(voice, 1.0).is_err());
    assert!(mixer.set_bus(voice, Bus::Master).is_err());
}
