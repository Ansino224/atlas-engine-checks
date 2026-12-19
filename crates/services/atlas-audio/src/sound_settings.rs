//! The import settings of a sound (AU-P5b,
//! [import settings](../../../../docs/design/studio/import-settings.md) section 4.5): what they do
//! to its samples, once, when the sound is cooked. The text form is read by `atlas-import`.
//!
//! [`SoundSettings::apply`] changes the samples in this order:
//!
//! | Setting | Formula |
//! |---|---|
//! | `force_mono` | `(left + right) / 2` |
//! | `trim` `[a, b]` | frames `round(a * rate)` up to, not with, `round(b * rate)` |
//! | `gain_db` | times `10 ^ (gain_db / 20)` |
//! | `fade_in` | frame `n` times `n / round(fade_in * rate)`, at most 1 |
//! | `fade_out` | frame `n` of `len` times `(len - 1 - n) / round(fade_out * rate)`, at most 1 |
//!
//! The loop points are frames of the source, so the trim moves them; they change no sample.

use atlas_core::{err, Result};
use atlas_math::det;

use crate::errors::BAD_SOUND_SETTINGS;
use crate::Clip;

/// The smallest gain of a sound, in decibels.
pub const MIN_GAIN_DB: f64 = -60.0; // fixed: the format
/// The largest gain of a sound, in decibels.
pub const MAX_GAIN_DB: f64 = 24.0; // fixed: the format
/// The longest time a setting names, in seconds.
pub const MAX_SETTING_SECONDS: f64 = 86_400.0; // fixed: a day, above any sound a decode holds
/// The largest file that [`LoadType::Auto`] decodes when it loads.
pub const AUTO_DECODED_BYTES: u64 = 1 << 20; // fixed: about 5 s of 16-bit stereo at 48 kHz

/// How a run holds a sound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoadType {
    /// Decoded for a source file of up to [`AUTO_DECODED_BYTES`], else streamed.
    #[default]
    Auto,
    /// Its samples in memory.
    Decoded,
    /// Its file in memory, decoded while it plays.
    Compressed,
    /// Its file, read and decoded while it plays.
    Streamed,
}

/// How a sound is stored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StoredAs {
    /// QOA; the source file as it is for a streamed sound and for a long Vorbis one, when no
    /// setting changes its samples.
    #[default]
    Auto,
    /// QOA.
    Qoa,
    /// 16-bit PCM.
    Pcm16,
    /// The Ogg Vorbis source as it is.
    VorbisKept,
}

/// The import settings of a sound (see the module documentation).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundSettings {
    /// Gain in decibels, [`MIN_GAIN_DB`] to [`MAX_GAIN_DB`].
    pub gain_db: f64,
    /// What is kept, in seconds of the source; `None` for all of it.
    pub trim: Option<[f64; 2]>,
    /// How long the kept sound fades in, in seconds.
    pub fade_in: f64,
    /// How long the kept sound fades out, in seconds.
    pub fade_out: f64,
    /// The frames of the source a looping play repeats, the last one not included; `None` for
    /// the whole kept sound.
    pub loop_points: Option<[u64; 2]>,
    /// Mixes both channels into one.
    pub force_mono: bool,
    /// How a run holds it.
    pub load: LoadType,
    /// How it is stored.
    pub encoding: StoredAs,
}

