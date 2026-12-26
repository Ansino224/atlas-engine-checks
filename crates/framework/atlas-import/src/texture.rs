//! The texture asset and the picture importers: PNG (own decoder) and JPEG (adopted decoder,
//! through the `atlas-image` decoder trait).

use atlas_core::{err, AtlasError, Result};
use atlas_history::Hash;
use atlas_image::{Image, Jpeg, MipLevel, PictureDecoder};

use crate::errors::{BAD_SIGNATURE, DAMAGED_JPEG, DAMAGED_PNG, TOO_LARGE};
use crate::importer::{Imported, Importer};
use crate::sampler::TextureSampler;
use crate::settings::{ColourSpace, ImportSettings};

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]; // fixed: the PNG signature
const HASH_TAG: &[u8] = b"atlas.texture.v1"; // fixed: versions the content hash; change it when the layout changes
const IHDR_END: usize = 24; // fixed: signature 8 + length 4 + name 4 + width 4 + height 4

/// How the channels of a pixel are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ChannelLayout {
    /// Red, green, blue, alpha; 8 bits each.
    Rgba8,
}

/// An imported texture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureAsset {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Channel layout of `data`.
    pub channels: ChannelLayout,
    /// Colour space of the colour channels.
    pub colour_space: ColourSpace,
    /// Row-major pixels, top row first.
    pub data: Vec<u8>,
    /// How it is sampled (from the import settings).
    pub sampler: TextureSampler,
    /// Hash of the size, the flags, the sampler and the pixels.
    pub content_hash: Hash,
}

impl TextureAsset {
    /// Builds a texture and its content hash.
    ///
    /// # Errors
    /// An internal error if `data` is not `width * height * 4` bytes.
    pub fn new(width: u32, height: u32, colour_space: ColourSpace, data: Vec<u8>) -> Result<Self> {
        Self::sampled(width, height, colour_space, data, TextureSampler::default())
    }

    /// Builds a texture with its sampler and its content hash (a default sampler adds nothing
    /// to the hash).
    ///
    /// # Errors
    /// An internal error if `data` is not `width * height * 4` bytes.
    pub fn sampled(
        width: u32,
        height: u32,
        colour_space: ColourSpace,
        data: Vec<u8>,
        sampler: TextureSampler,
    ) -> Result<Self> {
        let expected = u64::from(width) * u64::from(height) * 4;
        if data.len() as u64 != expected {
            return Err(AtlasError::Internal(format!(
                "a {width}x{height} RGBA texture needs {expected} bytes, got {}",
                data.len()
            )));
        }
        let mut input = Vec::with_capacity(HASH_TAG.len() + 10 + data.len());
        input.extend_from_slice(HASH_TAG);
        input.extend_from_slice(&width.to_le_bytes());
        input.extend_from_slice(&height.to_le_bytes());
        input.push(0); // Rgba8
        input.push(match colour_space {
            ColourSpace::Srgb => 0,
            ColourSpace::Linear => 1,
        });
        input.extend_from_slice(&sampler.hash_bytes());
        input.extend_from_slice(&data);
        Ok(Self {
            width,
            height,
            channels: ChannelLayout::Rgba8,
            colour_space,
            data,
            sampler,
            content_hash: Hash::of(&input),
        })
    }
}

/// The size a PNG header claims, if the file is long enough to have one.
fn claimed_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < IHDR_END || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let word =
        |at: usize| u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    Some((word(16), word(20)))
}

/// The texture of a decoded picture: halved with the mip filter until its longest side fits
/// `max_size` (0 keeps it), with the sampler of the settings.
fn texture_of(image: &Image, settings: &ImportSettings) -> Result<Imported> {
    let srgb = settings.colour_space == ColourSpace::Srgb;
    let mut level = MipLevel::new(image.width(), image.height(), image.rgba().to_vec())?;
    if settings.max_size > 0 {
        level = level.fit(srgb, settings.max_size);
    }
    let texture = TextureAsset::sampled(
        level.width(),
        level.height(),
        settings.colour_space,
        level.into_rgba(),
        settings.sampler,
    )?;
    Ok(Imported::Texture(texture))
}

/// Imports PNG files.
#[derive(Clone, Copy, Debug, Default)]
pub struct TextureImporter;

impl Importer for TextureImporter {
    fn id(&self) -> &'static str {
        "atlas.texture.png"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["png"]
    }

    fn import(&self, bytes: &[u8], settings: &ImportSettings) -> Result<Imported> {
        if bytes.len() < SIGNATURE.len() || bytes[..SIGNATURE.len()] != SIGNATURE {
            return Err(err!(
                BAD_SIGNATURE,
                reason = "the file does not start with the PNG signature"
            ));
        }
        if let Some((width, height)) = claimed_size(bytes) {
            if width.max(height) > settings.max_side {
                return Err(err!(
                    TOO_LARGE,
                    width = width,
                    height = height,
                    limit = settings.max_side
                ));
            }
        }
        let image = Image::from_png(bytes)
            .map_err(|error| err!(DAMAGED_PNG, reason = error.to_diagnostic().message))?;
        texture_of(&image, settings)
    }
}

/// Imports JPEG files (baseline and progressive; EXIF orientation is not applied).
#[derive(Clone, Copy, Debug, Default)]
pub struct JpegImporter;

impl Importer for JpegImporter {
    fn id(&self) -> &'static str {
        "atlas.texture.jpeg"
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["jpg", "jpeg"]
    }

    fn import(&self, bytes: &[u8], settings: &ImportSettings) -> Result<Imported> {
        let damaged =
            |error: AtlasError| err!(DAMAGED_JPEG, reason = error.to_diagnostic().message);
        if !Jpeg.sniff(bytes) {
            return Err(err!(
                DAMAGED_JPEG,
                reason = "the file does not start with the JPEG markers"
            ));
        }
        let (width, height) = Jpeg.size(bytes).map_err(damaged)?;
        if width.max(height) > settings.max_side {
            return Err(err!(
                TOO_LARGE,
                width = width,
                height = height,
                limit = settings.max_side
            ));
        }
        let image = Jpeg.decode(bytes, settings.max_side).map_err(damaged)?;
        texture_of(&image, settings)
    }
}

/// Imports a picture whose format is known only from its bytes (an image inside a model): a
/// JPEG by its first bytes, anything else as a PNG.
///
/// # Errors
/// The error of the importer of that format.
pub(crate) fn import_picture(bytes: &[u8], settings: &ImportSettings) -> Result<Imported> {
    if Jpeg.sniff(bytes) {
        JpegImporter.import(bytes, settings)
    } else {
        TextureImporter.import(bytes, settings)
    }
}
