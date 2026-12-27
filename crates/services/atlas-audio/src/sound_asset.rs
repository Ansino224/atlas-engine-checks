//! The sound asset (AU-P5a): one or more clips and how a play chooses among them. The text form
//! (`//! atlas sound_asset 1`) is read by `atlas_assets::sound_asset_of`; this is what it reads
//! into, with the limits [`SoundAsset::check`] refuses (`ATL-AUDIO-0013`). What a play draws from
//! it is in [`choose`](crate::choose); what a run keeps of it is the [`SoundBook`](crate::SoundBook).

use atlas_core::{err, AtlasError, Result};

use crate::errors::BAD_SOUND_ASSET;
use crate::{Bus, MAX_PITCH};

/// The most clips of one asset.
pub const MAX_CLIPS: usize = 64; // fixed: the draws of one play are numbered in 8 bits
/// The longest delay of a clip or a play, in milliseconds.
pub const MAX_DELAY_MS: f32 = 60_000.0; // fixed: a minute; a longer wait is the project's own timer
/// The longest cooldown, in milliseconds.
pub const MAX_COOLDOWN_MS: f32 = 600_000.0; // fixed: ten minutes
/// The most instances a limit may name.
pub const MAX_INSTANCES: u32 = 4096; // fixed: the largest voice budget measured (T-42)
/// The slowest pitch of a clip or a play.
pub const MIN_ASSET_PITCH: f32 = 0.0625; // fixed: four octaves down, as MAX_PITCH is four up
/// The largest gain of a clip or a play.
pub const MAX_GAIN: f32 = 16.0; // fixed: +24 dB, far above any authored level

/// How a play chooses among the clips.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PickMode {
    /// One by weight; with `avoid_repeat`, never the last one again while another has a weight.
    #[default]
    Random,
    /// Every clip once in a drawn order, then a new order that does not start with the last.
    Shuffle,
    /// One after the other, in the order of the list.
    Sequence,
    /// All of them together.
    Layer,
}

/// Which voice a play over `max_instances` takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StealRule {
    /// The one that started first.
    #[default]
    Oldest,
    /// The one with the smallest simulated loudness (its volume and gain, times the distance
    /// curve from the listener); the oldest of equals.
    Quietest,
    /// The one furthest from the listener (a sound that is not spatial is at 0 metres); the
    /// oldest of equals.
    Furthest,
    /// None: the play is refused.
    None,
}

/// The values a play draws from, both ends included.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    /// The smallest.
    pub min: f32,
    /// The largest.
    pub max: f32,
}

impl Span {
    /// Only `value`.
    #[must_use]
    pub const fn only(value: f32) -> Self {
        Self {
            min: value,
            max: value,
        }
    }

    /// The value at `t` of `[0, 1)`.
    #[must_use]
    pub fn at(self, t: f32) -> f32 {
        (self.min + (self.max - self.min) * t).clamp(self.min, self.max)
    }
}

/// One clip of an asset.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundClip {
    /// The sound file, relative to the project.
    pub sound: String,
    /// Gain, 0 to [`MAX_GAIN`].
    pub gain: f32,
    /// Speed, [`MIN_ASSET_PITCH`] to [`MAX_PITCH`].
    pub pitch: f32,
    /// How long after the play it starts, in milliseconds.
    pub delay_ms: f32,
    /// How often mode `random` chooses it, against the other weights.
    pub weight: f32,
}

impl SoundClip {
    /// `sound` as it is.
    #[must_use]
    pub fn new(sound: impl Into<String>) -> Self {
        Self {
            sound: sound.into(),
            gain: 1.0,
            pitch: 1.0,
            delay_ms: 0.0,
            weight: 1.0,
        }
    }
}

/// A sound asset.
#[derive(Clone, Debug, PartialEq)]
pub struct SoundAsset {
    /// The clips, at least one.
    pub clips: Vec<SoundClip>,
    /// How a play chooses among them.
    pub mode: PickMode,
    /// Mode `random`: not the last one again.
    pub avoid_repeat: bool,
    /// What a play's volume is drawn from (it multiplies the clip's gain).
    pub volume: Span,
    /// What a play's pitch is drawn from (it multiplies the clip's pitch).
    pub pitch: Span,
    /// What a play's delay is drawn from, in milliseconds (added to the clip's).
    pub delay_ms: Span,
    /// Milliseconds after a play in which another one is refused.
    pub cooldown_ms: f32,
    /// How many may play at once; `None` for no limit.
    pub max_instances: Option<u32>,
    /// What a play over the limit does.
    pub steal: StealRule,
    /// The bus it plays through; `None` for the one of the play (or of its `AudioSource`).
    pub bus: Option<Bus>,
}

