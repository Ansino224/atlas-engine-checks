//! Pixel math of the software painter: integer only, so every machine gives the same bits.
//!
//! Colour pipeline. Inputs are 8-bit sRGB with straight alpha. A source is premultiplied once
//! (`channel * alpha / 255`, rounded), scaled by the shape coverage (0 to 255), and blended
//! "over" the premultiplied RGBA8 destination: `dst = src + dst * (255 - src_alpha) / 255`.
//! Blending happens in **sRGB space, not linear light**: it is what the design tokens and
//! their contrast audit assume, what browsers and most interface toolkits do (a 50 percent
//! black over white is the mid grey the designer picked), and what the GPU painter blends in
//! (ui-runtime 12.4, the display colour space). Gradients interpolate in the same space. The
//! cost is the usual darkening of translucent edges; the benefit is that integers suffice.
//! Every division by 255 is the exact rounding [`div255`]. Coverage comes from signed
//! distances in 24.8 fixed point (pixel centres at `+128`), square roots by `isqrt`: no
//! floating point reaches a pixel.

use atlas_ui_style::Rgba;

use crate::layout::PhysRect;
use crate::paint::geom;
use crate::paint::list::{Gradient, STOP_ONE};

/// Fixed-point scale of distances: 8 fractional bits.
const Q: i64 = 256; // fixed: distances are 24.8 fixed point

/// `round(x / 255)` for `x` up to 65025 (a product of two bytes).
#[must_use]
pub(crate) fn div255(x: u32) -> u32 {
    (x + 128 + ((x + 128) >> 8)) >> 8
}

/// A straight-alpha colour as premultiplied bytes.
#[must_use]
pub(crate) fn premul(c: Rgba) -> [u8; 4] {
    let a = u32::from(c.a);
    [
        div255(u32::from(c.r) * a) as u8,
        div255(u32::from(c.g) * a) as u8,
        div255(u32::from(c.b) * a) as u8,
        c.a,
    ]
}

/// A premultiplied pixel scaled by `k / 255`.
#[must_use]
pub(crate) fn scale4(p: [u8; 4], k: u32) -> [u8; 4] {
    if k >= 255 {
        return p;
    }
    p.map(|c| div255(u32::from(c) * k) as u8)
}

/// `dst = src + dst * (255 - src_alpha) / 255`.
pub(crate) fn over(dst: &mut [u8], src: [u8; 4]) {
    let inv = 255 - u32::from(src[3]);
    for i in 0..4 {
        dst[i] = (u32::from(src[i]) + div255(u32::from(dst[i]) * inv)).min(255) as u8;
    }
}

/// Coverage (0 to 255) of a pixel whose centre is `d` away from the edge (24.8, negative inside).
#[must_use]
fn coverage_of(d: i64) -> u32 {
    let v = (Q / 2 - d).clamp(0, Q);
    ((v * 255 + 128) >> 8) as u32
}

fn isqrt(v: i64) -> i64 {
    u64::try_from(v).map_or(0, |u| i64::try_from(u.isqrt()).unwrap_or(0))
}

/// A rounded rectangle with a signed distance in 24.8 fixed point.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RRect {
    rect: PhysRect,
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
    r: [i64; 4],
    max_r: i32,
}

impl RRect {
    /// The rectangle with its radii limited to half the shorter side.
    #[must_use]
    pub(crate) fn new(rect: PhysRect, radii: [u16; 4]) -> Self {
        let radii = geom::clamp_radii(radii, rect);
        let max_r = i32::from(radii.into_iter().max().unwrap_or(0));
        Self {
            rect,
            x0: i64::from(rect.x) * Q,
            y0: i64::from(rect.y) * Q,
            x1: geom::right(rect) * Q,
            y1: geom::bottom(rect) * Q,
            r: radii.map(|v| i64::from(v) * Q),
            max_r,
        }
    }

    /// The signed distance from a point (24.8) to the edge, negative inside.
    #[must_use]
    pub(crate) fn dist(&self, px: i64, py: i64) -> i64 {
        let (cx, cy) = (
            i64::midpoint(self.x0, self.x1),
            i64::midpoint(self.y0, self.y1),
        );
        let (hx, hy) = ((self.x1 - self.x0) / 2, (self.y1 - self.y0) / 2);
        let (dx, dy) = (px - cx, py - cy);
        let corner = usize::from(dx >= 0) + if dy >= 0 { 2 } else { 0 };
        // 0 top-left, 1 top-right, 2 bottom-left, 3 bottom-right: map to the radii order.
        let r = self.r[[0, 1, 3, 2][corner]];
        let qx = dx.abs() - (hx - r);
        let qy = dy.abs() - (hy - r);
        let (ox, oy) = (qx.max(0), qy.max(0));
        isqrt(ox * ox + oy * oy) + qx.max(qy).min(0) - r
    }

