//! The icon of an exported executable (EXP-D): a square picture of the project, or the engine's
//! own mark drawn here, as the sizes Windows asks for.

use atlas_core::{err, Result};
use atlas_image::{decoder_for, Image};

use crate::errors::BAD_ICON;
use crate::identity::LANGUAGE;
use crate::pe_resources::{Id, Resource, GROUP_ICON, ICON};

/// The sides of the pictures of an icon; the largest is written as PNG, the others as bitmaps,
/// which every Windows program reads.
const SIDES: [u32; 6] = [16, 24, 32, 48, 64, LARGEST]; // fixed: the sizes of the Windows shell
/// The side of the largest picture.
const LARGEST: u32 = 256; // fixed: the Windows shell shows no larger icon
/// The sides a picture may have.
const ACCEPTED: std::ops::RangeInclusive<u32> = LARGEST..=1024; // fixed: no size is scaled up, and a picture takes 4 MB at most
/// The size of the header of a bitmap.
const BITMAP_HEADER: u32 = 40; // fixed: BITMAPINFOHEADER

/// The picture `bytes` of the file `name` as an icon.
///
/// # Errors
/// `ATL-EXPORT-0014` for anything but a square PNG or JPEG of 256 to 1024 pixels.
pub fn read_icon(name: &str, bytes: &[u8]) -> Result<Image> {
    let bad = |reason: String| err!(BAD_ICON, path = name, reason = reason);
    let Some(decoder) = decoder_for(bytes) else {
        return Err(bad("it is not a PNG or JPEG picture".to_owned()));
    };
    let (width, height) = decoder.size(bytes).map_err(|e| bad(e.to_string()))?;
    if width != height {
        return Err(bad(format!("it is {width}x{height} pixels, not square")));
    }
    if !ACCEPTED.contains(&width) {
        return Err(bad(format!(
            "it is {width}x{height} pixels, not {} to {}",
            ACCEPTED.start(),
            ACCEPTED.end()
        )));
    }
    decoder
        .decode(bytes, *ACCEPTED.end())
        .map_err(|e| bad(e.to_string()))
}

/// A sum of colours weighed by their alpha, in whole numbers, so every machine gives the same
/// bytes.
#[derive(Default)]
struct Mix {
    colour: [u64; 3],
    alpha: u64,
    weight: u64,
}

impl Mix {
    fn add(&mut self, rgba: [u8; 4], weight: u64) {
        let alpha = weight * u64::from(rgba[3]);
        for (sum, c) in self.colour.iter_mut().zip(rgba) {
            *sum += alpha * u64::from(c);
        }
        self.alpha += alpha;
        self.weight += weight;
    }

    fn rgba(&self) -> [u8; 4] {
        let part = |sum: u64, of: u64| u8::try_from((sum + of / 2) / of.max(1)).unwrap_or(u8::MAX);
        let [r, g, b] = self.colour.map(|c| part(c, self.alpha));
        [r, g, b, part(self.alpha, self.weight)]
    }
}

/// The square `picture` at `side` pixels: each is the mean of the area it covers.
fn scaled(picture: &Image, side: u32) -> Result<Image> {
    let of = u64::from(picture.width());
    let to = u64::from(side);
    // The pixels of the picture under the pixel `i`, each with how much of it is.
    let under = |i: u64| {
        (i * of / to..(i * of + of).div_ceil(to)).map(move |s| {
            let covered = (s * to + to).min(i * of + of) - (s * to).max(i * of);
            (u32::try_from(s).unwrap_or(u32::MAX), covered)
        })
    };
    let mut rgba = Vec::new();
    for y in 0..to {
        for x in 0..to {
            let mut mix = Mix::default();
            for (sy, high) in under(y) {
                for (sx, wide) in under(x) {
                    mix.add(picture.pixel(sx, sy).unwrap_or_default(), high * wide);
                }
            }
            rgba.extend(mix.rgba());
        }
    }
    Image::new(side, side, rgba)
}

