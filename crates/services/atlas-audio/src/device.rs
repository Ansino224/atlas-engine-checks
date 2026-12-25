//! The sound card through `cpal` (feature `device`, ADR 0044). No `cpal` type leaves this file.
//!
//! The mixer runs on the engine's audio thread (`thread.rs`, AU-P1), which opens this output
//! and writes into a [`SampleRing`]; the device's callback, on cpal's own thread, only reads the
//! ring (wait-free, no allocation, no lock) and writes silence when it is empty (an underrun,
//! counted). The ring holds at most [`TARGET_MS`](crate::TARGET_MS) of sound; the audio thread
//! keeps about `LEAD_MS` in it, so that is the added latency. Stereo is
//! written to the first two channels of the device (a mono device gets their average; others
//! are silent). A device that fails or stops being the default is opened again
//! (`crate::reopen`, L-audio-04).

use std::any::Any;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use atlas_core::{err, AtlasError, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};

use crate::errors::DEVICE;
use crate::output::AudioOutput;
use crate::reopen::{Backend, Feed, Reopen};
use crate::ring::SampleRing;

fn device_error(reason: impl std::fmt::Display) -> AtlasError {
    err!(DEVICE, reason = reason)
}

/// Fills one device buffer from the ring.
fn fill<T: SizedSample + FromSample<f32>>(
    data: &mut [T],
    channels: usize,
    ring: &SampleRing,
    underruns: &AtomicU64,
) {
    let mut short = false;
    for frame in data.chunks_mut(channels.max(1)) {
        let (l, r) = if ring.len() >= 2 {
            (ring.pop().unwrap_or(0.0), ring.pop().unwrap_or(0.0))
        } else {
            short = true;
            (0.0, 0.0)
        };
        let l = l.clamp(-1.0, 1.0);
        let r = r.clamp(-1.0, 1.0);
        match frame {
            [mono] => *mono = T::from_sample((l + r) * 0.5),
            [left, right, rest @ ..] => {
                *left = T::from_sample(l);
                *right = T::from_sample(r);
                rest.fill(T::EQUILIBRIUM);
            }
            [] => {}
        }
    }
    if short {
        underruns.fetch_add(1, Ordering::Relaxed);
    }
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    feed: &Feed,
) -> Result<cpal::Stream> {
    let channels = usize::from(config.channels);
    let (ring, underruns) = (Arc::clone(&feed.ring), Arc::clone(&feed.underruns));
    let lost = Arc::clone(&feed.lost);
    device
        .build_output_stream::<T, _, _>(
            config,
            move |data: &mut [T], _| fill(data, channels, &ring, &underruns),
            // Unplugged or switched: the audio thread opens the default device again.
            move |_| lost.store(true, Ordering::Relaxed),
            None,
        )
        .map_err(device_error)
}

/// The system's default output device through `cpal`.
struct Cpal {
    host: cpal::Host,
}

impl Cpal {
    fn device(&self) -> Result<cpal::Device> {
        self.host
            .default_output_device()
            .ok_or_else(|| device_error("there is no default output device"))
    }
}

impl Backend for Cpal {
    fn default_device(&mut self) -> Option<String> {
        let device = self.host.default_output_device()?;
        Some(
            device
                .id()
                .map_or_else(|_| String::new(), |id| id.to_string()),
        )
    }

    fn default_rate(&mut self) -> Result<u32> {
        let config = self
            .device()?
            .default_output_config()
            .map_err(device_error)?;
        Ok(config.config().sample_rate)
    }

    fn start(&mut self, feed: &Feed) -> Result<Box<dyn Any + Send>> {
        let device = self.device()?;
        let supported = device.default_output_config().map_err(device_error)?;
        let format = supported.sample_format();
        let config = supported.config();
        let stream = match format {
            SampleFormat::F32 => build::<f32>(&device, config, feed)?,
            SampleFormat::I16 => build::<i16>(&device, config, feed)?,
            SampleFormat::U16 => build::<u16>(&device, config, feed)?,
            other => {
                return Err(device_error(format!(
                    "its sample format {other} is not supported"
                )))
            }
        };
        stream.play().map_err(device_error)?;
        Ok(Box::new(stream))
    }
}

/// The default output device of the system, playing what the mixer writes, opened again when
/// it fails or the default device changes, and later when there was none.
pub struct DeviceOutput {
    inner: Reopen<Cpal>,
}

impl std::fmt::Debug for DeviceOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceOutput")
            .field("rate", &self.inner.sample_rate())
            .field("playing", &self.inner.is_playing())
            .field("reopened", &self.inner.reopened())
            .finish_non_exhaustive()
    }
}

impl DeviceOutput {
    /// Opens the default output device at its own rate and starts it. Without a usable one
    /// ([`DeviceOutput::take_missing`]) the output is silent until there is one.
    #[must_use]
    pub fn open() -> Self {
        Self {
            inner: Reopen::open(Cpal {
                host: cpal::default_host(),
            }),
        }
    }

    /// Why no device played from the start, once: `ATL-AUDIO-0008` when there was no output device, its
    /// format is not float or 16-bit, or the stream could not start; `None` when one did.
    pub fn take_missing(&mut self) -> Option<AtlasError> {
        self.inner.take_missing()
    }

    /// Whether a device is open and playing (`false` while there is none).
    #[must_use]
    pub fn is_playing(&self) -> bool {
        self.inner.is_playing()
    }

    /// Times a device was opened after the start: none was there, it failed or the default
    /// device changed.
    #[must_use]
    pub fn reopened(&self) -> u64 {
        self.inner.reopened()
    }
}

impl AudioOutput for DeviceOutput {
    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }

    fn frames_wanted(&mut self, due: usize) -> usize {
        self.inner.frames_wanted(due)
    }

    fn write(&mut self, stereo: &[f32]) -> Result<()> {
        self.inner.write(stereo)
    }

    fn underruns(&self) -> u64 {
        self.inner.underruns()
    }

    fn queued(&self) -> Option<usize> {
        self.inner.queued()
    }
}
