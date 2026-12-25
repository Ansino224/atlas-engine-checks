//! Where the mix goes: the [`AudioOutput`] trait (the `AudioDevice` of audio-system section 3)
//! and the two outputs that need no device, [`NullOutput`] (servers, headless runs) and
//! [`OfflineOutput`] (tests, golden files). The sound card is `DeviceOutput` (feature
//! `device`).

use atlas_core::Result;

/// A consumer of interleaved stereo `f32` frames at a fixed rate. It can move to another thread: a
/// window run ticks, and gives its sound, away from the thread that opened it.
pub trait AudioOutput: Send {
    /// Frames per second it plays.
    fn sample_rate(&self) -> u32;

    /// How many frames to mix now, given that the simulation made `due` frames of time pass:
    /// `due` for an output with no clock of its own, the room in its buffer for a device.
    fn frames_wanted(&mut self, due: usize) -> usize;

    /// Takes `stereo.len() / 2` frames.
    ///
    /// # Errors
    /// The output failed (a device that is gone).
    fn write(&mut self, stereo: &[f32]) -> Result<()>;

    /// Everything written so far, for an output that keeps it.
    fn samples(&self) -> Option<&[f32]> {
        None
    }

    /// Times the device found its buffer empty.
    fn underruns(&self) -> u64 {
        0
    }

    /// Frames written and not yet played, for an output with a clock of its own (a device
    /// that is playing); `None` otherwise. The audio thread keeps it from running dry.
    fn queued(&self) -> Option<usize> {
        None
    }
}

/// Drops what it is given: the output of a run with no sound card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NullOutput {
    rate: u32,
}

impl NullOutput {
    /// A null output at `rate`.
    #[must_use]
    pub fn new(rate: u32) -> Self {
        Self { rate }
    }
}

impl AudioOutput for NullOutput {
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn frames_wanted(&mut self, due: usize) -> usize {
        due
    }

    fn write(&mut self, _stereo: &[f32]) -> Result<()> {
        Ok(())
    }
}

/// Keeps everything it is given, as fast as it is mixed: a deterministic render.
#[derive(Clone, Debug, PartialEq)]
pub struct OfflineOutput {
    rate: u32,
    samples: Vec<f32>,
}

impl OfflineOutput {
    /// An empty render at `rate`.
    #[must_use]
    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            samples: Vec::new(),
        }
    }
}

impl AudioOutput for OfflineOutput {
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn frames_wanted(&mut self, due: usize) -> usize {
        due
    }

    fn write(&mut self, stereo: &[f32]) -> Result<()> {
        self.samples.extend_from_slice(stereo);
        Ok(())
    }

    fn samples(&self) -> Option<&[f32]> {
        Some(&self.samples)
    }
}
