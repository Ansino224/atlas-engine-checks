//! PNG writer for 8-bit RGBA images (stored deflate blocks) and reader for PNG files.
//!
//! The writer is what lets a render be inspected as a picture. The reader takes real files:
//! compressed data (own inflate), all five scanline filters, every colour type and bit depth
//! the standard allows (grayscale 1 to 16, RGB 8 and 16, palette 1 to 8, gray with alpha, RGBA),
//! the colour keys of grayscale and RGB images, and Adam7 interlacing. Everything is returned as
//! RGBA8: 16-bit samples keep their high byte, sub-byte grayscale is scaled to 0 to 255, palette
//! indices are looked up. A parser of files that someone else wrote must not guess, so limits
//! are checked before anything is allocated.

use atlas_core::{err, Result};

use crate::errors::{INVALID_IMAGE, INVALID_PNG};
use crate::inflate::{adler32, zlib_raw};

const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
/// Largest payload of one stored deflate block.
// fixed: size limit of a stored deflate block
const STORED_BLOCK: usize = 65_535;
/// Largest side and largest pixel count the reader accepts.
// tunable: image.max_side (planned)
const MAX_SIDE: u32 = 16_384;
// tunable: image.max_pixels (planned)
const MAX_PIXELS: u64 = 64 * 1024 * 1024;
/// The seven Adam7 passes as (first column, first row, column step, row step) (PNG
/// specification, section 8.2).
// fixed: the interlace pattern of the standard
const ADAM7: [(usize, usize, usize, usize); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];
/// The single pass of a non-interlaced image: every pixel.
// fixed: the non-interlaced layout of the standard
const WHOLE_IMAGE: [(usize, usize, usize, usize); 1] = [(0, 0, 1, 1)];

/// CRC-32 (IEEE) of `bytes`, as PNG chunks use it.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn chunk(out: &mut Vec<u8>, name: [u8; 4], body: &[u8]) {
    let length = u32::try_from(body.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&length.to_be_bytes());
    let start = out.len();
    out.extend_from_slice(&name);
    out.extend_from_slice(body);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// Encodes RGBA pixels (row-major, 4 bytes per pixel) as a PNG file.
///
/// # Errors
/// `ATL-IMAGE-0001` if a dimension is zero or `rgba` does not hold exactly
/// `width * height * 4` bytes.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let row = u64::from(width) * 4;
    let expected = row * u64::from(height);
    if width == 0 || height == 0 || expected != rgba.len() as u64 {
        return Err(err!(
            INVALID_IMAGE,
            reason = format!(
                "{width}x{height} needs {expected} bytes, got {}",
                rgba.len()
            )
        ));
    }
    let row = usize::try_from(row).unwrap_or(usize::MAX);
    let mut raw = Vec::with_capacity(rgba.len() + height as usize);
    for line in rgba.chunks(row) {
        raw.push(0); // filter type: none
        raw.extend_from_slice(line);
    }
    let mut zlib = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(STORED_BLOCK).collect();
    for (index, block) in blocks.iter().enumerate() {
        let last = index + 1 == blocks.len();
        let length = u16::try_from(block.len()).unwrap_or(u16::MAX);
        zlib.push(u8::from(last));
        zlib.extend_from_slice(&length.to_le_bytes());
        zlib.extend_from_slice(&(!length).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA, no interlace
    let mut out = SIGNATURE.to_vec();
    chunk(&mut out, *b"IHDR", &header);
    chunk(&mut out, *b"IDAT", &zlib);
    chunk(&mut out, *b"IEND", &[]);
    Ok(out)
}

/// `png`, written by [`encode_png`], with `comment` as an uncompressed `iTXt` chunk before its
/// last chunk (the empty `IEND`).
pub(crate) fn with_comment(mut png: Vec<u8>, comment: &str) -> Vec<u8> {
    // A chunk is its length, its name, its bytes and its checksum: 12 bytes when empty.
    png.truncate(png.len().saturating_sub(12));
    // The keyword, then no compression (flag and method), no language, no translated keyword.
    let mut body = b"Comment\0\0\0\0\0".to_vec();
    body.extend_from_slice(comment.as_bytes());
    chunk(&mut png, *b"iTXt", &body);
    chunk(&mut png, *b"IEND", &[]);
    png
}

fn invalid(reason: &str) -> atlas_core::AtlasError {
    err!(INVALID_PNG, reason = reason)
}

/// A read position over a byte slice that reports truncation instead of panicking.
struct Cursor<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let end = self
            .position
            .checked_add(count)
            .filter(|&end| end <= self.bytes.len())
            .ok_or_else(|| invalid("the file ends in the middle of a chunk"))?;
        let slice = &self.bytes[self.position..end];
        self.position = end;
        Ok(slice)
    }

    fn u32_be(&mut self) -> Result<u32> {
        let bytes = self.take(4)?;
        Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }
}