/// The engine's icon, drawn by this function: a graphite square with round corners and the letter
/// A in the accent of the Studio. Each pixel is the mean of sixteen points.
///
/// # Errors
/// The error of the picture (never in practice).
pub fn default_icon() -> Result<Image> {
    const GROUND: [u8; 4] = [0x1c, 0x21, 0x28, 0xff]; // fixed: graphite
    const MARK: [u8; 4] = [0x5e, 0xb6, 0xe6, 0xff]; // fixed: the accent of the Studio
    const CENTRE: i64 = 1024; // fixed: the middle of a picture of 2048 units
    const HALF: i64 = 960; // fixed: half the side of the square
    const ROUND: i64 = 400; // fixed: the radius of its corners
    let colour = |x: i64, y: i64| {
        let (dx, dy) = ((x - CENTRE).abs(), (y - CENTRE).abs());
        let corner = ((dx - HALF + ROUND).max(0), (dy - HALF + ROUND).max(0));
        if dx > HALF || dy > HALF || corner.0.pow(2) + corner.1.pow(2) > ROUND.pow(2) {
            return [0; 4];
        }
        // The legs run from half a width of 100 at the top to 580 at the foot.
        let outer = 100 + (y - 440) * 480 / 1160;
        let leg = dx > outer - 200;
        let bar = (1130..1300).contains(&y);
        if (440..1600).contains(&y) && dx <= outer && (leg || bar) {
            MARK
        } else {
            GROUND
        }
    };
    let mut rgba = Vec::new();
    for y in 0..i64::from(LARGEST) {
        for x in 0..i64::from(LARGEST) {
            let mut mix = Mix::default();
            for (dy, dx) in (1..8)
                .step_by(2)
                .flat_map(|y| (1..8).step_by(2).map(move |x| (y, x)))
            {
                mix.add(colour(x * 8 + dx, y * 8 + dy), 1);
            }
            rgba.extend(mix.rgba());
        }
    }
    Image::new(LARGEST, LARGEST, rgba)
}

/// The `picture` as a bitmap of an icon: the header, the pixels as blue, green, red and alpha with
/// the last row first, and one bit for each pixel that is clear.
fn bitmap(picture: &Image) -> Vec<u8> {
    let side = picture.width();
    let mut out = Vec::new();
    out.extend(BITMAP_HEADER.to_le_bytes());
    out.extend(side.to_le_bytes());
    out.extend((side * 2).to_le_bytes());
    out.extend(1_u16.to_le_bytes());
    out.extend(32_u16.to_le_bytes());
    out.extend([0; 24]);
    for y in (0..side).rev() {
        for x in 0..side {
            let [r, g, b, a] = picture.pixel(x, y).unwrap_or_default();
            out.extend([b, g, r, a]);
        }
    }
    for y in (0..side).rev() {
        let mut row = vec![0_u8; side.div_ceil(32) as usize * 4];
        for x in 0..side {
            if picture.pixel(x, y).is_some_and(|p| p[3] == 0) {
                row[x as usize / 8] |= 0x80 >> (x % 8);
            }
        }
        out.extend(row);
    }
    out
}

/// The icon resources of the square `picture`: each size and the group that lists them.
///
/// # Errors
/// The error of the PNG writer (never in practice).
pub fn icon_resources(picture: &Image) -> Result<Vec<Resource>> {
    let resource = |kind: u16, name: u16, bytes: Vec<u8>| Resource {
        kind: Id::Number(kind),
        name: Id::Number(name),
        language: LANGUAGE,
        bytes,
    };
    let mut out = Vec::new();
    let mut group = vec![0, 0, 1, 0];
    group.extend(u16::try_from(SIDES.len()).unwrap_or(u16::MAX).to_le_bytes());
    for (id, side) in (1_u16..).zip(SIDES) {
        let sized = scaled(picture, side)?;
        let bytes = if side == LARGEST {
            sized.to_png()?
        } else {
            bitmap(&sized)
        };
        // A side of 256 is written as 0.
        let byte = u8::try_from(side).unwrap_or(0);
        group.extend([byte, byte, 0, 0, 1, 0, 32, 0]);
        group.extend(u32::try_from(bytes.len()).unwrap_or(u32::MAX).to_le_bytes());
        group.extend(id.to_le_bytes());
        out.push(resource(ICON, id, bytes));
    }
    out.push(resource(GROUP_ICON, 1, group));
    Ok(out)
}

#[cfg(test)]
#[path = "icon_tests.rs"]
mod tests;
