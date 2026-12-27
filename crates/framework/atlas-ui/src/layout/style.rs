//! The layout input of a node: a small CSS-defined subset (stack, grid, absolute) in logical
//! terms, checked at the boundary.

use atlas_core::{err, Result};

use crate::errors::INVALID_CONSTRAINT;
use crate::kind::NodeKind;
use crate::layout::anchor::Anchor;
use crate::layout::types::{Edges, Len};

/// The main axis of a stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// Children side by side.
    Row,
    /// Children one under another.
    Column,
}

/// How a child sits on the cross axis (or in its grid cell).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    /// At the start.
    Start,
    /// At the end.
    End,
    /// In the middle.
    Center,
    /// Filling the cross axis.
    Stretch,
}

/// How free room on the main axis is shared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Justify {
    /// Children at the start.
    Start,
    /// Children at the end.
    End,
    /// Children in the middle.
    Center,
    /// Free room between the children.
    SpaceBetween,
    /// Free room around each child.
    SpaceAround,
    /// Equal room between and around.
    SpaceEvenly,
}

/// A flex container.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stack {
    /// The main axis.
    pub axis: Axis,
    /// Whether children that do not fit continue on a new line.
    pub wrap: bool,
    /// Room between children and between lines.
    pub gap: Len,
    /// Cross-axis alignment of the children.
    pub align: Align,
    /// Main-axis distribution of free room.
    pub justify: Justify,
}

/// One grid track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Track {
    /// A fixed size in logical pixels.
    Px(f32),
    /// A share of the free room (the CSS `fr`).
    Fr(f32),
    /// As the content of the cells needs.
    Auto,
    /// The smallest the content can be.
    MinContent,
    /// The largest the content wants.
    MaxContent,
}

/// A grid container.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    /// The column tracks.
    pub columns: Vec<Track>,
    /// The row tracks.
    pub rows: Vec<Track>,
    /// Room between tracks.
    pub gap: Len,
    /// How an item sits in its cell.
    pub align: Align,
}

/// What kind of container a node is.
#[derive(Clone, Debug, PartialEq)]
pub enum Container {
    /// Flexbox.
    Stack(Stack),
    /// A grid.
    Grid(Grid),
}

/// Where a node sits among its siblings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Position {
    /// In the flow of the parent.
    Flow,
    /// Out of the flow: takes no room from its siblings and sits by its insets (an overlay,
    /// a popup, a drag image).
    Absolute(Edges),
    /// Out of the flow and pinned to the sides of the parent with a pivot.
    Anchor(Anchor),
}

/// A place on a grid axis: a 1-based line (or automatic) and a span of tracks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// The first line, or the next free one.
    pub line: Option<i16>,
    /// How many tracks it covers (at least one).
    pub span: u16,
}

impl Place {
    /// The next free cell.
    pub const AUTO: Self = Self {
        line: None,
        span: 1,
    };

    /// `span` tracks from `line` (1-based).
    #[must_use]
    pub const fn at(line: i16, span: u16) -> Self {
        Self {
            line: Some(line),
            span,
        }
    }
}

/// Everything layout reads from a node. Sizes are `Auto`, pixels, a fraction or a token.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutStyle {
    /// What the node lays its children out as.
    pub container: Container,
    /// In the flow or out of it.
    pub position: Position,
    /// Preferred width.
    pub width: Len,
    /// Preferred height.
    pub height: Len,
    /// Smallest width.
    pub min_width: Len,
    /// Smallest height.
    pub min_height: Len,
    /// Largest width.
    pub max_width: Len,
    /// Largest height.
    pub max_height: Len,
    /// Share of free main-axis room this child takes.
    pub grow: f32,
    /// Share of overflow this child gives back.
    pub shrink: f32,
    /// Starting main-axis size before growing and shrinking.
    pub basis: Len,
    /// This child's own cross-axis alignment, overriding the container's.
    pub align_self: Option<Align>,
    /// Room outside the border.
    pub margin: Edges,
    /// Room inside the border.
    pub padding: Edges,
    /// Grid column of this child.
    pub column: Place,
    /// Grid row of this child.
    pub row: Place,
    /// The size comes from the measure hook (a leaf with content).
    pub measured: bool,
}

impl Default for LayoutStyle {
    fn default() -> Self {
        Self::column()
    }
}

impl LayoutStyle {
    fn base(container: Container) -> Self {
        Self {
            container,
            position: Position::Flow,
            width: Len::Auto,
            height: Len::Auto,
            min_width: Len::Auto,
            min_height: Len::Auto,
            max_width: Len::Auto,
            max_height: Len::Auto,
            grow: 0.0,
            shrink: 1.0,
            basis: Len::Auto,
            align_self: None,
            margin: Edges::ZERO,
            padding: Edges::ZERO,
            column: Place::AUTO,
            row: Place::AUTO,
            measured: false,
        }
    }

