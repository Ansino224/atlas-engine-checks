//! The engine's mark as a picture (LOGO-2): the app icon of visual language 9.6, the Meridian A in
//! the Studio accent on a graphite plate with round corners.
//!
//! The mark is drawn on the 24 unit grid of the icons: an open A whose outer edges run from the
//! apex (12, 3) to the feet (4, 21) and (20, 21), each leg `t` units wide measured across it, no
//! base, and a bar that is a circular arc through the legs' centre lines at y 15.6, rising 2 units
//! at the middle (straight at 16 pixels). Each pixel is the mean of 64 points, in whole numbers,
//! so every machine draws the same bytes.

use std::ops::RangeInclusive;

use atlas_core::{err, Result};

use crate::errors::INVALID_IMAGE;
use crate::Image;

/// One row of the optical size table: from `side` pixels up, the mark takes `share` of the side,
/// its legs are `leg` units wide and its bar is an arc or straight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Optical {
    pub(crate) side: u32,
    pub(crate) share: f64,
    pub(crate) leg: f64,
    pub(crate) arc: bool,
}

/// The optical sizes of the app icon, smallest first.
const OPTICAL: [Optical; 6] = [
    row(16, 0.80, 3.4, false),
    row(24, 0.74, 3.0, true),
    row(32, 0.70, 2.8, true),
    row(48, 0.66, 2.6, true),
    row(64, 0.64, 2.5, true),
    row(256, 0.60, 2.4, true),
]; // fixed: the table of visual language 9.6

const fn row(side: u32, share: f64, leg: f64, arc: bool) -> Optical {
    Optical {
        side,
        share,
        leg,
        arc,
    }
}

/// The sides an app icon may have.
const SIDES: RangeInclusive<u32> = 16..=1024; // fixed: the smallest mark is 12 px; a picture takes 4 MB at most
/// The plate: `bg_panel` of the Studio theme.
const PLATE: [u8; 4] = [0x1a, 0x1d, 0x23, 0xff]; // fixed: visual language 9.6
/// The plate's edge: `border` of the Studio theme.
const BORDER: [u8; 4] = [0x32, 0x38, 0x45, 0xff]; // fixed: visual language 9.6
/// The mark: `accent` of the Studio theme.
const ACCENT: [u8; 4] = [0x4c, 0x8d, 0xff, 0xff]; // fixed: visual language 9.6
/// The radius of the plate's corners, as a share of the side.
const ROUND: f64 = 0.22; // fixed: visual language 9.6
/// The smallest radius of the plate's corners, in pixels.
const MIN_ROUND: f64 = 3.0; // fixed: visual language 9.6
/// The smallest side whose plate has an edge one pixel wide.
const EDGED: u32 = 32; // fixed: visual language 9.6
/// The points along each axis of a pixel whose mean is its colour.
const SAMPLES: u32 = 8; // fixed: 64 points give 65 levels of coverage, smooth at 16 px

/// The mark's height on the grid, apex to foot.
const HEIGHT: f64 = 18.0; // fixed: from y 3 to 21
/// The middle of the grid.
const MIDDLE: f64 = 12.0; // fixed: the 24 unit grid
/// The apex, and the foot where the legs are cut flat.
const APEX: f64 = 3.0; // fixed: visual language 9.6
const FOOT: f64 = 21.0; // fixed: visual language 9.6
/// How far a foot is from the middle.
const SPREAD: f64 = 8.0; // fixed: the feet at x 4 and 20
/// The height of the bar's ends, where it meets the legs' centre lines.
const BAR: f64 = 15.6; // fixed: visual language 9.6
/// How far the arc rises at the middle.
const RISE: f64 = 2.0; // fixed: visual language 9.6
/// The bar's width as a share of a leg's.
const BAR_WIDTH: f64 = 0.9; // fixed: visual language 9.6

/// The row of the optical size table for a picture of `side` pixels: the largest that fits.
pub(crate) fn optical(side: u32) -> Optical {
    OPTICAL
        .iter()
        .rev()
        .find(|row| row.side <= side)
        .copied()
        .unwrap_or(OPTICAL[0])
}

/// The bar of the mark.
enum Bar {
    /// Between two heights.
    Straight { top: f64, bottom: f64 },
    /// A band about a circle of centre `(0, centre)`, between the squared radii, across the
    /// chord `-reach..=reach`.
    Arc {
        centre: f64,
        inner: f64,
        outer: f64,
        reach: f64,
    },
}

/// The mark of one optical size, on the grid with x measured from the middle (so both sides are
/// drawn by the same arithmetic, mirrored exactly).
pub(crate) struct Mark {
    /// A leg's width times the length of its edge per unit of the edge's form.
    leg: f64,
    bar: Bar,
}

