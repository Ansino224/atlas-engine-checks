//! Rectangle helpers on the physical grid and the snapping rules.
//!
//! Snapping rules (the contract of the paint pass):
//! 1. A rectangle snaps by its **edges**: each edge is `round(v * scale)` (half away from
//!    zero), the size is the difference of the snapped edges, so neighbours that share a logical
//!    edge share the physical one. This is the rule of the layout pass; with no scroll offset a
//!    painted rectangle equals [`crate::UiTree::physical_rect`].
//! 2. A border or divider of positive logical width is at least one physical pixel wide.
//! 3. Corner radii are `round(r * scale)` and never exceed half of the shorter side.
//! 4. Blur, spread and offsets round to whole physical pixels.

use crate::layout::{PhysRect, Rect};

/// Far beyond any screen; keeps the casts to `i32` exact.
const EDGE_LIMIT: f32 = 1.0e9; // fixed: a physical coordinate never reaches a billion pixels

/// A length in physical pixels: `round(v * scale)`.
#[must_use]
pub fn snap_len(v: f32, scale: f32) -> i32 {
    let px = (v * scale).round().clamp(-EDGE_LIMIT, EDGE_LIMIT);
    #[expect(clippy::cast_possible_truncation, reason = "clamped to the i32 range")]
    {
        px as i32
    }
}

/// A logical rectangle snapped by its edges.
#[must_use]
pub fn snap_rect(r: Rect, scale: f32) -> PhysRect {
    let (x0, y0) = (snap_len(r.x, scale), snap_len(r.y, scale));
    PhysRect {
        x: x0,
        y: y0,
        w: snap_len(r.x + r.w, scale) - x0,
        h: snap_len(r.y + r.h, scale) - y0,
    }
}

/// A border width: zero stays zero, anything positive is at least one physical pixel.
#[must_use]
pub fn snap_border(w: f32, scale: f32) -> u16 {
    if w <= 0.0 {
        return 0;
    }
    u16::try_from(snap_len(w, scale).max(1)).unwrap_or(u16::MAX)
}

/// True when the rectangle has no pixel.
#[must_use]
pub fn is_empty(r: PhysRect) -> bool {
    r.w <= 0 || r.h <= 0
}

/// Right edge, widened so it cannot overflow.
#[must_use]
pub fn right(r: PhysRect) -> i64 {
    i64::from(r.x) + i64::from(r.w)
}

/// Bottom edge, widened so it cannot overflow.
#[must_use]
pub fn bottom(r: PhysRect) -> i64 {
    i64::from(r.y) + i64::from(r.h)
}

/// The pixels both rectangles have, `None` when there are none.
#[must_use]
pub fn intersect(a: PhysRect, b: PhysRect) -> Option<PhysRect> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = right(a).min(right(b));
    let y1 = bottom(a).min(bottom(b));
    if x1 <= i64::from(x0) || y1 <= i64::from(y0) {
        return None;
    }
    Some(PhysRect {
        x: x0,
        y: y0,
        w: i32::try_from(x1 - i64::from(x0)).ok()?,
        h: i32::try_from(y1 - i64::from(y0)).ok()?,
    })
}

/// The smallest rectangle holding both; an empty one is ignored.
#[must_use]
pub fn union(a: PhysRect, b: PhysRect) -> PhysRect {
    if is_empty(a) {
        return b;
    }
    if is_empty(b) {
        return a;
    }
    let x0 = a.x.min(b.x);
    let y0 = a.y.min(b.y);
    let x1 = right(a).max(right(b));
    let y1 = bottom(a).max(bottom(b));
    PhysRect {
        x: x0,
        y: y0,
        w: i32::try_from(x1 - i64::from(x0)).unwrap_or(i32::MAX),
        h: i32::try_from(y1 - i64::from(y0)).unwrap_or(i32::MAX),
    }
}

/// The union of two optional rectangles.
#[must_use]
pub fn union_opt(a: Option<PhysRect>, b: Option<PhysRect>) -> Option<PhysRect> {
    match (a, b) {
        (Some(a), Some(b)) => Some(union(a, b)),
        (a, None) => a,
        (None, b) => b,
    }
}

/// Number of pixels.
#[must_use]
pub fn area(r: PhysRect) -> i64 {
    if is_empty(r) {
        0
    } else {
        i64::from(r.w) * i64::from(r.h)
    }
}

/// True when the rectangles share a pixel or touch along an edge.
#[must_use]
pub fn touches(a: PhysRect, b: PhysRect) -> bool {
    !is_empty(a)
        && !is_empty(b)
        && i64::from(a.x) <= right(b)
        && i64::from(b.x) <= right(a)
        && i64::from(a.y) <= bottom(b)
        && i64::from(b.y) <= bottom(a)
}

/// True when the rectangles share at least one pixel.
#[must_use]
pub fn overlaps(a: PhysRect, b: PhysRect) -> bool {
    intersect(a, b).is_some()
}

/// The rectangle grown by `n` pixels on every side (`n` may be negative).
#[must_use]
pub fn grow(r: PhysRect, n: i32) -> PhysRect {
    PhysRect {
        x: r.x.saturating_sub(n),
        y: r.y.saturating_sub(n),
        w: r.w.saturating_add(n.saturating_mul(2)),
        h: r.h.saturating_add(n.saturating_mul(2)),
    }
}

/// Radii of a rectangle limited to half of its shorter side.
#[must_use]
pub fn clamp_radii(radii: [u16; 4], r: PhysRect) -> [u16; 4] {
    let half = u16::try_from((r.w.min(r.h).max(0)) / 2).unwrap_or(u16::MAX);
    radii.map(|v| v.min(half))
}