impl SoundAsset {
    /// An asset of `clips`: random, not the last one again, no ranges and no limits.
    #[must_use]
    pub fn new(clips: Vec<SoundClip>) -> Self {
        Self {
            clips,
            mode: PickMode::Random,
            avoid_repeat: true,
            volume: Span::only(1.0),
            pitch: Span::only(1.0),
            delay_ms: Span::only(0.0),
            cooldown_ms: 0.0,
            max_instances: None,
            steal: StealRule::Oldest,
            bus: None,
        }
    }

    /// An asset of the one clip `sound`: what a play of a plain sound file is.
    #[must_use]
    pub fn plain(sound: impl Into<String>) -> Self {
        Self::new(vec![SoundClip::new(sound)])
    }

    /// Refuses a value out of its range; `path` names the asset.
    ///
    /// # Errors
    /// `ATL-AUDIO-0013` with the field.
    pub fn check(&self, path: &str) -> Result<()> {
        let bad = |field: &str, reason: &str| bad_asset(path, field, reason);
        if self.clips.is_empty() || self.clips.len() > MAX_CLIPS {
            return Err(bad("clips", "an asset has 1 to 64 clips"));
        }
        for (i, clip) in self.clips.iter().enumerate() {
            let at = |field: &str| format!("clips[{i}].{field}");
            if clip.sound.is_empty() || clip.sound.ends_with(ASSET_SUFFIX) {
                return Err(bad(&at("sound"), "it names a sound file, not an asset"));
            }
            if !(0.0..=MAX_GAIN).contains(&clip.gain) {
                return Err(bad(&at("gain"), "it is 0 to 16"));
            }
            if !(MIN_ASSET_PITCH..=MAX_PITCH).contains(&clip.pitch) {
                return Err(bad(&at("pitch"), "it is 0.0625 to 16"));
            }
            if !(0.0..=MAX_DELAY_MS).contains(&clip.delay_ms) {
                return Err(bad(&at("delay_ms"), "it is 0 to 60000"));
            }
            if !(clip.weight.is_finite() && clip.weight >= 0.0) {
                return Err(bad(&at("weight"), "it is finite and not negative"));
            }
        }
        if !self.clips.iter().any(|c| c.weight > 0.0) {
            return Err(bad("clips", "one weight at least is above 0"));
        }
        let span = |field: &str, s: Span, min: f32, max: f32, reason: &str| {
            if min <= s.min && s.min <= s.max && s.max <= max {
                Ok(())
            } else {
                Err(bad(field, reason))
            }
        };
        let reason = "it is [min, max] from 0 to 16, min first";
        span("volume", self.volume, 0.0, MAX_GAIN, reason)?;
        let reason = "it is [min, max] from 0.0625 to 16, min first";
        span("pitch", self.pitch, MIN_ASSET_PITCH, MAX_PITCH, reason)?;
        let reason = "it is [min, max] from 0 to 60000, min first";
        span("delay_ms", self.delay_ms, 0.0, MAX_DELAY_MS, reason)?;
        if !(0.0..=MAX_COOLDOWN_MS).contains(&self.cooldown_ms) {
            return Err(bad("cooldown_ms", "it is 0 to 600000"));
        }
        if self
            .max_instances
            .is_some_and(|n| !(1..=MAX_INSTANCES).contains(&n))
        {
            return Err(bad("max_instances", "it is 1 to 4096"));
        }
        Ok(())
    }
}

/// The end of the name of a sound asset: a sound named so is an asset, any other a sound file.
pub const ASSET_SUFFIX: &str = ".atl"; // fixed: the extension of every engine document

/// A refusal of `field` of the asset `path`.
#[must_use]
pub fn bad_asset(path: &str, field: &str, reason: &str) -> AtlasError {
    err!(BAD_SOUND_ASSET, path = path, field = field, reason = reason)
}
