//! Anchors (design 6.2): a node pinned to the sides of its parent, and the safe-area insets of a
//! surface. An anchored node is out of the flow; the engine resolves its insets and the pass
//! shifts the result by the pivot.

use atlas_core::{err, Result};

use crate::errors::INVALID_CONSTRAINT;
use crate::layout::types::{Edges, Len};

/// Where a node is pinned: insets from the sides of the parent (`Auto` is not pinned to that
/// side) and a pivot, the point of the node that sits on the anchor, as a fraction of its size.
/// `start` and `end` follow the reading direction, so right-to-left mirrors the anchor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    /// Distance from the start side.
    pub start: Len,
    /// Distance from the end side.
    pub end: Len,
    /// Distance from the top.
    pub top: Len,
    /// Distance from the bottom.
    pub bottom: Len,
    /// The pivot as a fraction of the node size: `[0.5, 0.5]` is its centre.
    pub pivot: [f32; 2],
}

impl Anchor {
    /// Pinned to a point measured from the start and top sides.
    #[must_use]
    pub const fn at(start: Len, top: Len) -> Self {
        Self {
            start,
            end: Len::Auto,
            top,
            bottom: Len::Auto,
            pivot: [0.0, 0.0],
        }
    }

    /// Pinned to a point measured from the end and bottom sides.
    #[must_use]
    pub const fn corner(end: Len, bottom: Len) -> Self {
        Self {
            start: Len::Auto,
            end,
            top: Len::Auto,
            bottom,
            pivot: [0.0, 0.0],
        }
    }

    /// The centre of the parent, with the centre of the node on it.
    #[must_use]
    pub const fn centered() -> Self {
        Self::at(Len::Pct(0.5), Len::Pct(0.5)).pivot(0.5, 0.5)
    }

    /// The same anchor with another pivot.
    #[must_use]
    pub const fn pivot(mut self, x: f32, y: f32) -> Self {
        self.pivot = [x, y];
        self
    }

    /// The insets the engine resolves.
    #[must_use]
    pub(crate) const fn insets(&self) -> Edges {
        Edges {
            start: self.start,
            end: self.end,
            top: self.top,
            bottom: self.bottom,
        }
    }

    /// Checks the anchor.
    ///
    /// # Errors
    /// `ATL-UI-0004` when an inset or the pivot is not a number.
    pub fn validate(&self) -> Result<()> {
        let finite = |len: Len| match len {
            Len::Px(v) | Len::Pct(v) => v.is_finite(),
            Len::Auto | Len::Space(_) => true,
        };
        let sides = [self.start, self.end, self.top, self.bottom];
        if !sides.into_iter().all(finite) || !self.pivot.iter().all(|v| v.is_finite()) {
            return Err(err!(
                INVALID_CONSTRAINT,
                reason = "an anchor inset or pivot is not a number"
            ));
        }
        Ok(())
    }
}

/// Room of the surface that must stay empty (a notch, rounded corners, a task bar), in logical
/// pixels. The root of the tree lies inside it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SafeArea {
    /// The side where a line of text begins.
    pub start: f32,
    /// The side where a line of text ends.
    pub end: f32,
    /// The top side.
    pub top: f32,
    /// The bottom side.
    pub bottom: f32,
}

impl SafeArea {
    /// Whether every side is zero or more and a number.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        [self.start, self.end, self.top, self.bottom]
            .iter()
            .all(|v| v.is_finite() && *v >= 0.0)
    }
}
