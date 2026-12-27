//! Where a popup goes: next to its anchor on the preferred side, on the opposite side when the
//! preferred one does not fit the surface, and always shifted back inside the surface when the
//! popup is not larger than it.

use crate::layout::Rect;

/// The side of the anchor a popup prefers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Under the anchor, left edges aligned.
    Below,
    /// Over the anchor, left edges aligned.
    Above,
    /// To the right, top edges aligned (a submenu).
    Right,
    /// To the left, top edges aligned.
    Left,
}

impl Side {
    /// The opposite side.
    #[must_use]
    pub fn flipped(self) -> Self {
        match self {
            Self::Below => Self::Above,
            Self::Above => Self::Below,
            Self::Right => Self::Left,
            Self::Left => Self::Right,
        }
    }
}

fn beside(anchor: Rect, size: [f32; 2], towards: Side) -> Rect {
    let (x, y) = match towards {
        Side::Below => (anchor.x, anchor.y + anchor.h),
        Side::Above => (anchor.x, anchor.y - size[1]),
        Side::Right => (anchor.x + anchor.w, anchor.y),
        Side::Left => (anchor.x - size[0], anchor.y),
    };
    Rect {
        x,
        y,
        w: size[0],
        h: size[1],
    }
}

fn fits(r: Rect, surface: [f32; 2]) -> bool {
    r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= surface[0] && r.y + r.h <= surface[1]
}

fn shift(r: Rect, surface: [f32; 2]) -> Rect {
    let x = r.x.min(surface[0] - r.w).max(0.0);
    let y = r.y.min(surface[1] - r.h).max(0.0);
    Rect { x, y, ..r }
}

/// The rectangle of a popup of `size` for an `anchor` on a surface of `surface` logical pixels.
#[must_use]
pub fn place(anchor: Rect, size: [f32; 2], surface: [f32; 2], towards: Side) -> Rect {
    let first = beside(anchor, size, towards);
    if fits(first, surface) {
        return first;
    }
    let second = beside(anchor, size, towards.flipped());
    if fits(second, surface) {
        return second;
    }
    // Neither side fits whole: the one that keeps more of the popup inside after shifting along
    // the cross axis wins; the main axis is shifted back into the surface.
    let (a, b) = (shift(first, surface), shift(second, surface));
    let overlap = |r: Rect| {
        let w = (r.x + r.w).min(anchor.x + anchor.w) - r.x.max(anchor.x);
        let h = (r.y + r.h).min(anchor.y + anchor.h) - r.y.max(anchor.y);
        w.max(0.0) * h.max(0.0)
    };
    if overlap(a) <= overlap(b) {
        a
    } else {
        b
    }
}
