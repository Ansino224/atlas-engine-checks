//! The pure parts of showing a software surface: which rectangles to upload and when a window
//! can be drawn at all. The GPU part is in `present_gpu` (feature `present`).

use atlas_ui::layout::PhysRect;

/// Damage that covers at least this share (percent) of the image is uploaded whole.
const WHOLE_PERCENT: i64 = 50; // fixed: one big copy beats many small ones past half the image

/// What to copy to the texture this frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Upload {
    /// Nothing changed.
    Nothing,
    /// The whole image.
    Whole,
    /// These rectangles, inside the image.
    Regions(Vec<PhysRect>),
}

/// The part of `r` inside a `width` by `height` image, `None` when nothing is left.
#[must_use]
pub fn clamp_rect(r: PhysRect, width: u32, height: u32) -> Option<PhysRect> {
    let w = i64::from(width);
    let h = i64::from(height);
    let x0 = i64::from(r.x).max(0);
    let y0 = i64::from(r.y).max(0);
    let x1 = (i64::from(r.x) + i64::from(r.w)).min(w);
    let y1 = (i64::from(r.y) + i64::from(r.h)).min(h);
    if r.w <= 0 || r.h <= 0 || x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some(PhysRect {
        x: i32::try_from(x0).ok()?,
        y: i32::try_from(y0).ok()?,
        w: i32::try_from(x1 - x0).ok()?,
        h: i32::try_from(y1 - y0).ok()?,
    })
}

/// Whether a drawable of this size can be drawn (a minimised window reports zero).
#[must_use]
pub fn drawable(size: (u32, u32)) -> bool {
    size.0 > 0 && size.1 > 0
}

/// What to upload for this damage on an image of `width` by `height`; `force` uploads the whole
/// image (a new texture).
#[must_use]
pub fn plan_upload(damage: &[PhysRect], width: u32, height: u32, force: bool) -> Upload {
    if force {
        return Upload::Whole;
    }
    let regions: Vec<PhysRect> = damage
        .iter()
        .filter_map(|r| clamp_rect(*r, width, height))
        .collect();
    if regions.is_empty() {
        return Upload::Nothing;
    }
    let area: i64 = regions
        .iter()
        .map(|r| i64::from(r.w) * i64::from(r.h))
        .sum();
    if area * 100 >= i64::from(width) * i64::from(height) * WHOLE_PERCENT {
        Upload::Whole
    } else {
        Upload::Regions(regions)
    }
}

/// One draw of a presented frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Draw {
    /// The layer with this index.
    Layer(usize),
    /// The image.
    Image,
}

/// The draws of a frame with `layers` layers, in order: every layer first, then the image over
/// them. The image is blended by its alpha, so a transparent hole in it shows the layer below
/// and everything it paints (a menu, a popup) stays over the layer.
#[must_use]
pub fn draw_order(layers: usize) -> Vec<Draw> {
    let mut out: Vec<Draw> = (0..layers).map(Draw::Layer).collect();
    out.push(Draw::Image);
    out
}

/// The rectangle of a layer drawn under the image, in clip space (`x0`, `y_top`, `x1`,
/// `y_bottom`, y up), for an image of `width` by `height`; `None` when nothing of it shows.
#[must_use]
#[expect(
    clippy::cast_precision_loss,
    reason = "surface coordinates are far below 2^24"
)]
pub fn layer_clip(rect: PhysRect, width: u32, height: u32) -> Option<[f32; 4]> {
    clamp_rect(rect, width, height)?;
    let (w, h) = (width as f32, height as f32);
    let x0 = rect.x as f32;
    let y0 = rect.y as f32;
    let x1 = x0 + rect.w as f32;
    let y1 = y0 + rect.h as f32;
    Some([
        x0 / w * 2.0 - 1.0,
        1.0 - y0 / h * 2.0,
        x1 / w * 2.0 - 1.0,
        1.0 - y1 / h * 2.0,
    ])
}
