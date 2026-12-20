//! Plain values of layout: lengths, edges, sizes, rectangles and the measure hook.

use atlas_ui_style::tokens::Space;

use crate::kind::NodeKind;
use crate::tree::UiNode;

/// A length of the layout input. Spacing tokens resolve through the density of the surface when
/// the style reaches the engine, so a density switch moves every token without a new style.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Len {
    /// Decided by the container (the CSS `auto`).
    Auto,
    /// Logical pixels.
    Px(f32),
    /// A fraction of the containing block: `0.5` is 50 percent.
    Pct(f32),
    /// A step of the spacing scale, shifted by the density.
    Space(Space),
}

impl Len {
    /// Zero logical pixels.
    pub const ZERO: Self = Self::Px(0.0);

    /// The pixels of a token or fixed length after the density shift; `None` for `Auto` and `Pct`.
    #[must_use]
    pub fn px(self, shift: i8) -> Option<f32> {
        match self {
            Self::Px(v) => Some(v),
            Self::Space(s) => Some(f32::from(s.shift(shift).px())),
            Self::Auto | Self::Pct(_) => None,
        }
    }
}

/// Four sides in logical terms: `start` and `end` follow the reading direction of the surface,
/// so right-to-left mirrors them without a second style.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edges {
    /// The side where a line of text begins.
    pub start: Len,
    /// The side where a line of text ends.
    pub end: Len,
    /// The top side.
    pub top: Len,
    /// The bottom side.
    pub bottom: Len,
}

impl Edges {
    /// Every side zero.
    pub const ZERO: Self = Self::all(Len::ZERO);
    /// Every side `auto` (for insets: not set).
    pub const AUTO: Self = Self::all(Len::Auto);

    /// The same length on every side.
    #[must_use]
    pub const fn all(len: Len) -> Self {
        Self {
            start: len,
            end: len,
            top: len,
            bottom: len,
        }
    }

    /// One length on the start and end sides and another on top and bottom.
    #[must_use]
    pub const fn xy(x: Len, y: Len) -> Self {
        Self {
            start: x,
            end: x,
            top: y,
            bottom: y,
        }
    }
}

/// Width and height.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    /// Horizontal extent.
    pub w: f32,
    /// Vertical extent.
    pub h: f32,
}

/// A rectangle in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl Rect {
    /// The same rectangle with every number as its bit pattern (for exact comparisons).
    #[must_use]
    pub fn bits(self) -> [u32; 4] {
        [
            self.x.to_bits(),
            self.y.to_bits(),
            self.w.to_bits(),
            self.h.to_bits(),
        ]
    }
}

/// A rectangle on the physical pixel grid of the surface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhysRect {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub w: i32,
    /// Height.
    pub h: i32,
}

/// The room offered on one axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Avail {
    /// This many logical pixels.
    Definite(f32),
    /// As small as the content can be (the longest word of a text).
    MinContent,
    /// As large as the content wants (a text on one line).
    MaxContent,
}

/// What the engine asks a measured leaf: sizes already decided and the room offered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Constraint {
    /// The width if it is already decided.
    pub known_w: Option<f32>,
    /// The height if it is already decided.
    pub known_h: Option<f32>,
    /// The width offered.
    pub avail_w: Avail,
    /// The height offered.
    pub avail_h: Avail,
}

/// A measure request for one node: who, what it holds and the constraint. Min-content,
/// max-content and fit-content are the three kinds of `avail_w`.
#[derive(Clone, Copy, Debug)]
pub struct MeasureCall<'a> {
    /// The node.
    pub node: UiNode,
    /// Its kind (a measurer picks text, image or control by it).
    pub kind: NodeKind,
    /// Its text.
    pub text: &'a str,
    /// The constraint.
    pub constraint: Constraint,
}

/// Answers the size of a measured leaf. Text measurement is another module: it implements this.
pub trait Measure {
    /// The content size of the node under the constraint (pixels, finite, not negative).
    fn measure(&mut self, call: &MeasureCall<'_>) -> Size;
}

impl<F: FnMut(&MeasureCall<'_>) -> Size> Measure for F {
    fn measure(&mut self, call: &MeasureCall<'_>) -> Size {
        self(call)
    }
}

/// The measurer of a tree with no content: every leaf is empty.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoMeasure;

impl Measure for NoMeasure {
    fn measure(&mut self, _call: &MeasureCall<'_>) -> Size {
        Size::default()
    }
}
