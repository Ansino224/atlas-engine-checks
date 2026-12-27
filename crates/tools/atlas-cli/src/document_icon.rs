//! The icon of the `.atl` files in Explorer (INS-10, section 10.1 of the beta installer design):
//! a page with a folded corner that carries the Meridian mark of the app icon, in the app icon's
//! colours (visual language 9.6). The stamp writes it into the Hub as its second icon.
//!
//! The mark is cut out of the app icon drawn smaller, whose plate has the page's colour, so the
//! two icons always show the same mark with its optical sizes. Whole sample counts and sums:
//! every machine draws the same bytes.

use atlas_core::Result;
use atlas_image::brand::app_icon;
use atlas_image::Image;

use crate::icon::{resources_of, scaled, Mix};
use crate::pe_resources::Resource;

/// The page: the plate of the app icon.
const PAGE: [u8; 4] = [0x1a, 0x1d, 0x23, 0xff]; // fixed: visual language 9.6
/// The page's edge and the folded corner: the edge of the app icon's plate.
const EDGE: [u8; 4] = [0x32, 0x38, 0x45, 0xff]; // fixed: visual language 9.6
/// The smallest side whose page has an edge one pixel wide, as the app icon's plate.
const EDGED: u32 = 32; // fixed: visual language 9.6
/// The smallest app icon the mark is cut from; a smaller mark is scaled from it.
const SMALLEST: u32 = 16; // fixed: the smallest side `app_icon` draws
/// The points along each axis of a pixel whose mean is its colour.
const SAMPLES: u32 = 8; // fixed: as the app icon
/// The group of the document icon in the Hub: the app icon's is 1, so this is icon index 1.
const GROUP: u16 = 2; // fixed: beta-installer design section 10.1

/// The document icon at `side` pixels.
///
/// # Errors
/// The error of the app icon's drawer (never for the sides of an icon).
pub fn document_icon(side: u32) -> Result<Image> {
    let mark_side = side * 3 / 4;
    let mark = app_icon(mark_side.max(SMALLEST))?;
    let mark = if mark.width() == mark_side {
        mark
    } else {
        scaled(&mark, mark_side)?
    };
    // The part of the app icon inside its plate's edge and corners holds the whole mark.
    let inset = mark_side.div_ceil(12);
    let (left, top) = ((side - mark_side) / 2, (side - mark_side) / 2 + side / 16);
    let mut rgba = Vec::new();
    for y in 0..side {
        for x in 0..side {
            let inside = |at: u32, from: u32| {
                at.checked_sub(from)
                    .filter(|i| (inset..mark_side - inset).contains(i))
            };
            let cut = inside(x, left).zip(inside(y, top));
            let pixel = cut
                .and_then(|(mx, my)| mark.pixel(mx, my))
                .filter(|pixel| *pixel != PAGE)
                .unwrap_or_else(|| page(side, x, y));
            rgba.extend(pixel);
        }
    }
    Image::new(side, side, rgba)
}

/// The colour of the pixel `(x, y)` of the page: the mean of its points. Lengths are in points,
/// `SAMPLES` to a pixel.
fn page(side: u32, x: u32, y: u32) -> [u8; 4] {
    let (left, right) = (side / 8 * SAMPLES, (side - side / 8) * SAMPLES);
    let (top, bottom) = (side / 32 * SAMPLES, (side - side / 32) * SAMPLES);
    let fold = side / 4 * SAMPLES;
    let edge = if side < EDGED { 0 } else { SAMPLES };
    let mut mix = Mix::default();
    for sy in 0..SAMPLES {
        for sx in 0..SAMPLES {
            let (px, py) = (x * SAMPLES + sx, y * SAMPLES + sy);
            let colour = if !(left..right).contains(&px) || !(top..bottom).contains(&py) {
                [0; 4]
            } else {
                // How far into the square of the folded corner the point is.
                let (across, down) = (px + fold, py - top);
                if across >= right && down < fold {
                    // Above the diagonal the corner is gone, below it lies the flap.
                    if across - right > down {
                        [0; 4]
                    } else {
                        EDGE
                    }
                } else if px < left + edge
                    || px >= right - edge
                    || py < top + edge
                    || py >= bottom - edge
                {
                    EDGE
                } else {
                    PAGE
                }
            };
            mix.add(colour, 1);
        }
    }
    mix.rgba()
}

/// The resources of the document icon: each size, then the group that lists them.
///
/// # Errors
/// The error of the drawer or the PNG writer (never in practice).
pub fn document_icon_resources() -> Result<Vec<Resource>> {
    resources_of(GROUP, document_icon)
}

#[cfg(test)]
#[path = "document_icon_tests.rs"]
mod tests;