impl SoundSettings {
    /// Why a value is out of its range, whatever the sound.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        let seconds = 0.0..=MAX_SETTING_SECONDS;
        if !(MIN_GAIN_DB..=MAX_GAIN_DB).contains(&self.gain_db) {
            return Some("gain_db is -60 to 24");
        }
        if let Some([start, end]) = self.trim {
            if !(seconds.contains(&start) && seconds.contains(&end) && start < end) {
                return Some("trim is [start, end] in seconds, the start first");
            }
        }
        if !(seconds.contains(&self.fade_in) && seconds.contains(&self.fade_out)) {
            return Some("fade_in and fade_out are seconds, 0 to 86400");
        }
        if self.loop_points.is_some_and(|[start, end]| start >= end) {
            return Some("loop is [start, end] in samples, the start first");
        }
        None
    }

    /// Whether a sample is not the source's.
    #[must_use]
    pub fn changes_samples(&self) -> bool {
        let Self {
            gain_db,
            trim,
            fade_in,
            fade_out,
            force_mono,
            ..
        } = self;
        *force_mono || trim.is_some() || [gain_db, fade_in, fade_out].iter().any(|v| **v != 0.0)
    }

    /// How a sound whose source file has `bytes` bytes is held; never [`LoadType::Auto`].
    #[must_use]
    pub fn load_of(&self, bytes: u64) -> LoadType {
        match self.load {
            LoadType::Auto if bytes <= AUTO_DECODED_BYTES => LoadType::Decoded,
            LoadType::Auto => LoadType::Streamed,
            load => load,
        }
    }

    /// Where the settings cut a sound of `frames` frames at `rate`; `name` is how errors name it.
    fn layout(&self, name: &str, rate: u32, frames: u64) -> Result<Layout> {
        let bad = |reason: &str| err!(BAD_SOUND_SETTINGS, name = name, reason = reason);
        if let Some(reason) = self.problem() {
            return Err(bad(reason));
        }
        let frames_of = |seconds: f64| (seconds * f64::from(rate)).round() as u64;
        let [start, end] = self.trim.map_or([0, frames], |trim| trim.map(frames_of));
        if end > frames {
            return Err(bad("the trim ends after the sound"));
        }
        if self.trim.is_some() && start == end {
            return Err(bad("the trim keeps no frame"));
        }
        let kept = end - start;
        let (fade_in, fade_out) = (frames_of(self.fade_in), frames_of(self.fade_out));
        if fade_in + fade_out > kept {
            return Err(bad("the fades are longer than the sound"));
        }
        let loop_points = match self.loop_points {
            Some([first, last]) if first < start || last > end => {
                return Err(bad("the loop is not inside the kept sound"));
            }
            points => points.map(|points| points.map(|frame| frame - start)),
        };
        Ok(Layout {
            start,
            kept,
            fade_in,
            fade_out,
            loop_points,
        })
    }

    /// The loop points among the kept frames of a sound of `frames` frames at `rate`.
    ///
    /// # Errors
    /// As [`SoundSettings::apply`].
    pub fn loop_in(&self, name: &str, rate: u32, frames: u64) -> Result<Option<[u64; 2]>> {
        self.layout(name, rate, frames).map(|l| l.loop_points)
    }

    /// `clip` with the settings applied, its loop points among its frames; `name` is how errors
    /// name it.
    ///
    /// # Errors
    /// `ATL-AUDIO-0014` for a value out of range and for a trim, fade or loop that is not inside
    /// the sound.
    pub fn apply(&self, name: &str, clip: &Clip) -> Result<Clip> {
        let Layout {
            start,
            kept,
            fade_in,
            fade_out,
            loop_points,
        } = self.layout(name, clip.rate(), clip.frames())?;
        let gain = det::powf(10.0, self.gain_db / 20.0) as f32;
        let mono = self.force_mono || clip.channels() == 1;
        let channels = if mono { 1 } else { 2 };
        let mut samples = Vec::with_capacity((kept * channels) as usize);
        for n in 0..kept {
            let [left, right] = clip.frame(start + n).unwrap_or_default();
            let mut level = gain;
            if n < fade_in {
                level *= n as f32 / fade_in as f32;
            }
            let after = kept - 1 - n;
            if after < fade_out {
                level *= after as f32 / fade_out as f32;
            }
            if mono {
                samples.push((left + right) * 0.5 * level);
            } else {
                samples.extend([left * level, right * level]);
            }
        }
        let cooked = Clip::from_parts(clip.rate(), channels as u16, samples);
        match loop_points {
            Some(points) => cooked.with_loop(points),
            None => Ok(cooked),
        }
    }
}

/// Where settings cut a sound, in frames.
struct Layout {
    start: u64,
    kept: u64,
    fade_in: u64,
    fade_out: u64,
    loop_points: Option<[u64; 2]>,
}
