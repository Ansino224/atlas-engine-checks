//! The sound product (AU-P5b, feature `audio`): a cooked sound as the bytes of a pack's entry
//! ([`EntryKind::CookedSound`](crate::EntryKind)), made by the sound importer of `atlas-import` and
//! read by a run without an importer.
//!
//! Little endian:
//!
//! ```text
//! `ATLSOUND`, version u32, rate u32, frames u64, channels u16, load (u8: 0 decoded, 1 compressed,
//! 2 streamed), loop (u8: 0 none, 1 and its first frame u64 and the frame after its last u64),
//! size of the sound u64, the sound (a WAV, QOA or Ogg Vorbis file), nothing after it
//! ```
//!
//! The reader treats the bytes as untrusted: the size is the one of the bytes there are, every
//! number is checked, and the header of the sound must say the same rate, channels and frames.
//! Its samples are read by the decoders of `atlas-audio`, which check them as they decode.

use atlas_audio::{open_decoder, LoadType, MAX_DECODE_FRAMES};
use atlas_core::{err, AtlasError, Result};

use crate::errors::PRODUCT_DAMAGED;

/// The version of the sound product this build writes and the newest it reads.
pub const SOUND_PRODUCT_VERSION: u32 = 1; // fixed: raised with a fixture and a pack version
/// The first bytes of a sound product.
const MARK: [u8; 8] = *b"ATLSOUND"; // fixed: the layout above

/// A cooked sound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundProduct {
    /// Frames per second.
    pub rate: u32,
    /// Samples per frame: 1 or 2.
    pub channels: u16,
    /// Frames.
    pub frames: u64,
    /// How a run holds it; [`LoadType::Auto`] is written as decoded.
    pub load: LoadType,
    /// The frames a looping play repeats, the last one not included.
    pub loop_points: Option<[u64; 2]>,
    /// The sound: a WAV, QOA or Ogg Vorbis file.
    pub data: Vec<u8>,
}

/// The bytes of a sound product.
#[must_use]
pub fn encode_sound_product(product: &SoundProduct) -> Vec<u8> {
    let mut out = Vec::with_capacity(product.data.len() + 64);
    out.extend_from_slice(&MARK);
    out.extend_from_slice(&SOUND_PRODUCT_VERSION.to_le_bytes());
    out.extend_from_slice(&product.rate.to_le_bytes());
    out.extend_from_slice(&product.frames.to_le_bytes());
    out.extend_from_slice(&product.channels.to_le_bytes());
    out.push(match product.load {
        LoadType::Auto | LoadType::Decoded => 0,
        LoadType::Compressed => 1,
        LoadType::Streamed => 2,
    });
    out.push(u8::from(product.loop_points.is_some()));
    for frame in product.loop_points.into_iter().flatten() {
        out.extend_from_slice(&frame.to_le_bytes());
    }
    out.extend_from_slice(&(product.data.len() as u64).to_le_bytes());
    out.extend_from_slice(&product.data);
    out
}

/// The bytes still to read of the product `file`.
struct Reader<'a> {
    file: &'a str,
    bytes: &'a [u8],
}

impl Reader<'_> {
    fn damaged(&self, reason: impl std::fmt::Display) -> AtlasError {
        err!(PRODUCT_DAMAGED, path = self.file, reason = reason)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let Some((head, rest)) = self.bytes.split_first_chunk::<N>() else {
            return Err(self.damaged("it ends early"));
        };
        self.bytes = rest;
        Ok(*head)
    }

    fn u32(&mut self) -> Result<u32> {
        self.array().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Result<u64> {
        self.array().map(u64::from_le_bytes)
    }
}

/// The sound of a product; `file` names the entry in the errors.
///
/// # Errors
/// `ATL-PACK-0013` for a product that is not whole, contradicts itself or is of another version;
/// the errors of the decoders (`ATL-AUDIO-*`) for a sound whose header is damaged.
pub fn decode_sound_product(file: &str, bytes: &[u8]) -> Result<SoundProduct> {
    let mut r = Reader { file, bytes };
    if r.array()? != MARK {
        return Err(r.damaged("it does not start with the mark of its kind"));
    }
    let version = r.u32()?;
    if version != SOUND_PRODUCT_VERSION {
        return Err(r.damaged(format!(
            "it has version {version}, and this engine reads {SOUND_PRODUCT_VERSION}"
        )));
    }
    let (rate, frames) = (r.u32()?, r.u64()?);
    let channels = r.array().map(u16::from_le_bytes)?;
    let load = match r.array()? {
        [0] => LoadType::Decoded,
        [1] => LoadType::Compressed,
        [2] => LoadType::Streamed,
        [other] => return Err(r.damaged(format!("it has the unknown load type {other}"))),
    };
    let loop_points = match r.array()? {
        [0] => None,
        [1] => Some([r.u64()?, r.u64()?]),
        [other] => return Err(r.damaged(format!("it has the unknown loop flag {other}"))),
    };
    if loop_points.is_some_and(|[start, end]| start >= end || end > frames) {
        return Err(r.damaged("its loop is not inside the sound"));
    }
    if r.u64()? != r.bytes.len() as u64 {
        return Err(r.damaged("the size of its sound is not the one it says"));
    }
    if frames > MAX_DECODE_FRAMES {
        return Err(r.damaged("it is longer than a decode holds"));
    }
    let sound = open_decoder(file, r.bytes)?;
    let other_frames = sound.frames().is_some_and(|found| found != frames);
    if (sound.rate(), sound.channels()) != (rate, channels) || other_frames {
        return Err(r.damaged("its sound has another rate, channel count or length"));
    }
    drop(sound);
    Ok(SoundProduct {
        rate,
        channels,
        frames,
        load,
        loop_points,
        data: r.bytes.to_vec(),
    })
}

#[cfg(test)]
#[path = "sound_product_tests.rs"]
mod tests;