/// What the chunks of a PNG hold.
struct Parts {
    header: [u8; 13],
    data: Vec<u8>,
    palette: Option<Vec<u8>>,
    transparency: Option<Vec<u8>>,
}

/// Reads the chunks of a PNG, checking each checksum; the image data chunks are joined.
fn read_chunks(bytes: &[u8]) -> Result<Parts> {
    if bytes.len() < SIGNATURE.len() || bytes[..SIGNATURE.len()] != SIGNATURE {
        return Err(invalid("it does not start with the PNG signature"));
    }
    let mut cursor = Cursor {
        bytes,
        position: SIGNATURE.len(),
    };
    let mut header = None;
    let mut data = Vec::new();
    let (mut palette, mut transparency) = (None, None);
    loop {
        let length = cursor.u32_be()? as usize;
        let name: [u8; 4] = cursor
            .take(4)?
            .try_into()
            .map_err(|_| invalid("a chunk has no name"))?;
        let body = cursor.take(length)?;
        let stored = cursor.u32_be()?;
        let mut checked = name.to_vec();
        checked.extend_from_slice(body);
        if crc32(&checked) != stored {
            return Err(invalid(&format!(
                "the checksum of chunk {} is wrong",
                String::from_utf8_lossy(&name)
            )));
        }
        match (&name, header.is_some()) {
            (b"IHDR", false) => {
                header = Some(
                    <[u8; 13]>::try_from(body)
                        .map_err(|_| invalid("the header is not 13 bytes"))?,
                );
            }
            (_, false) => return Err(invalid("the first chunk is not the header")),
            (b"IDAT", true) => data.extend_from_slice(body),
            (b"PLTE", true) => palette = Some(body.to_vec()),
            (b"tRNS", true) => transparency = Some(body.to_vec()),
            (b"IEND", true) => break,
            _ => {} // other ancillary chunks are ignored
        }
    }
    let header = header.ok_or_else(|| invalid("there is no header"))?;
    Ok(Parts {
        header,
        data,
        palette,
        transparency,
    })
}

/// The Paeth predictor of PNG (RFC 2083 6.6); ties go to `a`, then `b`, then `c`.
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (ia, ib, ic) = (i32::from(a), i32::from(b), i32::from(c));
    let p = ia + ib - ic;
    let (pa, pb, pc) = ((p - ia).abs(), (p - ib).abs(), (p - ic).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// Undoes one scanline filter in place. `row` is the filtered row, `above` the row before it
/// after unfiltering (zeros for the first), `bpp` the bytes per pixel.
fn unfilter(kind: u8, row: &mut [u8], above: &[u8], bpp: usize) -> Result<()> {
    if kind > 4 {
        return Err(invalid(&format!(
            "scanline filter {kind} does not exist; the types are 0 to 4"
        )));
    }
    for i in 0..row.len() {
        let a = if i >= bpp { row[i - bpp] } else { 0 };
        let b = above.get(i).copied().unwrap_or(0);
        let c = if i >= bpp {
            above.get(i - bpp).copied().unwrap_or(0)
        } else {
            0
        };
        let predicted = match kind {
            1 => a,
            2 => b,
            3 => u8::midpoint(a, b),
            4 => paeth(a, b, c),
            _ => 0,
        };
        row[i] = row[i].wrapping_add(predicted);
    }
    Ok(())
}

/// Number of samples per pixel of a colour type, or `None` if the type does not exist.
fn channels(color: u8) -> Option<usize> {
    match color {
        0 | 3 => Some(1),
        4 => Some(2),
        2 => Some(3),
        6 => Some(4),
        _ => None,
    }
}

/// Whether a colour type allows a bit depth (PNG specification, the table of allowed depths).
fn depth_allowed(color: u8, depth: u8) -> bool {
    match color {
        0 => matches!(depth, 1 | 2 | 4 | 8 | 16),
        3 => matches!(depth, 1 | 2 | 4 | 8),
        2 | 4 | 6 => matches!(depth, 8 | 16),
        _ => false,
    }
}

/// The colour key of a grayscale or RGB image, at the depth of the file.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Key {
    None,
    Gray(u16),
    Rgb([u16; 3]),
}

