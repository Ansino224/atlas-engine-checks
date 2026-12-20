//! The 3D picture and the interface in one image, in one layer order (back to front):
//!
//! 1. the 3D picture (or the run's frame in the Game panel);
//! 2. the interface, whose see-through view node (`atlas_ui::Decl::see_through`) the paint pass
//!    clears to transparent;
//! 3. the view's own marks (the drag readout, name labels, the box of a box selection), children
//!    of the view node: blended over the picture and clipped to it;
//! 4. the overlays of the interface (menus, dropdowns, the palette, popups, tooltips), their
//!    shadows and rounded corners blended over the picture too.
//!
//! The hole is made where the view node paints, so nothing of the view ever covers a popup and
//! no mark of the view leaves it.
//!
//! - The window does it on the GPU: the presenter of `atlas-ui-host` draws the 3D texture first
//!   and the image over it ([`HoledImage`] keeps the image up to date with the damage of each
//!   frame, with the play frame inside the picture's edge).
//! - With no window (the screenshot command and the tests), [`under`] puts the RGBA rows of the
//!   picture under the image.

use atlas_ui::layout::PhysRect;
use atlas_ui::paint::Surface;
use atlas_ui::{NodeKind, UiTree};

/// The rectangles of the shown overlays of `tree` (popups and tooltips), in physical pixels:
/// the parts of the interface the paint pass draws after the whole tree, over everything (the
/// play frame stays under them, and a press there is not the run's).
#[must_use]
pub fn overlay_rects(tree: &UiTree) -> Vec<PhysRect> {
    let mut out = Vec::new();
    let mut stack: Vec<_> = tree.root().into_iter().collect();
    while let Some(node) = stack.pop() {
        let shown = tree.is_visible(node) == Some(true);
        if !shown {
            continue;
        }
        if matches!(tree.kind(node), Some(NodeKind::Popup | NodeKind::Tooltip)) {
            if let Some(r) = tree.physical_rect(node).filter(|r| r.w > 0 && r.h > 0) {
                out.push(r);
            }
        }
        stack.extend(tree.children(node));
    }
    out
}

/// The shown nodes under `view` that are not in the view's layer: the view is not see-through
/// (then `view` itself), or a mark under it is a `Popup` or `Tooltip` node, which paints in the
/// top layer, over the menus, and outside the view. Empty when the panel is right.
#[cfg(test)]
pub(crate) fn out_of_view_layer(tree: &UiTree, view: atlas_ui::UiNode) -> Vec<atlas_ui::UiNode> {
    if tree.is_see_through(view) != Some(true) {
        return vec![view];
    }
    let mut out = Vec::new();
    let mut stack: Vec<_> = tree.children(view).collect();
    while let Some(node) = stack.pop() {
        if tree.is_visible(node) != Some(true) {
            continue;
        }
        if matches!(tree.kind(node), Some(NodeKind::Popup | NodeKind::Tooltip)) {
            out.push(node);
        }
        stack.extend(tree.children(node));
    }
    out
}

fn contains(r: PhysRect, x: i64, y: i64) -> bool {
    x >= i64::from(r.x)
        && y >= i64::from(r.y)
        && x < i64::from(r.x) + i64::from(r.w)
        && y < i64::from(r.y) + i64::from(r.h)
}

/// The part of `a` inside `b`.
fn intersect(a: PhysRect, b: PhysRect) -> Option<PhysRect> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.x.saturating_add(a.w).min(b.x.saturating_add(b.w));
    let y1 = a.y.saturating_add(a.h).min(b.y.saturating_add(b.h));
    (x1 > x0 && y1 > y0).then_some(PhysRect {
        x: x0,
        y: y0,
        w: x1 - x0,
        h: y1 - y0,
    })
}

/// The play frame (studio-ux-v2 section 3.3): a line of [`PlayFrame::WIDTH`] physical pixels in
/// the theme's `play_frame` colour inside the edge of the picture while a run is live, dashed
/// while it is paused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayFrame {
    /// The colour, opaque RGBA.
    pub color: [u8; 4],
    /// Paused: dashes of [`PlayFrame::DASH`] pixels with gaps of [`PlayFrame::GAP`].
    pub dashed: bool,
}

impl PlayFrame {
    /// The width of the line in physical pixels.
    pub const WIDTH: i32 = 2; // fixed: the 2 px frame of the design
    /// The length of a dash.
    pub const DASH: i32 = 6; // fixed: a dash reads as one at the frame's width
    /// The gap between dashes.
    pub const GAP: i32 = 4; // fixed: shorter than a dash, so the line still reads as a frame

