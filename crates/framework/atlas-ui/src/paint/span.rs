//! Row fast paths of the software painter: whole spans of one premultiplied colour.
//!
//! Each function writes exactly the pixels, and counts exactly the writes, of the per-pixel
//! path for the same command (`SoftPainter::set_reference` is the oracle of the tests): a
//! solid colour of full coverage blended "over" is the same arithmetic per pixel, and an
//! opaque one is a copy (`src + dst * 0 / 255 = src`). Callers use them only when no rounded
//! clip applies; the area is already clipped.

use crate::layout::PhysRect;
use crate::paint::geom::{bottom, right};
use crate::paint::raster::{over, over_byte, scale4, RRect};

/// Where pixels go: a buffer, its row stride in bytes and the position of its first pixel.
pub(super) struct Target<'a> {
    pub buf: &'a mut [u8],
    pub stride: usize,
    pub origin: [i32; 2],
}

impl Target<'_> {
    /// The byte range of the pixels `x0..x1` of row `y` (surface coordinates).
    fn row(&self, y: i32, x0: i32, x1: i32) -> std::ops::Range<usize> {
        let at = (y - self.origin[1]) as usize * self.stride;
        at + (x0 - self.origin[0]) as usize * 4..at + (x1 - self.origin[0]) as usize * 4
    }
}

/// `src` over every pixel of a span. An opaque source is a copy.
fn blend(span: &mut [u8], src: [u8; 4]) {
    if src[3] == 255 {
        for px in span.chunks_exact_mut(4) {
            px.copy_from_slice(&src);
        }
    } else {
        // Eight pixels at a time as one array: the compiler turns that into vector code, and
        // writes a loop over four bytes or over a slice of sixteen one byte after another
        // (5.2 to 0.33 ns a pixel, TG-7).
        let inv = 255 - u16::from(src[3]);
        let lanes: [u8; 32] = std::array::from_fn(|i| src[i % 4]);
        let (groups, rest) = span.as_chunks_mut::<32>();
        for g in groups {
            *g = std::array::from_fn(|i| over_byte(g[i], lanes[i], inv));
        }
        for px in rest.chunks_exact_mut(4) {
            over(px, src);
        }
    }
}

/// Fills `area` with `src` (full coverage, `src[3]` not zero). Returns the pixel writes.
pub(super) fn fill_rows(t: &mut Target<'_>, area: PhysRect, src: [u8; 4]) -> u64 {
    let x1 = area.x + area.w;
    let first = t.row(area.y, area.x, x1);
    blend(&mut t.buf[first.clone()], src);
    for y in area.y + 1..area.y + area.h {
        let at = t.row(y, area.x, x1);
        if src[3] == 255 {
            // An opaque row is the same bytes as the first one.
            t.buf.copy_within(first.clone(), at.start);
        } else {
            blend(&mut t.buf[at], src);
        }
    }
    area.w as u64 * area.h as u64
}

/// Fills the part of a rounded rectangle inside `area` with `src`: spans where the coverage
/// is full (between the corners), the per-pixel coverage only on corner pixels. `max_r` is
/// the largest clamped radius of `shape`. Returns the pixel writes.
pub(super) fn fill_rounded(
    t: &mut Target<'_>,
    area: PhysRect,
    shape: &RRect,
    rect: PhysRect,
    max_r: i32,
    src: [u8; 4],
) -> u64 {
    let (ax1, mut count) = (area.x + area.w, 0u64);
    // Columns where every row is fully covered.
    let core_x0 = (rect.x + max_r).max(area.x);
    let core_x1 = i32::try_from(right(rect) - i64::from(max_r))
        .unwrap_or(ax1)
        .min(ax1);
    for y in area.y..area.y + area.h {
        let full_row = y >= rect.y + max_r && i64::from(y) < bottom(rect) - i64::from(max_r);
        let (s0, s1) = if full_row {
            (area.x, ax1)
        } else if core_x0 < core_x1 {
            (core_x0, core_x1)
        } else {
            (ax1, ax1)
        };
        for x in (area.x..s0).chain(s1..ax1) {
            let s = scale4(src, shape.coverage(x, y));
            if s[3] != 0 {
                let at = t.row(y, x, x + 1);
                over(&mut t.buf[at], s);
                count += 1;
            }
        }
        if s0 < s1 {
            let at = t.row(y, s0, s1);
            blend(&mut t.buf[at], src);
            count += (s1 - s0) as u64;
        }
    }
    count
}