fn colour_key(color: u8, transparency: Option<&[u8]>) -> Result<Key> {
    match (color, transparency) {
        (0, Some(bytes)) => match <[u8; 2]>::try_from(bytes) {
            Ok([a, b]) => Ok(Key::Gray(u16::from_be_bytes([a, b]))),
            Err(_) => Err(invalid(
                "the transparency of a grayscale image must hold one 2-byte value",
            )),
        },
        (2, Some(bytes)) => match <[u8; 6]>::try_from(bytes) {
            Ok([r0, r1, g0, g1, b0, b1]) => Ok(Key::Rgb([
                u16::from_be_bytes([r0, r1]),
                u16::from_be_bytes([g0, g1]),
                u16::from_be_bytes([b0, b1]),
            ])),
            Err(_) => Err(invalid(
                "the transparency of an RGB image must hold three 2-byte values",
            )),
        },
        _ => Ok(Key::None),
    }
}

/// The palette as RGBA entries: the PLTE colours with the tRNS alphas (255 where it is shorter).
fn read_palette(colours: Option<Vec<u8>>, alphas: Option<Vec<u8>>) -> Result<Vec<[u8; 4]>> {
    let colours = colours.ok_or_else(|| invalid("the palette image has no palette"))?;
    if colours.is_empty() || colours.len() % 3 != 0 || colours.len() > 256 * 3 {
        return Err(invalid("the palette does not hold 1 to 256 colours"));
    }
    let alphas = alphas.unwrap_or_default();
    if alphas.len() > colours.len() / 3 {
        return Err(invalid(
            "the palette transparency has more entries than the palette",
        ));
    }
    Ok(colours
        .chunks(3)
        .enumerate()
        .map(|(i, c)| [c[0], c[1], c[2], alphas.get(i).copied().unwrap_or(255)])
        .collect())
}

/// Number of pixels of an Adam7 pass (or of the whole image) along one axis.
fn pass_size(total: usize, start: usize, step: usize) -> usize {
    total.saturating_sub(start).div_ceil(step)
}

/// The sample `index` of an unfiltered row (samples counted across the row, channels
/// interleaved), at the file's bit depth: 1, 2 and 4 bits packed from the most significant bit,
/// 16 bits big-endian. `None` if the row is too short.
fn sample(row: &[u8], depth: u8, index: usize) -> Option<u16> {
    match depth {
        16 => {
            let at = index.checked_mul(2)?;
            let pair: [u8; 2] = row.get(at..at.checked_add(2)?)?.try_into().ok()?;
            Some(u16::from_be_bytes(pair))
        }
        8 => row.get(index).map(|&byte| u16::from(byte)),
        _ => {
            let bits = usize::from(depth);
            let bit = index.checked_mul(bits)?;
            let byte = *row.get(bit / 8)?;
            let shift = (8 - bits).checked_sub(bit % 8)?;
            Some(u16::from((byte >> shift) & ((1 << bits) - 1)))
        }
    }
}

