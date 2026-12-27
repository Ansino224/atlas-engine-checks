//! A sound held in memory: interleaved `f32` samples at its own rate.

use atlas_core::{err, Result};

use crate::errors::{INVALID_VALUE, UNSUPPORTED_WAV};

/// The lowest sample rate the engine plays.
pub const MIN_RATE: u32 = 8_000; // fixed: the lowest rate of common sound files
/// The highest sample rate the engine plays.
pub const MAX_RATE: u32 = 192_000; // fixed: the highest rate of common sound files

/// A decoded sound: `channels` (1 or 2) interleaved `f32` samples per frame at `rate`.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    rate: u32,
    channels: u16,
    samples: Vec<f32>,
    loop_points: Option<[u64; 2]>,
}

/// Refuses loop points that are not inside a sound of `frames` frames.
pub(crate) fn check_loop(points: [u64; 2], frames: u64) -> Result<()> {
    let [start, end] = points;
    if start < end && end <= frames {
        return Ok(());
    }
    Err(err!(
        INVALID_VALUE,
        what = "loop",
        value = format!("{start} to {end} of {frames} frames")
    ))
}

/// The frames a looping play of a sound of `frames` frames repeats.
pub(crate) fn loop_of(points: Option<[u64; 2]>, frames: u64) -> [u64; 2] {
    points.unwrap_or([0, frames])
}

/// Checks a sample rate and a channel count.
pub(crate) fn check_layout(name: &str, rate: u32, channels: u16) -> Result<()> {
    if channels != 1 && channels != 2 {
        return Err(err!(
            UNSUPPORTED_WAV,
            name = name,
            what = format!("{channels} channels")
        ));
    }
    if !(MIN_RATE..=MAX_RATE).contains(&rate) {
        return Err(err!(
            UNSUPPORTED_WAV,
            name = name,
            what = format!("at {rate} Hz")
        ));
    }
    Ok(())
}

impl Clip {
    /// A clip of interleaved `samples`.
    ///
    /// # Errors
    /// `ATL-AUDIO-0002` for a channel count other than 1 or 2 or a rate outside 8000 to 192000
    /// Hz; `ATL-AUDIO-0003` when the samples do not fill whole frames or one is not finite.
    pub fn new(rate: u32, channels: u16, samples: Vec<f32>) -> Result<Self> {
        check_layout("(in memory)", rate, channels)?;
        if !samples.len().is_multiple_of(usize::from(channels)) {
            return Err(err!(
                INVALID_VALUE,
                what = "sample count",
                value = samples.len()
            ));
        }
        if let Some(bad) = samples.iter().find(|s| !s.is_finite()) {
            return Err(err!(INVALID_VALUE, what = "sample", value = bad));
        }
        Ok(Self::from_parts(rate, channels, samples))
    }

    /// A clip of samples the WAV reader already checked.
    pub(crate) fn from_parts(rate: u32, channels: u16, samples: Vec<f32>) -> Self {
        Self {
            rate,
            channels,
            samples,
            loop_points: None,
        }
    }

    /// The clip with the frames a looping play repeats, the last one not included: it plays what
    /// is before them once.
    ///
    /// # Errors
    /// `ATL-AUDIO-0003` for points that are not inside the clip, the first one first.
    pub fn with_loop(mut self, points: [u64; 2]) -> Result<Self> {
        check_loop(points, self.frames())?;
        self.loop_points = Some(points);
        Ok(self)
    }

    /// The frames a looping play repeats; `None` for all of them.
    #[must_use]
    pub fn loop_points(&self) -> Option<[u64; 2]> {
        self.loop_points
    }

    /// Frames per second.
    #[must_use]
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Samples per frame: 1 (mono) or 2 (left, right).
    #[must_use]
    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// Frames in the clip.
    #[must_use]
    pub fn frames(&self) -> u64 {
        (self.samples.len() / usize::from(self.channels)) as u64
    }

    /// The interleaved samples.
    #[must_use]
    pub fn samples(&self) -> &[f32] {
        &self.samples
    }

    /// Frame `index` as left and right (a mono sample on both); `None` past the end.
    pub(crate) fn frame(&self, index: u64) -> Option<[f32; 2]> {
        let channels = usize::from(self.channels);
        let at = usize::try_from(index).ok()?.checked_mul(channels)?;
        let frame = self.samples.get(at..at.checked_add(channels)?)?;
        Some(match frame {
            [l, r] => [*l, *r],
            [m] => [*m, *m],
            _ => return None,
        })
    }
}
