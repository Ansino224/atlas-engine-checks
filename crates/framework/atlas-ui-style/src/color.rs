//! Colours: 8-bit sRGB, the OKLCH perceptual space, and WCAG 2 contrast.
//!
//! Themes are authored in OKLCH (lightness, chroma, hue) because equal steps of lightness look
//! equal, which keeps ramps and contrast predictable; they are stored and shown as sRGB. All
//! functions are deterministic (they use the `atlas-math` `det` functions, never the platform
//! `powf`, `sin` or `cos`).

use std::fmt;

use atlas_math::det;

/// An 8-bit sRGB colour with straight (non-premultiplied) alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgba {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Alpha, 255 is opaque.
    pub a: u8,
}

impl Rgba {
    /// An opaque colour.
    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    /// Reads `#rrggbb` or `#rrggbbaa` (either case); anything else is `None`.
    #[must_use]
    pub fn parse_hex(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#')?;
        if !digits.is_ascii() || !(digits.len() == 6 || digits.len() == 8) {
            return None;
        }
        let byte = |i: usize| -> Option<u8> {
            let pair = digits.get(i..i + 2)?;
            if pair.bytes().all(|b| b.is_ascii_hexdigit()) {
                u8::from_str_radix(pair, 16).ok()
            } else {
                None
            }
        };
        let a = if digits.len() == 8 { byte(6)? } else { 255 };
        Some(Self {
            r: byte(0)?,
            g: byte(2)?,
            b: byte(4)?,
            a,
        })
    }

    /// This colour drawn over an opaque `background` (straight alpha); the result is opaque.
    #[must_use]
    pub fn over(self, background: Self) -> Self {
        let a = u32::from(self.a);
        let mix = |top: u8, bottom: u8| -> u8 {
            let value = (u32::from(top) * a + u32::from(bottom) * (255 - a) + 127) / 255;
            u8::try_from(value).unwrap_or(u8::MAX)
        };
        Self::rgb(
            mix(self.r, background.r),
            mix(self.g, background.g),
            mix(self.b, background.b),
        )
    }
}

impl fmt::Display for Rgba {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.a == 255 {
            write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            write!(
                f,
                "#{:02x}{:02x}{:02x}{:02x}",
                self.r, self.g, self.b, self.a
            )
        }
    }
}

fn to_linear(channel: u8) -> f64 {
    let c = f64::from(channel) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        det::powf((c + 0.055) / 1.055, 2.4)
    }
}

fn from_linear(x: f64) -> f64 {
    if x <= 0.003_130_8 {
        12.92 * x
    } else {
        1.055 * det::powf(x, 1.0 / 2.4) - 0.055
    }
}

/// WCAG relative luminance of the colour's RGB (alpha ignored): 0 for black, 1 for white.
#[must_use]
pub fn relative_luminance(c: Rgba) -> f64 {
    0.2126 * to_linear(c.r) + 0.7152 * to_linear(c.g) + 0.0722 * to_linear(c.b)
}

/// WCAG contrast ratio of two colours, from 1 to 21, symmetric. Alpha is ignored: composite
/// with [`Rgba::over`] first.
#[must_use]
pub fn contrast_ratio(a: Rgba, b: Rgba) -> f64 {
    let (ya, yb) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if ya >= yb { (ya, yb) } else { (yb, ya) };
    (hi + 0.05) / (lo + 0.05)
}

/// A colour in OKLCH: lightness 0..1, chroma (0 grey, about 0.37 at most in sRGB) and hue in
/// degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oklch {
    /// Perceptual lightness, 0 black to 1 white.
    pub l: f64,
    /// Chroma, 0 for greys.
    pub c: f64,
    /// Hue angle in degrees.
    pub h: f64,
}

/// Linear sRGB of an `OKLab` colour, unclamped.
fn oklab_to_linear(l: f64, a: f64, b: f64) -> [f64; 3] {
    let l_ = l + 0.396_337_777_4 * a + 0.215_803_757_3 * b;
    let m_ = l - 0.105_561_345_8 * a - 0.063_854_172_8 * b;
    let s_ = l - 0.089_484_177_5 * a - 1.291_485_548_0 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    [
        4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3,
        -1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3,
        -0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_614_701_0 * s3,
    ]
}

fn in_gamut(rgb: [f64; 3]) -> bool {
    // fixed: tolerance of the gamut test, below one 8-bit step
    const EPS: f64 = 1e-4;
    rgb.iter().all(|v| (-EPS..=1.0 + EPS).contains(v))
}

impl Oklch {
    /// A colour from its three coordinates.
    #[must_use]
    pub const fn new(l: f64, c: f64, h: f64) -> Self {
        Self { l, c, h }
    }

    /// The nearest in-gamut sRGB colour: chroma is reduced (lightness and hue kept) until the
    /// colour fits, so a request outside sRGB never shifts hue or lightness.
    #[must_use]
    pub fn to_rgba(self) -> Rgba {
        let l = self.l.clamp(0.0, 1.0);
        let (sin_h, cos_h) = det::sin_cos(self.h.to_radians());
        let at = |chroma: f64| oklab_to_linear(l, chroma * cos_h, chroma * sin_h);
        let mut rgb = at(self.c.max(0.0));
        if !in_gamut(rgb) {
            let (mut lo, mut hi) = (0.0, self.c.max(0.0));
            // fixed: 20 halvings narrow chroma to 1e-6, far below one 8-bit step
            for _ in 0..20 {
                let mid = 0.5 * (lo + hi);
                if in_gamut(at(mid)) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            rgb = at(lo);
        }
        let byte = |v: f64| -> u8 {
            let encoded = from_linear(v.clamp(0.0, 1.0)).clamp(0.0, 1.0);
            // The value is in 0..=255 after the clamp, so the cast cannot truncate.
            (encoded * 255.0 + 0.5) as u8
        };
        Rgba::rgb(byte(rgb[0]), byte(rgb[1]), byte(rgb[2]))
    }

    /// The OKLCH coordinates of an sRGB colour (alpha ignored).
    #[must_use]
    #[expect(
        clippy::many_single_char_names,
        reason = "the names are the channel letters of the published conversion"
    )]
    pub fn from_rgba(c: Rgba) -> Self {
        let (r, g, b) = (to_linear(c.r), to_linear(c.g), to_linear(c.b));
        let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
        let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
        let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
        let lab_l = 0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s;
        let lab_a = 1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s;
        let lab_b = 0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s;
        let chroma = (lab_a * lab_a + lab_b * lab_b).sqrt();
        let mut hue = det::atan2(lab_b, lab_a).to_degrees();
        if hue < 0.0 {
            hue += 360.0;
        }
        Self {
            l: lab_l,
            c: chroma,
            h: hue,
        }
    }
}