/// The 8-bit value of a sample: 16-bit keeps the high byte, 1 to 4 bits scale to 0 to 255.
fn eight_bit(value: u16, depth: u8) -> u8 {
    match depth {
        16 => (value >> 8) as u8,
        8 => value as u8,
        _ => (value * 255 / ((1 << depth) - 1)) as u8,
    }
}

/// What a pixel is made from: the image type and the tables it looks things up in.
struct Pixels<'a> {
    color: u8,
    depth: u8,
    samples: usize,
    palette: Option<&'a [[u8; 4]]>,
    key: Key,
}

impl Pixels<'_> {
    /// The RGBA bytes of pixel `index` of an unfiltered row.
    fn rgba(&self, row: &[u8], index: usize) -> Result<[u8; 4]> {
        let raw = |channel: usize| {
            sample(row, self.depth, index * self.samples + channel)
                .ok_or_else(|| invalid("the image data is too short for a pixel"))
        };
        let depth = self.depth;
        Ok(match self.color {
            0 => {
                let value = raw(0)?;
                let alpha = if self.key == Key::Gray(value) { 0 } else { 255 };
                let g = eight_bit(value, depth);
                [g, g, g, alpha]
            }
            2 => {
                let (r, g, b) = (raw(0)?, raw(1)?, raw(2)?);
                let alpha = if self.key == Key::Rgb([r, g, b]) {
                    0
                } else {
                    255
                };
                [
                    eight_bit(r, depth),
                    eight_bit(g, depth),
                    eight_bit(b, depth),
                    alpha,
                ]
            }
            3 => {
                let index = usize::from(raw(0)?);
                self.palette
                    .and_then(|table| table.get(index))
                    .copied()
                    .ok_or_else(|| invalid("a pixel uses a palette entry that is missing"))?
            }
            4 => {
                let g = eight_bit(raw(0)?, depth);
                [g, g, g, eight_bit(raw(1)?, depth)]
            }
            6 => [
                eight_bit(raw(0)?, depth),
                eight_bit(raw(1)?, depth),
                eight_bit(raw(2)?, depth),
                eight_bit(raw(3)?, depth),
            ],
            _ => return Err(invalid("a pixel has the wrong number of samples")),
        })
    }
}

/// Decodes a PNG into `(width, height, rgba)`.
///
/// # Errors
/// `ATL-IMAGE-0002` for a damaged or truncated file, a size or colour type or bit depth that is
/// not allowed, an interlace method that does not exist, a missing or bad palette or colour
/// key, and image data that does not fit the size.
pub fn decode_png(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    let Parts {
        header,
        data,
        palette,
        transparency,
    } = read_chunks(bytes)?;
    let width = u32::from_be_bytes([header[0], header[1], header[2], header[3]]);
    let height = u32::from_be_bytes([header[4], header[5], header[6], header[7]]);
    let (depth, color, compression, filter, interlace) =
        (header[8], header[9], header[10], header[11], header[12]);
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return Err(invalid(&format!(
            "the size {width}x{height} is not supported"
        )));
    }
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(invalid("the image has too many pixels"));
    }
    if (compression, filter) != (0, 0) {
        return Err(invalid(
            "the compression or filter method is not the standard one",
        ));
    }
    let samples =
        channels(color).ok_or_else(|| invalid(&format!("colour type {color} does not exist")))?;
    if !depth_allowed(color, depth) {
        return Err(invalid(&format!(
            "bit depth {depth} is not allowed for colour type {color}"
        )));
    }
    let passes: &[(usize, usize, usize, usize)] = match interlace {
        0 => &WHOLE_IMAGE,
        1 => &ADAM7,
        _ => {
            return Err(invalid(&format!(
                "interlace method {interlace} does not exist; the methods are 0 and 1"
            )))
        }
    };
    let key = colour_key(color, transparency.as_deref())?;
    let palette = if color == 3 {
        Some(read_palette(palette, transparency)?)
    } else {
        None
    };

    let bits = samples * usize::from(depth);
    let (layout, raw_len) = pass_layout(width, height, passes, bits)?;
    // Bounded by the size checks above: at most 64 M pixels and 8 bytes of raw data each.
    let raw = zlib_raw(&data, raw_len).map_err(invalid)?;
    if raw.len() != raw_len {
        return Err(invalid("the image data has the wrong length for the size"));
    }
    let pixels = Pixels {
        color,
        depth,
        samples,
        palette: palette.as_deref(),
        key,
    };
    let mut rgba = vec![0_u8; width as usize * height as usize * 4];
    decode_passes(
        &raw,
        &layout,
        &pixels,
        bits.div_ceil(8),
        width as usize,
        &mut rgba,
    )?;
    Ok((width, height, rgba))
}