    /// Whether the pixel at `along` (distance along an edge) is drawn.
    fn on(self, along: i32) -> bool {
        !self.dashed || along.rem_euclid(Self::DASH + Self::GAP) < Self::DASH
    }
}

/// Paints `frame` inside the edge of `rect` (clipped to `region` and the surface), leaving the
/// pixels under one of `keep` (the shown overlays) as they are.
pub fn paint_frame(
    surface: &mut Surface,
    rect: PhysRect,
    frame: PlayFrame,
    keep: &[PhysRect],
    region: PhysRect,
) {
    let Some(area) = intersect(rect, region).and_then(|a| intersect(a, surface.bounds())) else {
        return;
    };
    let w = PlayFrame::WIDTH;
    let (left, right) = (rect.x + w, rect.x + rect.w - w);
    for y in area.y..area.y + area.h {
        let dy = y - rect.y;
        let horizontal = dy < w || dy >= rect.h - w;
        // A row inside the frame has only its two side bands to look at.
        let spans = if horizontal {
            [(area.x, area.x + area.w), (0, 0)]
        } else {
            [
                (area.x, left.min(area.x + area.w)),
                (right.max(area.x), area.x + area.w),
            ]
        };
        for (from, to) in spans {
            for x in from..to {
                let dx = x - rect.x;
                let vertical = dx < w || dx >= rect.w - w;
                let drawn = (horizontal && frame.on(dx)) || (vertical && frame.on(dy));
                if drawn && !keep.iter().any(|k| contains(*k, x.into(), y.into())) {
                    put(surface, x, y, frame.color);
                }
            }
        }
    }
}

fn put(surface: &mut Surface, x: i32, y: i32, color: [u8; 4]) {
    let (Ok(row), Ok(col)) = (usize::try_from(y), usize::try_from(x)) else {
        return;
    };
    let at = row * surface.stride + col * 4;
    if let Some(px) = surface.data.get_mut(at..at + 4) {
        px.copy_from_slice(&color);
    }
}

/// The image the window shows over the 3D view: the interface `surface`, whose view node at
/// `hole` the paint pass left transparent.
#[must_use]
pub fn ui_image(surface: &Surface, tree: &UiTree, hole: PhysRect) -> Surface {
    ui_image_framed(surface, tree, hole, None)
}

/// [`ui_image`] with the play frame inside the hole's edge, under the shown overlays of `tree`.
#[must_use]
pub fn ui_image_framed(
    surface: &Surface,
    tree: &UiTree,
    hole: PhysRect,
    frame: Option<PlayFrame>,
) -> Surface {
    let mut image = surface.clone();
    if let Some(f) = frame {
        let bounds = image.bounds();
        paint_frame(&mut image, hole, f, &overlay_rects(tree), bounds);
    }
    image
}

/// Puts `rgba` (`width` by `height`, tightly packed rows, opaque) under the image over `rect`:
/// each pixel becomes `image + (1 - image alpha) * picture`, so the hole shows the picture and
/// the rest of the image stays as it is. What falls outside the surface or the picture is left
/// out.
pub fn under(surface: &mut Surface, rect: PhysRect, rgba: &[u8], width: u32, height: u32) {
    let pic_w = usize::try_from(width).unwrap_or(0);
    let pic_h = usize::try_from(height).unwrap_or(0);
    if rgba.len() < pic_w * pic_h * 4 {
        return;
    }
    let cols = usize::try_from(rect.w.max(0)).unwrap_or(0).min(pic_w);
    let rows = usize::try_from(rect.h.max(0)).unwrap_or(0).min(pic_h);
    let (surface_w, surface_h) = (i64::from(surface.width), i64::from(surface.height));
    for row in 0..rows {
        let py = i64::from(rect.y) + i64::try_from(row).unwrap_or(i64::MAX);
        for col in 0..cols {
            let px = i64::from(rect.x) + i64::try_from(col).unwrap_or(i64::MAX);
            if px < 0 || py < 0 || px >= surface_w || py >= surface_h {
                continue;
            }
            let (Ok(px), Ok(py)) = (usize::try_from(px), usize::try_from(py)) else {
                continue;
            };
            let to = py * surface.stride + px * 4;
            let from = (row * pic_w + col) * 4;
            if let (Some(dst), Some(src)) =
                (surface.data.get_mut(to..to + 4), rgba.get(from..from + 3))
            {
                let left = 255 - u32::from(dst[3]);
                for (ui, view) in dst.iter_mut().zip(src) {
                    let sum = u32::from(*ui) + (left * u32::from(*view) + 127) / 255;
                    *ui = u8::try_from(sum.min(255)).unwrap_or(255);
                }
                dst[3] = 255;
            }
        }
    }
}

