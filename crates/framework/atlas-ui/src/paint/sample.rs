//! How the software painter samples an image: the fit, the two filters and the tint.

use atlas_ui_style::Rgba;

use crate::layout::PhysRect;
use crate::paint::list::Fit;
use crate::paint::raster::div255;
use crate::paint::surface::ImageView;

/// The rectangle an image of `iw` by `ih` texels occupies under a fit (it may exceed `rect`).
pub(super) fn fit_dest(rect: PhysRect, fit: Fit, iw: i64, ih: i64) -> PhysRect {
    let (rw, rh) = (i64::from(rect.w), i64::from(rect.h));
    let by_width = |()| (rw, ((rw * ih + iw / 2) / iw).max(1));
    let by_height = |()| (((rh * iw + ih / 2) / ih).max(1), rh);
    let (w, h) = match fit {
        Fit::Stretch => return rect,
        Fit::Natural => (iw, ih),
        Fit::Contain => {
            if rw * ih <= rh * iw {
                by_width(())
            } else {
                by_height(())
            }
        }
        Fit::Cover => {
            if rw * ih >= rh * iw {
                by_width(())
            } else {
                by_height(())
            }
        }
    };
    let (w, h) = (
        i32::try_from(w).unwrap_or(i32::MAX),
        i32::try_from(h).unwrap_or(i32::MAX),
    );
    PhysRect {
        x: rect.x + (rect.w - w).div_euclid(2),
        y: rect.y + (rect.h - h).div_euclid(2),
        w,
        h,
    }
}

fn texel(view: &ImageView<'_>, x: i64, y: i64) -> [u8; 4] {
    let x = x.clamp(0, i64::from(view.width) - 1) as usize;
    let y = y.clamp(0, i64::from(view.height) - 1) as usize;
    let i = (y * view.width as usize + x) * 4;
    [
        view.rgba[i],
        view.rgba[i + 1],
        view.rgba[i + 2],
        view.rgba[i + 3],
    ]
}

pub(super) fn nearest(view: &ImageView<'_>, uq: i64, vq: i64) -> [u8; 4] {
    texel(
        view,
        (uq * i64::from(view.width)) >> 16,
        (vq * i64::from(view.height)) >> 16,
    )
}

pub(super) fn bilinear(view: &ImageView<'_>, uq: i64, vq: i64) -> [u8; 4] {
    let fx = uq * i64::from(view.width) - 32768;
    let fy = vq * i64::from(view.height) - 32768;
    let (x0, y0) = (fx >> 16, fy >> 16);
    let (wx, wy) = ((fx & 0xFFFF) >> 8, (fy & 0xFFFF) >> 8);
    let taps = [
        (texel(view, x0, y0), (256 - wx) * (256 - wy)),
        (texel(view, x0 + 1, y0), wx * (256 - wy)),
        (texel(view, x0, y0 + 1), (256 - wx) * wy),
        (texel(view, x0 + 1, y0 + 1), wx * wy),
    ];
    let mut out = [0u8; 4];
    for (c, o) in out.iter_mut().enumerate() {
        let sum: i64 = taps.iter().map(|(t, w)| i64::from(t[c]) * w).sum();
        *o = ((sum + 32768) >> 16) as u8;
    }
    out
}

/// A premultiplied texel times a straight-alpha tint.
pub(super) fn tint_px(t: [u8; 4], tint: Rgba) -> [u8; 4] {
    let a = u32::from(tint.a);
    let ch = |c: u8, k: u8| div255(div255(u32::from(c) * u32::from(k)) * a) as u8;
    [
        ch(t[0], tint.r),
        ch(t[1], tint.g),
        ch(t[2], tint.b),
        div255(u32::from(t[3]) * a) as u8,
    ]
}