/// The four strips of a border with zero radii (top, bottom, left, right), or the whole
/// rectangle when the widths leave no inside.
pub(super) fn border_strips(rect: PhysRect, widths: [u16; 4]) -> [PhysRect; 4] {
    let [wl, wt, wr, wb] = widths.map(i32::from);
    let (iw, ih) = (rect.w - wl - wr, rect.h - wt - wb);
    let none = PhysRect {
        x: 0,
        y: 0,
        w: 0,
        h: 0,
    };
    if iw <= 0 || ih <= 0 {
        return [rect, none, none, none];
    }
    let (iy, iy1) = (rect.y + wt, rect.y + wt + ih);
    [
        PhysRect { h: wt, ..rect },
        PhysRect {
            y: iy1,
            h: wb,
            ..rect
        },
        PhysRect {
            x: rect.x,
            y: iy,
            w: wl,
            h: ih,
        },
        PhysRect {
            x: rect.x + wl + iw,
            y: iy,
            w: wr,
            h: ih,
        },
    ]
}

/// Blends `src` through a coverage bitmap whose rows are `width` apart and whose first byte is
/// the pixel at the corner of `area`. Returns the pixel writes.
pub(super) fn blit_rows(
    t: &mut Target<'_>,
    area: PhysRect,
    alpha: &[u8],
    width: usize,
    src: [u8; 4],
) -> u64 {
    let mut count = 0;
    for (y, covered) in (area.y..area.y + area.h).zip(alpha.chunks(width.max(1))) {
        let at = t.row(y, area.x, area.x + area.w);
        for (px, a) in t.buf[at].chunks_exact_mut(4).zip(covered) {
            // Most of a run is empty.
            if *a != 0 {
                let s = scale4(src, u32::from(*a));
                if s[3] != 0 {
                    over(px, s);
                    count += 1;
                }
            }
        }
    }
    count
}

/// A border with rounded corners as four strips of full coverage and the four corners left to
/// the per-pixel path. `inner` is the hole; `outer_straight` and `inner_straight` are where the
/// two edges of the ring cross no corner. Corners that meet (a bar as round as it is high) leave
/// strips on two sides only, or none, and the corners then hold the rest.
pub(super) fn round_border_parts(
    rect: PhysRect,
    inner: PhysRect,
    outer_straight: PhysRect,
    inner_straight: PhysRect,
) -> ([PhysRect; 4], [PhysRect; 4]) {
    let part = |[x0, x1]: [i32; 2], [y0, y1]: [i32; 2]| PhysRect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    };
    let ends = |r: PhysRect| ([r.x, r.x + r.w], [r.y, r.y + r.h]);
    // What both have, or nothing at the near edge.
    let both = |a: [i32; 2], b: [i32; 2], edge: i32| {
        let (from, to) = (a[0].max(b[0]), a[1].min(b[1]));
        if from < to {
            [from, to]
        } else {
            [edge; 2]
        }
    };
    let ((ox, oy), (ix, iy)) = (ends(rect), ends(inner));
    let (a, b) = (ends(outer_straight), ends(inner_straight));
    let (cx, cy) = (both(a.0, b.0, ox[0]), both(a.1, b.1, oy[0]));
    let (left, right) = ([ox[0], cx[0]], [cx[1], ox[1]]);
    let (top, bottom) = ([oy[0], cy[0]], [cy[1], oy[1]]);
    (
        [
            part(cx, [oy[0], iy[0]]),
            part(cx, [iy[1], oy[1]]),
            part([ox[0], ix[0]], cy),
            part([ix[1], ox[1]], cy),
        ],
        [
            part(left, top),
            part(right, top),
            part(left, bottom),
            part(right, bottom),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::raster::div255;

    #[test]
    fn a_translucent_row_is_the_pixel_rule_for_every_byte_and_alpha() {
        // Every destination byte, then three pixels that fill no group of eight.
        let row: Vec<u8> = (0..=255).chain(0..12).collect();
        for a in 0..=255u8 {
            for src in [[0, a / 2, a, a], [255, 1, 254, a]] {
                let mut fast = row.clone();
                blend(&mut fast, src);
                let rule = |(i, d): (usize, &u8)| {
                    let kept = div255(u32::from(*d) * (255 - u32::from(a)));
                    (u32::from(src[i % 4]) + kept).min(255) as u8
                };
                let slow: Vec<u8> = row.iter().enumerate().map(rule).collect();
                assert_eq!(fast, slow, "{src:?}");
            }
        }
    }
}