/// The image the window presents, kept up to date frame by frame: the damaged parts of the
/// interface are copied in and the play frame drawn again, so a frame uploads only what changed.
#[derive(Debug, Default)]
pub struct HoledImage {
    image: Option<Surface>,
    hole: Option<PhysRect>,
    keep: Vec<PhysRect>,
    /// The play frame of the next update, and the one the image holds.
    frame: Option<PlayFrame>,
    drawn: Option<PlayFrame>,
}

impl HoledImage {
    /// The play frame the next update draws inside the hole's edge (`None`: no run).
    pub fn set_frame(&mut self, frame: Option<PlayFrame>) {
        self.frame = frame;
    }

    /// Forgets the image (no viewport is shown); `true` when there was one, so the window
    /// uploads its next image whole.
    pub fn reset(&mut self) -> bool {
        self.hole = None;
        self.keep.clear();
        self.image.take().is_some()
    }

    /// Brings the image up to date with `surface` and its `damage`, the viewport at `hole` and
    /// the overlays of `tree`. Returns the image and the damage to upload: the whole image when
    /// the size, the hole or an overlay moved, else `damage`.
    pub fn update<'a>(
        &'a mut self,
        surface: &'a Surface,
        damage: &[PhysRect],
        tree: &UiTree,
        hole: PhysRect,
    ) -> (&'a Surface, Vec<PhysRect>) {
        let keep = overlay_rects(tree);
        let same = self.image.as_ref().is_some_and(|i| {
            (i.width, i.height) == (surface.width, surface.height)
                && self.hole == Some(hole)
                && self.keep == keep
                && self.drawn == self.frame
        });
        let frame = self.frame;
        let out = match self.image.as_mut() {
            Some(image) if same => {
                for r in damage {
                    copy_region(image, surface, *r);
                    if let Some(f) = frame {
                        paint_frame(image, hole, f, &keep, *r);
                    }
                }
                damage.to_vec()
            }
            _ => {
                let mut image = surface.clone();
                let bounds = image.bounds();
                if let Some(f) = frame {
                    paint_frame(&mut image, hole, f, &keep, bounds);
                }
                self.image = Some(image);
                vec![bounds]
            }
        };
        self.drawn = frame;
        self.hole = Some(hole);
        self.keep = keep;
        (self.image.as_ref().unwrap_or(surface), out)
    }
}

/// Copies the pixels of `r` from `from` into `to` (two surfaces of the same size).
fn copy_region(to: &mut Surface, from: &Surface, region: PhysRect) {
    let Some(region) = intersect(region, from.bounds()) else {
        return;
    };
    let (Ok(left), Ok(bytes)) = (usize::try_from(region.x), usize::try_from(region.w)) else {
        return;
    };
    let bytes = bytes * 4;
    for line in region.y..region.y + region.h {
        let Ok(line) = usize::try_from(line) else {
            continue;
        };
        let src_at = line * from.stride + left * 4;
        let dst_at = line * to.stride + left * 4;
        if let (Some(dst), Some(src)) = (
            to.data.get_mut(dst_at..dst_at + bytes),
            from.data.get(src_at..src_at + bytes),
        ) {
            dst.copy_from_slice(src);
        }
    }
}

/// A deterministic stand-in for the 3D picture (a gradient with a grid), for the pictures of
/// the interface around the viewport that must not depend on a graphics adapter.
#[must_use]
pub fn fake_view(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(usize::try_from(width * height * 4).unwrap_or(0));
    for y in 0..height {
        for x in 0..width {
            let grid = x % 32 == 0 || y % 32 == 0;
            let r = u8::try_from(40 + x * 60 / width.max(1)).unwrap_or(255);
            let g = u8::try_from(40 + y * 60 / height.max(1)).unwrap_or(255);
            let b = if grid { 140 } else { 70 };
            out.extend_from_slice(&[r, g, b, 255]);
        }
    }
    out
}
