//! The sound components of a scene (audio v0, ADR 0044): an [`AudioSource`] plays a sound from
//! its entity, an [`AudioListener`] hears from its entity (without one, the live camera hears).
//! They are data only; a project run plays them through `atlas-audio`.
//!
//! In a scene document they are structs, for example
//! `AudioSource: { sound: "sounds/door.wav", volume: 1.0, looping: false, spatial: true,
//! play_on_start: true, bus: "effects", range: 20.0 }` and `AudioListener: { volume: 1.0 }`.

/// A sound played from its entity.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioSource {
    /// The sound file or sound asset, relative to the project folder (`sounds/door.wav`,
    /// `sounds/steps.atl`); empty for none yet.
    pub sound: String,
    /// Gain of the sound, 0 and up (1 is the file as it is).
    pub volume: f32,
    /// Starts again from the beginning when it ends.
    pub looping: bool,
    /// Heard from the entity's place (panned and quieter with distance); off, it plays as it
    /// is, as music does.
    pub spatial: bool,
    /// Starts when the run starts.
    pub play_on_start: bool,
    /// The bus it plays through: `effects`, `music` or `master`.
    pub bus: String,
    /// Metres from the entity where a spatial sound fades to silence (full within 1 metre).
    pub range: f32,
}
atlas_reflect::reflect!(AudioSource: Persisted {
    sound: String,
    volume: f32 [range(0.0, 4.0), default(1.0)],
    looping: bool,
    spatial: bool [default(true)],
    play_on_start: bool [default(true)],
    bus: String [default("effects".to_owned())],
    range: f32 [range(0.0, 1.0e5), step(0.1), unit("m"), default(20.0)]
});

impl Default for AudioSource {
    /// No sound yet; full volume, spatial, played on start through the effects bus, heard up to
    /// 20 metres.
    fn default() -> Self {
        Self {
            sound: String::new(),
            volume: 1.0,
            looping: false,
            spatial: true,
            play_on_start: true,
            bus: "effects".to_owned(),
            range: 20.0,
        }
    }
}

/// Where the sound is heard from: the entity's place and orientation (it hears along its `-Z`,
/// as a camera looks).
#[derive(Clone, Debug, PartialEq)]
pub struct AudioListener {
    /// Gain of everything heard, 0 and up.
    pub volume: f32,
}
atlas_reflect::reflect!(AudioListener: Persisted {
    volume: f32 [range(0.0, 4.0), default(1.0)]
});

impl Default for AudioListener {
    fn default() -> Self {
        Self { volume: 1.0 }
    }
}
