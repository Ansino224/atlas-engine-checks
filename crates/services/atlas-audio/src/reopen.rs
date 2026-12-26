//! A device output that survives its device (L-audio-04, audio-system section 3): when the
//! stream reports an error (the device was unplugged) or the system's default output device
//! changes, the stream is dropped and the default device is opened again, at its own rate (the
//! engine's mixer follows it). A run that starts with no device finds one the same way (RR-9).
//! Until a device is there the mix keeps running and is dropped, so time and voices go on as with
//! the null output.
//!
//! A device is always closed for one call of `frames_wanted` before another is opened, so the
//! audio thread sees it go and catches up with the game once the new one plays (`Pump`).
//!
//! The system side is a [`Backend`] (`cpal` in `device`, a fake in the tests), so the policy is
//! tested without a sound card.

use std::any::Any;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use atlas_core::{AtlasError, Result};

use crate::output::AudioOutput;
use crate::ring::SampleRing;

/// Milliseconds of sound kept ahead of the device.
pub const TARGET_MS: u32 = 50; // fixed: above a 60 Hz frame (17 ms) with room for a late one; a setting with the latency presets later

/// Mix calls between two looks at the system's default device (about half a second at 60 Hz).
pub(crate) const CHECK_EVERY: u32 = 30; // fixed: listing devices costs a system call; a lost stream is seen at once

/// The rate the mix goes on at while no device was ever open.
pub(crate) const SILENT_RATE: u32 = 48_000; // fixed: the common device rate, as the null output of a run

/// What a stream reads and reports: the ring the mixer fills, the underrun count and the flag
/// its error callback sets.
#[derive(Clone, Debug)]
pub(crate) struct Feed {
    pub ring: Arc<SampleRing>,
    pub underruns: Arc<AtomicU64>,
    pub lost: Arc<AtomicBool>,
}

/// The system's side of a device output.
pub(crate) trait Backend: Send {
    /// The identity of the current default output device, or `None` when there is none.
    fn default_device(&mut self) -> Option<String>;

    /// The rate of the current default output device.
    ///
    /// # Errors
    /// `ATL-AUDIO-0008` when there is no usable device.
    fn default_rate(&mut self) -> Result<u32>;

    /// Opens the default device and starts a stream that plays `feed`; the returned value
    /// keeps it playing until it is dropped.
    ///
    /// # Errors
    /// `ATL-AUDIO-0008` when the device cannot be opened or started.
    fn start(&mut self, feed: &Feed) -> Result<Box<dyn Any + Send>>;
}

/// A device output that re-opens its device.
pub(crate) struct Reopen<B> {
    backend: B,
    feed: Feed,
    rate: u32,
    target_frames: usize,
    stream: Option<Box<dyn Any + Send>>,
    device: Option<String>,
    calls: u32,
    reopened: u64,
    /// The last device was closed in the call before: look for the next one now.
    look: bool,
    /// Why no device played from the start.
    missing: Option<AtlasError>,
}

impl<B: Backend> Reopen<B> {
    /// Opens the default device; without a usable one ([`Reopen::take_missing`]) the output is silent
    /// and looks for one at each check.
    pub(crate) fn open(backend: B) -> Self {
        let mut output = Self {
            backend,
            feed: Feed {
                ring: Arc::new(SampleRing::new(2)),
                underruns: Arc::new(AtomicU64::new(0)),
                lost: Arc::new(AtomicBool::new(false)),
            },
            rate: SILENT_RATE,
            target_frames: 0,
            stream: None,
            device: None,
            calls: 0,
            reopened: 0,
            look: false,
            missing: None,
        };
        output.missing = output.start().err();
        output
    }

    /// Why no device played from the start, once: `ATL-AUDIO-0008`, or `None` when one did.
    pub(crate) fn take_missing(&mut self) -> Option<AtlasError> {
        self.missing.take()
    }

    /// Opens the current default device with a new feed sized for its rate.
    fn start(&mut self) -> Result<()> {
        self.device = self.backend.default_device();
        let rate = self.backend.default_rate()?;
        let target_frames = (u64::from(rate) * u64::from(TARGET_MS) / 1000) as usize;
        let feed = Feed {
            ring: Arc::new(SampleRing::new(target_frames * 2 * 4)),
            underruns: Arc::clone(&self.feed.underruns),
            lost: Arc::new(AtomicBool::new(false)),
        };
        let stream = self.backend.start(&feed)?;
        self.feed = feed;
        self.rate = rate;
        self.target_frames = target_frames;
        self.stream = Some(stream);
        Ok(())
    }

    /// Closes the device when its stream was lost or (at each check) the default device changed,
    /// and opens the default one at the next call and then at each check.
    fn recover(&mut self) {
        self.calls = self.calls.wrapping_add(1);
        let lost = self.feed.lost.swap(false, Ordering::Relaxed);
        let check = self.calls.is_multiple_of(CHECK_EVERY);
        if self.stream.is_some() {
            if lost || (check && self.backend.default_device() != self.device) {
                self.stream = None;
                self.look = true;
            }
        } else if (std::mem::take(&mut self.look) || check) && self.start().is_ok() {
            self.reopened += 1;
        }
    }

    /// Whether a device is open and playing.
    pub(crate) fn is_playing(&self) -> bool {
        self.stream.is_some()
    }

    /// Times a device was opened after the start.
    pub(crate) fn reopened(&self) -> u64 {
        self.reopened
    }
}

impl<B: Backend> AudioOutput for Reopen<B> {
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn frames_wanted(&mut self, due: usize) -> usize {
        self.recover();
        if self.stream.is_none() {
            return due;
        }
        self.target_frames.saturating_sub(self.feed.ring.len() / 2)
    }

    fn write(&mut self, stereo: &[f32]) -> Result<()> {
        if self.stream.is_none() {
            return Ok(());
        }
        // Whole frames only, so the reader never sees a left without its right.
        let ring = &self.feed.ring;
        let room = (ring.capacity() - ring.len()) / 2 * 2;
        for sample in &stereo[..stereo.len().min(room) / 2 * 2] {
            ring.push(*sample);
        }
        Ok(())
    }

    fn underruns(&self) -> u64 {
        self.feed.underruns.load(Ordering::Relaxed)
    }

    fn queued(&self) -> Option<usize> {
        self.stream.as_ref().map(|_| self.feed.ring.len() / 2)
    }
}

#[cfg(test)]
#[path = "reopen_tests.rs"]
mod tests;