impl Mark {
    pub(crate) fn new(optical: Optical) -> Self {
        // A point's distance across a leg is its edge form divided by the edge's length.
        let edge = (HEIGHT * HEIGHT + SPREAD * SPREAD).sqrt();
        let width = BAR_WIDTH * optical.leg / 2.0;
        let bar = if optical.arc {
            // The legs' centre lines at the height of the bar: half the chord.
            let reach = (SPREAD * (BAR - APEX) - edge * optical.leg / 2.0) / HEIGHT;
            let radius = (reach * reach + RISE * RISE) / (2.0 * RISE);
            Bar::Arc {
                centre: BAR - RISE + radius,
                inner: (radius - width) * (radius - width),
                outer: (radius + width) * (radius + width),
                reach,
            }
        } else {
            Bar::Straight {
                top: BAR - width,
                bottom: BAR + width,
            }
        };
        Self {
            leg: edge * optical.leg,
            bar,
        }
    }

    /// Whether the point `(x, y)` of the grid, `x` measured from the middle, is in the mark.
    pub(crate) fn contains(&self, x: f64, y: f64) -> bool {
        // Each edge's form: zero on the edge, growing inwards by the edge's length per unit.
        let left = HEIGHT * x + SPREAD * (y - APEX);
        let right = SPREAD * (y - APEX) - HEIGHT * x;
        if y > FOOT || left < 0.0 || right < 0.0 {
            return false;
        }
        left <= self.leg || right <= self.leg || self.in_bar(x, y)
    }

    /// Whether the point `(x, y)` is in the bar; its ends run into the legs, which
    /// [`Mark::contains`] clips.
    pub(crate) fn in_bar(&self, x: f64, y: f64) -> bool {
        match self.bar {
            Bar::Straight { top, bottom } => (top..=bottom).contains(&y),
            Bar::Arc {
                centre,
                inner,
                outer,
                reach,
            } => {
                let squared = x * x + (y - centre) * (y - centre);
                y < centre && x.abs() <= reach && (inner..=outer).contains(&squared)
            }
        }
    }
}

/// Whether the point `(x, y)`, measured from the middle of the picture, is in a square with round
/// corners of half side `half` and corner radius `radius`.
fn in_plate(x: f64, y: f64, half: f64, radius: f64) -> bool {
    let (dx, dy) = (x.abs(), y.abs());
    if dx > half || dy > half {
        return false;
    }
    let qx = (dx - half + radius).max(0.0);
    let qy = (dy - half + radius).max(0.0);
    qx * qx + qy * qy <= radius * radius
}

/// The app icon at `side` pixels: the mark of its optical size on the plate.
///
/// # Errors
/// `ATL-IMAGE-0001` for a side outside 16 to 1024.
pub fn app_icon(side: u32) -> Result<Image> {
    if !SIDES.contains(&side) {
        return Err(err!(
            INVALID_IMAGE,
            reason = format!(
                "an app icon is {} to {} pixels wide, not {side}",
                SIDES.start(),
                SIDES.end()
            )
        ));
    }
    let optical = optical(side);
    let mark = Mark::new(optical);
    let width = f64::from(side);
    let half = width / 2.0;
    let radius = (ROUND * width).max(MIN_ROUND);
    // Pixels per unit of the grid.
    let scale = optical.share * width / HEIGHT;
    let colour = |x: f64, y: f64| {
        let (px, py) = (x - half, y - half);
        if !in_plate(px, py, half, radius) {
            [0; 4]
        } else if side >= EDGED && !in_plate(px, py, half - 1.0, radius - 1.0) {
            BORDER
        } else if mark.contains(px / scale, py / scale + MIDDLE) {
            ACCENT
        } else {
            PLATE
        }
    };
    let step = 1.0 / f64::from(SAMPLES);
    let mut rgba = Vec::with_capacity(side as usize * side as usize * 4);
    for y in 0..side {
        for x in 0..side {
            let mut sum = [0_u32; 4];
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let point = colour(
                        f64::from(x) + (f64::from(sx) + 0.5) * step,
                        f64::from(y) + (f64::from(sy) + 0.5) * step,
                    );
                    let alpha = u32::from(point[3]);
                    for (total, c) in sum.iter_mut().zip(&point[..3]) {
                        *total += alpha * u32::from(*c);
                    }
                    sum[3] += alpha;
                }
            }
            rgba.extend(mean(sum, SAMPLES * SAMPLES));
        }
    }
    Image::new(side, side, rgba)
}

/// The colour of `count` points whose colours, weighed by their alpha, sum to `sum`: clear points
/// do not darken the edge of the plate.
fn mean(sum: [u32; 4], count: u32) -> [u8; 4] {
    let part = |total: u32, of: u32| u8::try_from((total + of / 2) / of.max(1)).unwrap_or(u8::MAX);
    let alpha = sum[3];
    [
        part(sum[0], alpha),
        part(sum[1], alpha),
        part(sum[2], alpha),
        part(alpha, count),
    ]
}

#[cfg(test)]
#[path = "brand_tests.rs"]
mod tests;
