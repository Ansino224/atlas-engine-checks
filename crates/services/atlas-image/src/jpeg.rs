//! The JPEG adapter: the only file that names the adopted decoder (`zune-jpeg`, exact pin, built
//! without its `x86` and `neon` features, so the crate forbids unsafe code and has no CPU
//! dispatch: one scalar path gives the same pixels on every machine). Baseline and progressive
//! files, grey, YCbCr and CMYK, out as RGBA8. EXIF orientation is not applied.

use atlas_core::{err, AtlasError, Result};
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

use crate::errors::INVALID_JPEG;

fn invalid(reason: impl std::fmt::Display) -> AtlasError {
    err!(INVALID_JPEG, reason = reason)
}

fn options(max_side: u32) -> DecoderOptions {
    let side = usize::try_from(max_side).unwrap_or(usize::MAX);
    DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .set_max_width(side)
        .set_max_height(side)
}

/// The size a JPEG header states, without decoding the pixels.
///
/// # Errors
/// `ATL-IMAGE-0007` if the header cannot be read.
pub(crate) fn size(bytes: &[u8]) -> Result<(u32, u32)> {
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options(u32::MAX));
    decoder.decode_headers().map_err(invalid)?;
    let info = decoder
        .info()
        .ok_or_else(|| invalid("the header has no frame"))?;
    Ok((u32::from(info.width), u32::from(info.height)))
}

/// Decodes a JPEG into RGBA8; a side above `max_side` is refused from the header, before the
/// pixels are allocated.
///
/// # Errors
/// `ATL-IMAGE-0007` for a file that is damaged, cut short, of a kind the decoder does not read,
/// or larger than `max_side`.
pub(crate) fn decode(bytes: &[u8], max_side: u32) -> Result<(u32, u32, Vec<u8>)> {
    let (width, height) = size(bytes)?;
    if width.max(height) > max_side {
        return Err(invalid(format!(
            "it is {width}x{height} pixels, over the limit of {max_side} per side"
        )));
    }
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options(max_side));
    let rgba = decoder.decode().map_err(invalid)?;
    let expected = u64::from(width) * u64::from(height) * 4;
    if rgba.len() as u64 != expected {
        return Err(invalid(format!(
            "it decoded to {} bytes, not the {expected} of {width}x{height} RGBA",
            rgba.len()
        )));
    }
    Ok((width, height, rgba))
}
