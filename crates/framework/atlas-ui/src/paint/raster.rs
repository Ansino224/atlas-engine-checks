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
    let inv = 255 - u16::from(src[3]);
    for (d, s) in dst.iter_mut().zip(src) {
        *d = over_byte(*d, s, inv);
    }
}

/// One byte of [`over`]: `src + div255(dst * inv)`, at most 255. The sums of [`div255`] stay
/// below 65536 for a product of two bytes, so 16 bits hold them and more bytes fit a vector.
pub(crate) fn over_byte(dst: u8, src: u8, inv: u16) -> u8 {
    let x = u16::from(dst) * inv + 128;
    (((x + (x >> 8)) >> 8) as u8).saturating_add(src)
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

    /// How far a point (24.8) is, on each axis, past the centre of the corner of its quarter,
    /// and the radius of that corner.
    fn past_corner(&self, px: i64, py: i64) -> (i64, i64, i64) {
        let (cx, cy) = (
            i64::midpoint(self.x0, self.x1),
            i64::midpoint(self.y0, self.y1),
        );
        let (hx, hy) = ((self.x1 - self.x0) / 2, (self.y1 - self.y0) / 2);
        let (dx, dy) = (px - cx, py - cy);
        let corner = usize::from(dx >= 0) + if dy >= 0 { 2 } else { 0 };
        // 0 top-left, 1 top-right, 2 bottom-left, 3 bottom-right: map to the radii order.
        let r = self.r[[0, 1, 3, 2][corner]];
        (dx.abs() - (hx - r), dy.abs() - (hy - r), r)
    }

    /// The signed distance from a point (24.8) to the edge, negative inside.
    #[must_use]
    pub(crate) fn dist(&self, px: i64, py: i64) -> i64 {
        let (qx, qy, r) = self.past_corner(px, py);
        if qx <= 0 || qy <= 0 {
            return qx.max(qy) - r;
        }
        isqrt(qx * qx + qy * qy) - r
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
        let (qx, qy, radius) = self.past_corner(i64::from(x) * Q + Q / 2, i64::from(y) * Q + Q / 2);
        if qx <= 0 || qy <= 0 {
            return coverage_of(qx.max(qy) - radius);
        }
        // A pixel of the rectangle past the centre of a corner means that corner has a radius, so
        // `full` is positive. Half a pixel past the arc nothing is covered, half a pixel inside
        // it everything: only the pixels between pay for the square root.
        let d2 = qx * qx + qy * qy;
        let (out, full) = (radius + Q / 2, radius - Q / 2 + 1);
        if d2 >= out * out {
            return 0;
        }
        if d2 < full * full {
            return 255;
        }
        coverage_of(isqrt(d2) - radius)
    }

    /// The columns and the rows that cross no corner: in them every pixel of the rectangle is
    /// fully covered. One of the two is empty (its size not positive) when the corners meet.
    #[must_use]
    pub(crate) fn straight(&self) -> PhysRect {
        geom::grow(self.rect, -self.max_r)
    }

    /// The rectangle where coverage is always 255 (the interior away from the corners).
    #[must_use]
    pub(crate) fn solid_core(&self) -> Option<PhysRect> {
        let core = self.straight();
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The distance as the definition of a rounded rectangle gives it, with no shortcut.
    fn distance(shape: &RRect, at: [i64; 2]) -> i64 {
        let (qx, qy, radius) = shape.past_corner(at[0], at[1]);
        let (ox, oy) = (qx.max(0), qy.max(0));
        isqrt(ox * ox + oy * oy) + qx.max(qy).min(0) - radius
    }

    #[test]
    fn coverage_is_that_of_the_distance_on_every_pixel() {
        let sizes = [(1, 1), (7, 3), (24, 24), (41, 30), (6, 60)];
        let all_radii = [
            [0; 4],
            [1; 4],
            [3; 4],
            [12; 4],
            [0, 5, 9, 14],
            [20, 1, 2, 3],
        ];
        for (w, h) in sizes {
            let rect = PhysRect { x: -3, y: 2, w, h };
            for radii in all_radii {
                let shape = RRect::new(rect, radii);
                let straight = shape.straight();
                for (x, y) in (2..2 + h).flat_map(|y| (-3..w - 3).map(move |x| (x, y))) {
                    let at = [x, y].map(|v| i64::from(v) * Q + Q / 2);
                    let want = distance(&shape, at);
                    assert_eq!(shape.dist(at[0], at[1]), want, "{rect:?} {radii:?} {x} {y}");
                    // The rows and columns that cross no corner are full, whatever the distance.
                    let full = (straight.x..straight.x + straight.w).contains(&x)
                        || (straight.y..straight.y + straight.h).contains(&y);
                    let want = if full { 255 } else { coverage_of(want) };
                    assert_eq!(shape.coverage(x, y), want, "{rect:?} {radii:?} {x} {y}");
                }
            }
        }
    }
}
