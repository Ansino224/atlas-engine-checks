//! Status rings: the small round glyph in front of a task, an import or an asset.
//!
//! Each status has its own shape and its own colour, so colour is never the only signal. Only
//! four statuses carry colour (running is the accent, done is success, warning and failed are
//! the two semantic colours); idle and queued stay neutral, which keeps a long list quiet.

use crate::color::Rgba;
use crate::theme::{ColorRole, Theme};

/// The state of a unit of background or list work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Status {
    /// Not started and not scheduled.
    Idle,
    /// Waiting for a worker.
    Queued,
    /// In progress.
    Running,
    /// Finished correctly.
    Done,
    /// Finished with something to read.
    Warning,
    /// Stopped with an error.
    Failed,
}

/// The shape of a status glyph, drawn on the 16 px grid with `currentColor`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StatusGlyph {
    /// A dashed ring: nothing yet.
    DashedRing,
    /// A plain ring: waiting.
    Ring,
    /// A ring with its right half filled: working.
    HalfRing,
    /// A ring with a check mark: done.
    CheckRing,
    /// A ring with an exclamation mark: read this.
    BangRing,
    /// A ring with a cross: failed.
    CrossRing,
}

const RING: &str = "<circle cx=\"8\" cy=\"8\" r=\"5.25\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\"/>";

impl StatusGlyph {
    /// The SVG elements of the glyph in a 16 by 16 box, stroked and filled with
    /// `currentColor`. The caller supplies the `svg` element and the colour.
    #[must_use]
    pub const fn svg(self) -> &'static str {
        match self {
            Self::DashedRing => "<circle cx=\"8\" cy=\"8\" r=\"5.25\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-dasharray=\"2 2.1\"/>",
            Self::Ring => RING,
            Self::HalfRing => "<circle cx=\"8\" cy=\"8\" r=\"5.25\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\"/><path d=\"M8 4.5A3.5 3.5 0 0 1 8 11.5Z\" fill=\"currentColor\"/>",
            Self::CheckRing => "<circle cx=\"8\" cy=\"8\" r=\"5.25\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\"/><path d=\"M5.6 8.2L7.3 9.9L10.5 6.3\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
            Self::BangRing => "<circle cx=\"8\" cy=\"8\" r=\"5.25\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\"/><path d=\"M8 5.4V8.4M8 10.5H8.01\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\"/>",
            Self::CrossRing => "<circle cx=\"8\" cy=\"8\" r=\"5.25\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\"/><path d=\"M6 6L10 10M10 6L6 10\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\"/>",
        }
    }
}

impl Status {
    /// Every status in the order a task moves through them.
    pub const ALL: [Self; 6] = [
        Self::Idle,
        Self::Queued,
        Self::Running,
        Self::Done,
        Self::Warning,
        Self::Failed,
    ];

    /// Stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Done => "done",
            Self::Warning => "warning",
            Self::Failed => "failed",
        }
    }

    /// The status with this name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    /// The glyph of this status.
    #[must_use]
    pub const fn glyph(self) -> StatusGlyph {
        match self {
            Self::Idle => StatusGlyph::DashedRing,
            Self::Queued => StatusGlyph::Ring,
            Self::Running => StatusGlyph::HalfRing,
            Self::Done => StatusGlyph::CheckRing,
            Self::Warning => StatusGlyph::BangRing,
            Self::Failed => StatusGlyph::CrossRing,
        }
    }

    /// The colour role of the glyph.
    #[must_use]
    pub const fn color_role(self) -> ColorRole {
        match self {
            Self::Idle => ColorRole::TextTertiary,
            Self::Queued => ColorRole::TextMuted,
            Self::Running => ColorRole::Accent,
            Self::Done => ColorRole::Success,
            Self::Warning => ColorRole::Warning,
            Self::Failed => ColorRole::Danger,
        }
    }

    /// The colour of the glyph in a theme.
    #[must_use]
    pub const fn color(self, theme: &Theme) -> Rgba {
        theme.color(self.color_role())
    }
}
