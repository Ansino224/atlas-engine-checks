//! Mip chains on the CPU: each level halves both sides (rounding down, never below 1) with an
//! exact box filter, down to one texel. The filter runs in linear light for sRGB colour (the
//! bytes are decoded through a table, averaged, and encoded back by the nearest byte), so a
//! black and white checker becomes the grey of half the light (188), not 128; alpha and
//! linear data are averaged as they are. An odd side weighs three source texels by the part
//! of each that the destination texel covers, so nothing is dropped and a flat picture stays
//! flat. Only `f64` additions, multiplications and divisions in a fixed order are used (no
//! platform float function), so the same input gives the same bytes on every machine
//! (ADR 0025). The same filter downsizes a picture to a longest side ([`MipLevel::fit`]).

use atlas_core::{err, Result};

use crate::errors::INVALID_IMAGE;

/// Iterations of the fifth-root step: from 1, the root of any value above 0.04 is reached to
/// the last bit well before this.
const ROOT_STEPS: usize = 40; // fixed: converges for the sRGB range in under 10 steps

/// The levels of a full chain of a `width` by `height` picture, the picture included; 0 when
/// a side is 0.
#[must_use]
pub fn mip_count(width: u32, height: u32) -> u32 {
    if width == 0 || height == 0 {
        0
    } else {
        u32::BITS - width.max(height).leading_zeros()
    }
}

/// `x` to the power 2.4 for `x` in `0..=1`, from a fifth root by Newton steps.
fn pow_2_4(x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut r = 1.0_f64;
    for _ in 0..ROOT_STEPS {
        let r4 = r * r * r * r;
        r -= (r * r4 - x) / (5.0 * r4);
    }
    // x^2.4 = x^2 * (x^(1/5))^2
    x * x * r * r
}

/// The light of an sRGB-encoded value `c` in `0..=1`.
fn decode(c: f64) -> f64 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        pow_2_4((c + 0.055) / 1.055)
    }
}

/// The tables of one filter run: the light of each byte, and the light half way between each
/// byte and the next (the nearest byte of a light is the number of midpoints below it).
struct Srgb {
    light: [f64; 256],
    midpoints: [f64; 255],
}

impl Srgb {
    fn new() -> Self {
        let mut light = [0.0; 256];
        let mut midpoints = [0.0; 255];
        for (b, l) in light.iter_mut().enumerate() {
            *l = decode(b as f64 / 255.0);
        }
        for (b, m) in midpoints.iter_mut().enumerate() {
            *m = decode((b as f64 + 0.5) / 255.0);
        }
        Self { light, midpoints }
    }

    fn encode(&self, light: f64) -> u8 {
        self.midpoints.partition_point(|m| *m < light) as u8
    }
}

/// Up to three source texels and their weights for destination texel `x` of a side of `n`.
fn taps(n: u32, x: u32) -> [(u32, f64); 3] {
    if n == 1 {
        return [(0, 1.0), (0, 0.0), (0, 0.0)];
    }
    if n.is_multiple_of(2) {
        return [(2 * x, 0.5), (2 * x + 1, 0.5), (0, 0.0)];
    }
    // n = 2m + 1 over m texels: each covers 2 + 1/m source texels.
    let (m, len) = (f64::from(n / 2), f64::from(n));
    let xf = f64::from(x);
    [
        (2 * x, (m - xf) / len),
        (2 * x + 1, m / len),
        (2 * x + 2, (xf + 1.0) / len),
    ]
}

/// The level below a `width` by `height` picture whose data is valid.
fn half_of(width: u32, height: u32, rgba: &[u8], srgb: bool, table: &Srgb) -> MipLevel {
    let (dw, dh) = ((width / 2).max(1), (height / 2).max(1));
    let columns: Vec<[(u32, f64); 3]> = (0..dw).map(|x| taps(width, x)).collect();
    let value = |byte: u8, channel: usize| {
        if srgb && channel < 3 {
            table.light[usize::from(byte)]
        } else {
            f64::from(byte) / 255.0
        }
    };
    let mut out = Vec::with_capacity(dw as usize * dh as usize * 4);
    for y in 0..dh {
        let rows = taps(height, y);
        for column in &columns {
            let mut sum = [0.0_f64; 4];
            for &(sy, wy) in rows.iter().filter(|t| t.1 > 0.0) {
                for &(sx, wx) in column.iter().filter(|t| t.1 > 0.0) {
                    let at = (sy as usize * width as usize + sx as usize) * 4;
                    for (channel, s) in sum.iter_mut().enumerate() {
                        *s += wy * wx * value(rgba[at + channel], channel);
                    }
                }
            }
            for (channel, s) in sum.iter().enumerate() {
                out.push(if srgb && channel < 3 {
                    table.encode(*s)
                } else {
                    (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8
                });
            }
        }
    }
    MipLevel {
        width: dw,
        height: dh,
        rgba: out,
    }
}

fn check(width: u32, height: u32, len: usize) -> Result<()> {
    let expected = u64::from(width) * u64::from(height) * 4;
    if width == 0 || height == 0 || len as u64 != expected {
        return Err(err!(
            INVALID_IMAGE,
            reason = format!("{width}x{height} pixels with {len} bytes")
        ));
    }
    Ok(())
}

/// The levels below a `width` by `height` RGBA8 picture, largest first, down to one texel
/// (empty for a 1 by 1 picture). With `srgb` the colour channels are filtered in linear light.
///
/// # Errors
/// `ATL-IMAGE-0001` for a size of zero or data that is not `width * height * 4` bytes.
pub fn mip_chain(width: u32, height: u32, rgba: &[u8], srgb: bool) -> Result<Vec<MipLevel>> {
    check(width, height, rgba.len())?;
    let table = Srgb::new();
    let mut chain: Vec<MipLevel> = Vec::new();
    let (mut w, mut h) = (width, height);
    while w > 1 || h > 1 {
        let below = match chain.last() {
            Some(l) => half_of(l.width, l.height, &l.rgba, srgb, &table),
            None => half_of(width, height, rgba, srgb, &table),
        };
        (w, h) = (below.width, below.height);
        chain.push(below);
    }
    Ok(chain)
}

/// One level of a mip chain: an RGBA8 picture whose size and data agree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MipLevel {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl MipLevel {
    /// A level of `width` by `height` texels, rows from the top.
    ///
    /// # Errors
    /// `ATL-IMAGE-0001` for a size of zero or data that is not `width * height * 4` bytes.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self> {
        check(width, height, rgba.len())?;
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    /// Width in texels.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in texels.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The texels, row-major RGBA8.
    #[must_use]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// The texels, owned.
    #[must_use]
    pub fn into_rgba(self) -> Vec<u8> {
        self.rgba
    }

    /// The level below (a 1 by 1 level gives itself).
    #[must_use]
    pub fn half(&self, srgb: bool) -> Self {
        half_of(self.width, self.height, &self.rgba, srgb, &Srgb::new())
    }

    /// The levels below, largest first, down to one texel.
    #[must_use]
    pub fn chain(&self, srgb: bool) -> Vec<Self> {
        mip_chain(self.width, self.height, &self.rgba, srgb).unwrap_or_default()
    }

    /// The first level of its chain whose longest side is at most `max_side` (itself when it
    /// fits; one texel at most when `max_side` is 0 or 1).
    #[must_use]
    pub fn fit(self, srgb: bool, max_side: u32) -> Self {
        let table = Srgb::new();
        let mut level = self;
        while level.width.max(level.height) > max_side.max(1) {
            level = half_of(level.width, level.height, &level.rgba, srgb, &table);
        }
        level
    }
}