    /// The coverage of the pixel `(x, y)`.
    #[must_use]
    pub(crate) fn coverage(&self, x: i32, y: i32) -> u32 {
        let b = self.rect;
        if x < b.x || y < b.y || i64::from(x) >= geom::right(b) || i64::from(y) >= geom::bottom(b) {
            return 0;
        }
        let m = self.max_r;
        let in_x = x >= b.x + m && i64::from(x) < geom::right(b) - i64::from(m);
        let in_y = y >= b.y + m && i64::from(y) < geom::bottom(b) - i64::from(m);
        if in_x || in_y {
            return 255;
        }
        coverage_of(self.dist(i64::from(x) * Q + Q / 2, i64::from(y) * Q + Q / 2))
    }

    /// The rectangle where coverage is always 255 (the interior away from the corners).
    #[must_use]
    pub(crate) fn solid_core(&self) -> Option<PhysRect> {
        let core = geom::grow(self.rect, -self.max_r);
        (!geom::is_empty(core)).then_some(core)
    }
}

/// The alpha of a shadow at a pixel: 1 under the shape, 0 beyond half the blur, a smooth step
/// of the signed distance between.
#[must_use]
pub(crate) fn shadow_alpha(shape: &RRect, x: i32, y: i32, blur: u16) -> u32 {
    let d = shape.dist(i64::from(x) * Q + Q / 2, i64::from(y) * Q + Q / 2);
    if blur == 0 {
        return coverage_of(d);
    }
    let width = i64::from(blur) * Q;
    let u = ((width / 2 - d) * 65536 / width).clamp(0, 65536);
    let smooth = (((u * u) >> 16) * (3 * 65536 - 2 * u)) >> 16;
    ((smooth * 255 + 32768) >> 16) as u32
}

/// The straight colour of a gradient at a pixel (rect-local coordinates).
#[must_use]
pub(crate) fn gradient_at(gradient: &Gradient, lx: i32, ly: i32) -> Rgba {
    let stops = &gradient.stops[..usize::from(gradient.count).clamp(2, 4)];
    let (dx, dy) = (
        i64::from(gradient.to[0]) - i64::from(gradient.from[0]),
        i64::from(gradient.to[1]) - i64::from(gradient.from[1]),
    );
    let len2 = dx * dx + dy * dy;
    let along = if len2 == 0 {
        0
    } else {
        let px = (i64::from(lx) * Q + Q / 2) - i64::from(gradient.from[0]) * Q;
        let py = (i64::from(ly) * Q + Q / 2) - i64::from(gradient.from[1]) * Q;
        ((px * dx + py * dy) * i64::from(STOP_ONE) / (len2 * Q)).clamp(0, i64::from(STOP_ONE))
    };
    let pos = along as u32;
    let first = stops[0];
    if pos <= u32::from(first.at) {
        return first.color;
    }
    for pair in stops.windows(2) {
        let (lo, hi) = (pair[0], pair[1]);
        if pos <= u32::from(hi.at) {
            let span = u32::from(hi.at).saturating_sub(u32::from(lo.at)).max(1);
            let weight = (pos - u32::from(lo.at)) * 65536 / span;
            let mix = |from: u8, to: u8| -> u8 {
                ((u32::from(from) * (65536 - weight) + u32::from(to) * weight + 32768) >> 16) as u8
            };
            return Rgba {
                r: mix(lo.color.r, hi.color.r),
                g: mix(lo.color.g, hi.color.g),
                b: mix(lo.color.b, hi.color.b),
                a: mix(lo.color.a, hi.color.a),
            };
        }
    }
    stops[stops.len() - 1].color
}

/// Distance from the pixel centre `(px, py)` to the segment `a b` (all 24.8).
fn segment_dist(px: i64, py: i64, a: [i64; 2], b: [i64; 2]) -> i64 {
    let (abx, aby) = (b[0] - a[0], b[1] - a[1]);
    let (apx, apy) = (px - a[0], py - a[1]);
    let len2 = abx * abx + aby * aby;
    let (cx, cy) = if len2 == 0 {
        (a[0], a[1])
    } else {
        let t = (apx * abx + apy * aby).clamp(0, len2);
        let along = |v: i64| (i128::from(v) * i128::from(t) / i128::from(len2)) as i64;
        (a[0] + along(abx), a[1] + along(aby))
    };
    let (ex, ey) = (px - cx, py - cy);
    isqrt(ex * ex + ey * ey)
}

/// The coverage of a pixel by a line of this width through the points: corners of pixels, or
/// their centres when `centred` (the same as moving every point half a pixel right and down).
#[must_use]
pub(crate) fn line_coverage(points: &[[i32; 2]], width: u16, centred: bool, x: i32, y: i32) -> u32 {
    let half = if centred { 0 } else { Q / 2 };
    let (px, py) = (i64::from(x) * Q + half, i64::from(y) * Q + half);
    let q = |p: [i32; 2]| [i64::from(p[0]) * Q, i64::from(p[1]) * Q];
    let d = match points {
        [] => return 0,
        [only] => segment_dist(px, py, q(*only), q(*only)),
        _ => points
            .windows(2)
            .map(|w| segment_dist(px, py, q(w[0]), q(w[1])))
            .min()
            .unwrap_or(i64::MAX),
    };
    coverage_of(d - i64::from(width) * Q / 2)
}
