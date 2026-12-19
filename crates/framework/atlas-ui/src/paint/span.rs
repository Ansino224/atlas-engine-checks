//! Row fast paths of the software painter: whole spans of one premultiplied colour.
//!
//! Each function writes exactly the pixels, and counts exactly the writes, of the per-pixel
//! path for the same command (`SoftPainter::set_reference` is the oracle of the tests): a
//! solid colour of full coverage blended "over" is the same arithmetic per pixel, and an
//! opaque one is a copy (`src + dst * 0 / 255 = src`). Callers use them only when no rounded
//! clip applies; the area is already clipped.

use crate::layout::PhysRect;
use crate::paint::geom::{bottom, right};
use crate::paint::raster::{over, scale4, RRect};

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
        for px in span.chunks_exact_mut(4) {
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
