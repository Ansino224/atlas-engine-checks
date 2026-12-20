//! The image type.

use atlas_core::{err, Result};

use crate::errors::INVALID_IMAGE;
use crate::{jpeg, jpeg_encode, png};

/// An 8-bit RGBA image, row-major, 4 bytes per pixel, top row first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl Image {
    /// Creates an image from RGBA bytes.
    ///
    /// # Errors
    /// `ATL-IMAGE-0001` if a dimension is zero or `rgba` is not exactly `width * height * 4`
    /// bytes.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self> {
        let expected = u64::from(width) * u64::from(height) * 4;
        if width == 0 || height == 0 || expected != rgba.len() as u64 {
            return Err(err!(
                INVALID_IMAGE,
                reason = format!(
                    "{width}x{height} needs {expected} bytes, got {}",
                    rgba.len()
                )
            ));
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    /// Width in pixels.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The pixel bytes, RGBA, row-major.
    #[must_use]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// The pixel at `(x, y)` (origin at the top left), or `None` outside the image.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let start = (y as usize * self.width as usize + x as usize) * 4;
        self.rgba[start..start + 4].try_into().ok()
    }

    /// Encodes the image as PNG.
    ///
    /// # Errors
    /// Never in practice (the image was validated on creation); kept as a `Result` so the
    /// encoder can reject what it cannot write.
    pub fn to_png(&self) -> Result<Vec<u8>> {
        png::encode_png(self.width, self.height, &self.rgba)
    }

    /// [`Image::to_png`] with `comment` kept in the file (an uncompressed `iTXt` chunk with the
    /// keyword `Comment`), which readers of the picture ignore.
    ///
    /// # Errors
    /// As [`Image::to_png`].
    pub fn to_png_with_comment(&self, comment: &str) -> Result<Vec<u8>> {
        Ok(png::with_comment(self.to_png()?, comment))
    }

    /// Encodes the image as a baseline JPEG with the own encoder: JFIF, YCbCr with 4:2:0 chroma,
    /// the standard quantisation tables scaled by `quality` (1 to 100, as libjpeg scales them) and
    /// the standard Huffman tables. Integer arithmetic only, so the bytes are the same on every
    /// machine. Alpha is dropped (JPEG has none): composite over a background first if it matters.
    ///
    /// # Errors
    /// `ATL-IMAGE-0001` if `quality` is outside 1 to 100.
    pub fn to_jpeg(&self, quality: u8) -> Result<Vec<u8>> {
        jpeg_encode::encode(self.width, self.height, &self.rgba, quality)
    }

    /// Decodes a PNG file of any standard colour type and bit depth (see the crate docs) into
    /// RGBA8.
    ///
    /// # Errors
    /// `ATL-IMAGE-0002` if the file is damaged (bad signature, damaged chunk or checksum,
    /// truncation), uses a size, colour type, bit depth or interlace method that is not allowed,
    /// or has a palette or colour key that does not fit the image.
    pub fn from_png(bytes: &[u8]) -> Result<Self> {
        let (width, height, rgba) = png::decode_png(bytes)?;
        Self::new(width, height, rgba)
    }

    /// Decodes a baseline or progressive JPEG (grey, YCbCr or CMYK) into RGBA8 through the
    /// adopted decoder; a side above `max_side` is refused from the header, before decoding.
    ///
    /// # Errors
    /// `ATL-IMAGE-0007` if the file is damaged, cut short, of a kind the decoder does not read
    /// or over the limit.
    pub fn from_jpeg(bytes: &[u8], max_side: u32) -> Result<Self> {
        let (width, height, rgba) = jpeg::decode(bytes, max_side)?;
        Self::new(width, height, rgba)
    }
}
