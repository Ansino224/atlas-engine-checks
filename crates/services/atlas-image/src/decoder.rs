//! The picture decoders behind one trait: own PNG, adopted JPEG. A caller chooses by the first
//! bytes ([`decoder_for`]), reads the size from the header to apply its limits first, then
//! decodes into an [`Image`]. A native JPEG decoder later replaces the adopted one behind the
//! same trait (importers design, section 12).

use atlas_core::{err, Result};

use crate::errors::INVALID_PNG;
use crate::{jpeg, Image};

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]; // fixed: the PNG signature
const JPEG_START: [u8; 3] = [0xff, 0xd8, 0xff]; // fixed: start of image and the first marker
const IHDR_END: usize = 24; // fixed: signature 8 + length 4 + name 4 + width 4 + height 4

/// A picture file format that decodes into an [`Image`].
pub trait PictureDecoder: Send + Sync {
    /// The format's short name, such as `png`.
    fn format(&self) -> &'static str;

    /// Whether `bytes` start like a file of this format.
    fn sniff(&self, bytes: &[u8]) -> bool;

    /// The width and height the header states, without decoding the pixels.
    ///
    /// # Errors
    /// The format's coded error when the header cannot be read.
    fn size(&self, bytes: &[u8]) -> Result<(u32, u32)>;

    /// Decodes the file; a side above `max_side` is refused.
    ///
    /// # Errors
    /// The format's coded error for a damaged or unsupported file or one over the limit.
    fn decode(&self, bytes: &[u8], max_side: u32) -> Result<Image>;
}

/// PNG, read by the own decoder.
#[derive(Clone, Copy, Debug, Default)]
pub struct Png;

/// JPEG, read by the adopted decoder.
#[derive(Clone, Copy, Debug, Default)]
pub struct Jpeg;

impl PictureDecoder for Png {
    fn format(&self) -> &'static str {
        "png"
    }

    fn sniff(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(&PNG_SIGNATURE)
    }

    fn size(&self, bytes: &[u8]) -> Result<(u32, u32)> {
        if !self.sniff(bytes) || bytes.len() < IHDR_END || &bytes[12..16] != b"IHDR" {
            return Err(err!(INVALID_PNG, reason = "the file has no PNG header"));
        }
        let word = |at: usize| {
            u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        Ok((word(16), word(20)))
    }

    fn decode(&self, bytes: &[u8], max_side: u32) -> Result<Image> {
        let (width, height) = self.size(bytes)?;
        if width.max(height) > max_side {
            return Err(err!(
                INVALID_PNG,
                reason =
                    format!("it is {width}x{height} pixels, over the limit of {max_side} per side")
            ));
        }
        Image::from_png(bytes)
    }
}

impl PictureDecoder for Jpeg {
    fn format(&self) -> &'static str {
        "jpeg"
    }

    fn sniff(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(&JPEG_START)
    }

    fn size(&self, bytes: &[u8]) -> Result<(u32, u32)> {
        jpeg::size(bytes)
    }

    fn decode(&self, bytes: &[u8], max_side: u32) -> Result<Image> {
        Image::from_jpeg(bytes, max_side)
    }
}

/// The decoder whose format `bytes` start with, if any.
#[must_use]
pub fn decoder_for(bytes: &[u8]) -> Option<&'static dyn PictureDecoder> {
    if Png.sniff(bytes) {
        Some(&Png)
    } else if Jpeg.sniff(bytes) {
        Some(&Jpeg)
    } else {
        None
    }
}
