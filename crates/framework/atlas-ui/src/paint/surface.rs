//! The pixel target, the painter trait and the resource hooks a painter calls.

use crate::layout::PhysRect;
use crate::paint::geom::intersect;
use crate::paint::list::{DrawList, GlyphRunId, ImageHandle};
use crate::paint::shift::moved;

/// An RGBA8 premultiplied pixel buffer with the scale factor it was laid out for.
#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    /// Width in physical pixels.
    pub width: u32,
    /// Height in physical pixels.
    pub height: u32,
    /// Physical pixels per logical pixel (informational: the list is already physical).
    pub scale: f32,
    /// Bytes from one row to the next.
    pub stride: usize,
    /// The pixels, rows top to bottom, four bytes each: premultiplied red, green, blue, alpha.
    pub data: Vec<u8>,
}

impl Surface {
    /// A transparent surface.
    #[must_use]
    pub fn new(width: u32, height: u32, scale: f32) -> Self {
        let stride = width as usize * 4;
        Self {
            width,
            height,
            scale,
            stride,
            data: vec![0; stride * height as usize],
        }
    }

    /// The whole surface as a rectangle.
    #[must_use]
    pub fn bounds(&self) -> PhysRect {
        PhysRect {
            x: 0,
            y: 0,
            w: i32::try_from(self.width).unwrap_or(i32::MAX),
            h: i32::try_from(self.height).unwrap_or(i32::MAX),
        }
    }

    /// The pixel at `(x, y)`, transparent outside the surface.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        if x >= self.width || y >= self.height {
            return [0; 4];
        }
        let i = y as usize * self.stride + x as usize * 4;
        [
            self.data[i],
            self.data[i + 1],
            self.data[i + 2],
            self.data[i + 3],
        ]
    }

    /// Sets every pixel to transparent.
    pub fn clear(&mut self) {
        self.data.fill(0);
    }

    /// Moves drawn pixels: each pixel of `to` takes the one that is `by` away from it (right
    /// and down), as they were before the call. Pixels whose source or place is outside the
    /// surface keep theirs.
    pub fn shift(&mut self, to: PhysRect, by: [i32; 2]) {
        let all = self.bounds();
        let Some(to) = intersect(to, all).and_then(|t| intersect(t, moved(all, by))) else {
            return;
        };
        // `to` and its source are inside the surface, so no offset is negative.
        let stride = self.stride;
        let at = |x: i32, y: i32| y as usize * stride + x as usize * 4;
        let bytes = to.w as usize * 4;
        let mut row = |y: i32| {
            let from = at(to.x - by[0], y - by[1]);
            self.data.copy_within(from..from + bytes, at(to.x, y));
        };
        // Away from the side it moves to, so no row is read after it was written.
        if by[1] > 0 {
            (to.y..to.y + to.h).rev().for_each(&mut row);
        } else {
            (to.y..to.y + to.h).for_each(&mut row);
        }
    }
}

/// What one paint call did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaintStats {
    /// Commands of the list.
    pub commands: usize,
    /// Batches executed (0 when the painter does not batch).
    pub batches: usize,
    /// Damage rectangles painted.
    pub damage_rects: usize,
    /// Pixel writes (a pixel under several commands counts once per command).
    pub pixels_written: u64,
}

/// A painter: draws a frame's list into a surface. The GPU painter of `atlas-ui-render` is
/// the other implementation.
///
/// The content of every rectangle of `damage` is replaced: it is cleared to transparent and the
/// whole list is replayed inside it. Pixels outside the damage are untouched. To paint a whole
/// frame pass `[surface.bounds()]`; an empty slice paints nothing.
pub trait UiPainter {
    /// Paints `list` into `surface` inside `damage`.
    fn paint(&mut self, list: &DrawList, surface: &mut Surface, damage: &[PhysRect]) -> PaintStats;
}

/// A coverage bitmap of one shaped run.
#[derive(Clone, Copy, Debug)]
pub struct GlyphBitmap<'a> {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Offset of the bitmap's left edge from the run origin.
    pub left: i32,
    /// Offset of the bitmap's top edge from the run origin.
    pub top: i32,
    /// Alpha coverage, `width * height` bytes, rows top to bottom.
    pub alpha: &'a [u8],
}

/// Gives the painter the coverage of a shaped run (text shaping is another module).
pub trait GlyphSource {
    /// The bitmap of `run` at `scale` physical pixels per logical pixel, `None` when unknown.
    fn bitmap(&mut self, run: GlyphRunId, scale: f32) -> Option<GlyphBitmap<'_>>;

    /// Drops the pictures kept only to be fast.
    fn trim(&mut self) {}
}

/// An image the painter can sample: RGBA8 premultiplied.
#[derive(Clone, Copy, Debug)]
pub struct ImageView<'a> {
    /// Width in texels.
    pub width: u32,
    /// Height in texels.
    pub height: u32,
    /// `width * height * 4` bytes, rows top to bottom.
    pub rgba: &'a [u8],
}

/// Gives the painter the texels of an image handle.
pub trait ImageSource {
    /// The image, `None` when the handle is unknown.
    fn image(&self, handle: ImageHandle) -> Option<ImageView<'_>>;
}
