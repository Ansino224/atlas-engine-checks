//! The decoders behind one trait (AU-P3): WAV (PCM, float, IMA ADPCM), QOA and Ogg Vorbis
//! (feature `vorbis`), all own. A later own decoder (FLAC, MP3, Opus) is one more
//! [`SoundFormat`] and one more [`Decoder`].
//!
//! [`decode`] finds the format from the first bytes, not the file name, so a sound renamed by
//! hand still plays; a known format that no decoder reads (FLAC, MP3, Ogg Opus) is named in
//! `ATL-AUDIO-0012` instead of being called a damaged WAV file.

use atlas_core::{err, AtlasError, Result};

use crate::clip::{Clip, MAX_RATE, MIN_RATE};
use crate::errors::UNSUPPORTED_SOUND;
use crate::qoa::QoaDecoder;
use crate::wav::{self, WavDecoder};

/// The longest sound [`decode`] holds in memory: one hour at 48 kHz. Longer sounds stream.
pub const MAX_DECODE_FRAMES: u64 = 48_000 * 3600; // fixed: bounds the memory a damaged or hostile file can ask for

/// A sound decoder: interleaved `f32` frames in [-1, 1], a few at a time.
pub trait Decoder: Send {
    /// Frames per second.
    fn rate(&self) -> u32;

    /// Samples per frame: 1 or 2.
    fn channels(&self) -> u16;

    /// Frames in the sound, when the header says (a QOA file of unknown length does not).
    fn frames(&self) -> Option<u64>;

    /// Appends the next frames to `out`, interleaved; returns how many, 0 at the end.
    ///
    /// # Errors
    /// A coded `ATL-AUDIO-*` error for a damaged file, never a panic.
    fn decode_next(&mut self, out: &mut Vec<f32>) -> Result<usize>;

    /// Goes back to the first frame.
    ///
    /// # Errors
    /// As [`Decoder::decode_next`].
    fn rewind(&mut self) -> Result<()>;
}

/// A sound file format, found from its first bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SoundFormat {
    /// RIFF WAVE.
    Wav,
    /// QOA, the Quite OK Audio format.
    Qoa,
    /// Vorbis I in an Ogg container.
    OggVorbis,
}

impl SoundFormat {
    /// The format of `bytes`, from its magic; `None` when it is none of these.
    #[must_use]
    pub fn detect(bytes: &[u8]) -> Option<Self> {
        match bytes.get(..4)? {
            b"RIFF" => Some(Self::Wav),
            b"qoaf" => Some(Self::Qoa),
            // An Ogg stream whose first packet is a Vorbis identification header.
            b"OggS" if is_vorbis(bytes) => Some(Self::OggVorbis),
            _ => None,
        }
    }
}

/// True when the first Ogg page carries `\x01vorbis`.
fn is_vorbis(bytes: &[u8]) -> bool {
    let Some(&segments) = bytes.get(26) else {
        return false;
    };
    let body = 27 + usize::from(segments);
    bytes.get(body..body + 7) == Some(b"\x01vorbis")
}

/// What a file that no decoder reads looks like, when it is a known format.
fn known_other(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"fLaC") {
        Some("FLAC")
    } else if bytes.starts_with(b"ID3") || matches!(bytes, [0xff, b, ..] if b & 0xe0 == 0xe0) {
        Some("MP3")
    } else if bytes.starts_with(b"OggS") {
        Some("an Ogg stream other than Vorbis (for example Opus)")
    } else {
        None
    }
}

pub(crate) fn unsupported(name: &str, what: impl std::fmt::Display) -> AtlasError {
    err!(UNSUPPORTED_SOUND, name = name, what = what)
}

/// Checks the layout a decoder found: 1 or 2 channels at 8000 to 192000 Hz.
pub(crate) fn check_sound(name: &str, format: &str, rate: u32, channels: u16) -> Result<()> {
    if channels != 1 && channels != 2 {
        return Err(unsupported(
            name,
            format!("{format} with {channels} channels"),
        ));
    }
    if !(MIN_RATE..=MAX_RATE).contains(&rate) {
        return Err(unsupported(name, format!("{format} at {rate} Hz")));
    }
    Ok(())
}

/// The error for a sound longer than a decode may hold.
pub(crate) fn too_long(name: &str, max_frames: u64) -> AtlasError {
    unsupported(name, format!("longer than {max_frames} frames"))
}

/// A decoder over the bytes of a sound file, of the format its first bytes name. `name` is how
/// errors name it.
///
/// # Errors
/// The format's header errors; `ATL-AUDIO-0012` for a known format that no decoder reads (or
/// Ogg Vorbis without the `vorbis` feature); a file that is nothing known is read as WAV, so
/// its error is `ATL-AUDIO-0001`.
pub fn open_decoder<'a, B>(name: &str, bytes: B) -> Result<Box<dyn Decoder + 'a>>
where
    B: AsRef<[u8]> + Send + 'a,
{
    let decoder: Box<dyn Decoder + 'a> = match SoundFormat::detect(bytes.as_ref()) {
        Some(SoundFormat::Qoa) => Box::new(QoaDecoder::new(name, bytes)?),
        Some(SoundFormat::OggVorbis) => open_vorbis(name, bytes)?,
        Some(SoundFormat::Wav) => Box::new(WavDecoder::new(name, bytes)?),
        None => match known_other(bytes.as_ref()) {
            Some(what) => return Err(unsupported(name, what)),
            None => Box::new(WavDecoder::new(name, bytes)?),
        },
    };
    Ok(decoder)
}

#[cfg(feature = "vorbis")]
fn open_vorbis<'a, B>(name: &str, bytes: B) -> Result<Box<dyn Decoder + 'a>>
where
    B: AsRef<[u8]> + Send + 'a,
{
    Ok(Box::new(crate::vorbis::VorbisDecoder::new(name, bytes)?))
}

#[cfg(not(feature = "vorbis"))]
fn open_vorbis<'a, B>(name: &str, _bytes: B) -> Result<Box<dyn Decoder + 'a>>
where
    B: AsRef<[u8]> + Send + 'a,
{
    Err(unsupported(
        name,
        "Ogg Vorbis, and the vorbis feature is off",
    ))
}

/// Decodes a whole sound file held in memory (WAV, QOA or Ogg Vorbis, found from its bytes), at
/// most [`MAX_DECODE_FRAMES`]. `name` is how errors name it.
///
/// # Errors
/// As [`open_decoder`] and the decoder; `ATL-AUDIO-0012` when it is longer than the limit.
pub fn decode(name: &str, bytes: &[u8]) -> Result<Clip> {
    decode_with_limit(name, bytes, MAX_DECODE_FRAMES)
}

/// [`decode`] with another limit: a sound longer than `max_frames` is refused before more than
/// that is held (a hostile file cannot ask for unbounded memory).
///
/// # Errors
/// As [`decode`].
pub fn decode_with_limit(name: &str, bytes: &[u8], max_frames: u64) -> Result<Clip> {
    if SoundFormat::detect(bytes) == Some(SoundFormat::Wav) {
        return wav::decode(name, bytes, max_frames);
    }
    let mut decoder = open_decoder(name, bytes)?;
    if decoder.frames().is_some_and(|frames| frames > max_frames) {
        return Err(too_long(name, max_frames));
    }
    let channels = decoder.channels();
    let mut samples = Vec::new();
    let limit = max_frames.saturating_mul(u64::from(channels));
    while decoder.decode_next(&mut samples)? > 0 {
        if samples.len() as u64 > limit {
            return Err(too_long(name, max_frames));
        }
    }
    Ok(Clip::from_parts(decoder.rate(), channels, samples))
}