    fn stack(axis: Axis) -> Self {
        Self::base(Container::Stack(Stack {
            axis,
            wrap: false,
            gap: Len::ZERO,
            align: Align::Stretch,
            justify: Justify::Start,
        }))
    }

    /// A row of children.
    #[must_use]
    pub fn row() -> Self {
        Self::stack(Axis::Row)
    }

    /// A column of children.
    #[must_use]
    pub fn column() -> Self {
        Self::stack(Axis::Column)
    }

    /// A grid with these tracks.
    #[must_use]
    pub fn grid(columns: Vec<Track>, rows: Vec<Track>) -> Self {
        Self::base(Container::Grid(Grid {
            columns,
            rows,
            gap: Len::ZERO,
            align: Align::Stretch,
        }))
    }

    /// The default of a node kind: kinds that hold content are measured leaves.
    #[must_use]
    pub fn for_kind(kind: NodeKind) -> Self {
        let mut style = Self::column();
        style.measured = matches!(
            kind,
            NodeKind::Label
                | NodeKind::RichText
                | NodeKind::Image
                | NodeKind::Button
                | NodeKind::TextInput
        );
        style
    }

    /// The same style with this width and height.
    #[must_use]
    pub fn sized(mut self, width: Len, height: Len) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    /// The same style with this grow factor.
    #[must_use]
    pub fn grow(mut self, grow: f32) -> Self {
        self.grow = grow;
        self
    }

    /// Checks the style.
    ///
    /// # Errors
    /// `ATL-UI-0004` when a size or factor is negative or not a number, when a minimum exceeds
    /// the maximum, when padding or a gap is `auto`, or when a grid has no tracks or a zero span.
    pub fn validate(&self) -> Result<()> {
        let bad = |reason: &str| Err(err!(INVALID_CONSTRAINT, reason = reason));
        for (name, len) in [
            ("width", self.width),
            ("height", self.height),
            ("minimum width", self.min_width),
            ("minimum height", self.min_height),
            ("maximum width", self.max_width),
            ("maximum height", self.max_height),
            ("basis", self.basis),
        ] {
            if raw(len).is_some_and(|v| !v.is_finite() || v < 0.0) {
                return bad(&format!("the {name} is negative or not a number"));
            }
        }
        for factor in [self.grow, self.shrink] {
            if !factor.is_finite() || factor < 0.0 {
                return bad("a grow or shrink factor is negative or not a number");
            }
        }
        for (name, min, max) in [
            ("width", self.min_width, self.max_width),
            ("height", self.min_height, self.max_height),
        ] {
            if let (Some(lo), Some(hi)) = (raw(min), raw(max)) {
                if same_unit(min, max) && lo > hi {
                    return bad(&format!("the minimum {name} is larger than the maximum"));
                }
            }
        }
        let p = self.padding;
        if [p.start, p.end, p.top, p.bottom]
            .iter()
            .any(|e| *e == Len::Auto || raw(*e).is_some_and(|v| !v.is_finite() || v < 0.0))
        {
            return bad("the padding is auto, negative or not a number");
        }
        let m = self.margin;
        if [m.start, m.end, m.top, m.bottom]
            .iter()
            .any(|e| raw(*e).is_some_and(|v| !v.is_finite()))
        {
            return bad("a margin is not a number");
        }
        match &self.container {
            Container::Stack(s) => check_gap(s.gap)?,
            Container::Grid(g) => {
                check_gap(g.gap)?;
                let tracks = g.columns.iter().chain(&g.rows);
                for t in tracks {
                    if let Track::Px(v) | Track::Fr(v) = *t {
                        if !v.is_finite() || v < 0.0 {
                            return bad("a track size is negative or not a number");
                        }
                    }
                }
                if g.columns.is_empty() && g.rows.is_empty() {
                    return bad("a grid has no tracks");
                }
            }
        }
        if let Position::Anchor(anchor) = &self.position {
            anchor.validate()?;
        }
        if self.column.span == 0 || self.row.span == 0 {
            return bad("a grid span is zero");
        }
        Ok(())
    }
}

fn check_gap(gap: Len) -> Result<()> {
    if gap == Len::Auto || raw(gap).is_some_and(|v| !v.is_finite() || v < 0.0) {
        return Err(err!(
            INVALID_CONSTRAINT,
            reason = "the gap is auto, negative or not a number"
        ));
    }
    Ok(())
}

/// The number inside a length, whatever its unit; `None` for `Auto`.
fn raw(len: Len) -> Option<f32> {
    match len {
        Len::Auto => None,
        Len::Px(v) | Len::Pct(v) => Some(v),
        Len::Space(s) => Some(f32::from(s.px())),
    }
}

/// Two lengths in the same unit family, so their numbers can be compared.
fn same_unit(a: Len, b: Len) -> bool {
    matches!(
        (a, b),
        (Len::Px(_) | Len::Space(_), Len::Px(_) | Len::Space(_)) | (Len::Pct(_), Len::Pct(_))
    )
}