/// One non-empty pass: where its pixels go, its size and its bytes a row (filter byte excluded).
struct Pass {
    x0: usize,
    y0: usize,
    dx: usize,
    dy: usize,
    width: usize,
    height: usize,
    row: usize,
}

/// The non-empty passes of an image with `bits` bits a pixel, and the raw byte count of all of
/// them (each row one filter byte more than its pixel bytes). Empty passes have no bytes.
fn pass_layout(
    width: u32,
    height: u32,
    passes: &[(usize, usize, usize, usize)],
    bits: usize,
) -> Result<(Vec<Pass>, usize)> {
    let size_error = || invalid("the image size overflows");
    let mut layout = Vec::with_capacity(passes.len());
    let mut raw_len = 0_usize;
    for &(x0, y0, dx, dy) in passes {
        let pass_width = pass_size(width as usize, x0, dx);
        let pass_height = pass_size(height as usize, y0, dy);
        if pass_width == 0 || pass_height == 0 {
            continue;
        }
        let row = pass_width
            .checked_mul(bits)
            .ok_or_else(size_error)?
            .div_ceil(8);
        let line = row.checked_add(1).ok_or_else(size_error)?;
        raw_len = line
            .checked_mul(pass_height)
            .and_then(|bytes| raw_len.checked_add(bytes))
            .ok_or_else(size_error)?;
        layout.push(Pass {
            x0,
            y0,
            dx,
            dy,
            width: pass_width,
            height: pass_height,
            row,
        });
    }
    Ok((layout, raw_len))
}

/// Unfilters every row of every pass and writes its pixels into `rgba` (`width` pixels a row).
fn decode_passes(
    raw: &[u8],
    layout: &[Pass],
    pixels: &Pixels<'_>,
    bpp: usize,
    width: usize,
    rgba: &mut [u8],
) -> Result<()> {
    let mut offset = 0_usize;
    for pass in layout {
        // The row before the first row of a pass is zeros, as the standard says.
        let mut above = vec![0_u8; pass.row];
        let mut row = vec![0_u8; pass.row];
        let line_len = pass
            .row
            .checked_add(1)
            .ok_or_else(|| invalid("the image size overflows"))?;
        for j in 0..pass.height {
            let line = raw
                .get(offset..)
                .and_then(|rest| rest.get(..line_len))
                .ok_or_else(|| invalid("the image data ends early"))?;
            offset = offset
                .checked_add(line_len)
                .ok_or_else(|| invalid("the image data ends early"))?;
            let Some((&kind, data)) = line.split_first() else {
                return Err(invalid("the image data ends early"));
            };
            row.iter_mut()
                .zip(data)
                .for_each(|(slot, &byte)| *slot = byte);
            unfilter(kind, &mut row, &above, bpp)?;
            for i in 0..pass.width {
                let x = pass.x0 + i * pass.dx;
                let y = pass.y0 + j * pass.dy;
                let pixel = pixels.rgba(&row, i)?;
                let at = (y * width + x) * 4;
                rgba.get_mut(at..at + 4)
                    .ok_or_else(|| invalid("a pixel falls outside the image"))?
                    .copy_from_slice(&pixel);
            }
            std::mem::swap(&mut above, &mut row);
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "png_tests.rs"]
mod tests;
