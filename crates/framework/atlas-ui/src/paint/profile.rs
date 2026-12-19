//! Where the time of a software paint goes: one row per kind of work.
//!
//! Off by default (no clock is read). [`crate::paint::SoftPainter::set_profiling`] turns it on;
//! the pixels never depend on it.

use std::time::Duration;

/// The kinds of work a software paint is split into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Clearing the damage rectangles.
    Clear,
    /// Solid rectangles with zero radii and an opaque colour.
    OpaqueFill,
    /// Solid rectangles with zero radii and a translucent colour.
    BlendedFill,
    /// Rounded rectangles, gradients and borders.
    Shape,
    /// Shadows.
    Shadow,
    /// Asking the glyph source for the coverage of a run (layout, rasterise, compose).
    GlyphSource,
    /// Blending the coverage of a run into the target.
    GlyphBlit,
    /// Images.
    Image,
    /// Lines and polylines.
    Line,
    /// Allocating and compositing opacity groups.
    Layer,
    /// The rest: walking the list, the clip stack, commands that miss the damage.
    Replay,
}

/// Number of phases.
pub const PHASES: usize = 11; // fixed: the variants of `Phase`

impl Phase {
    /// Every phase, in table order.
    pub const ALL: [Self; PHASES] = [
        Self::Clear,
        Self::OpaqueFill,
        Self::BlendedFill,
        Self::Shape,
        Self::Shadow,
        Self::GlyphSource,
        Self::GlyphBlit,
        Self::Image,
        Self::Line,
        Self::Layer,
        Self::Replay,
    ]; // fixed: the variants of `Phase`

    /// A short name for a table.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::OpaqueFill => "opaque fill",
            Self::BlendedFill => "blended fill",
            Self::Shape => "border and rounded",
            Self::Shadow => "shadow",
            Self::GlyphSource => "glyph source",
            Self::GlyphBlit => "glyph blit",
            Self::Image => "image",
            Self::Line => "line",
            Self::Layer => "opacity layer",
            Self::Replay => "replay overhead",
        }
    }
}

/// Time, calls and pixel writes of each phase of the paints since the last reset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaintProfile {
    /// Nanoseconds per phase, indexed like [`Phase::ALL`].
    pub ns: [u64; PHASES],
    /// Calls per phase (commands that reached the phase; damage rectangles for the clear).
    pub calls: [u64; PHASES],
    /// Pixel writes per phase.
    pub pixels: [u64; PHASES],
}

impl PaintProfile {
    /// Adds one piece of work.
    pub fn add(&mut self, phase: Phase, time: Duration, pixels: u64) {
        let i = phase as usize;
        self.ns[i] = self.ns[i].saturating_add(u64::try_from(time.as_nanos()).unwrap_or(u64::MAX));
        self.calls[i] += 1;
        self.pixels[i] += pixels;
    }

    /// Moves time from one phase to another (the part of a call that belongs elsewhere).
    pub fn shift(&mut self, from: Phase, to: Phase, time: Duration) {
        let ns = u64::try_from(time.as_nanos()).unwrap_or(u64::MAX);
        self.ns[from as usize] = self.ns[from as usize].saturating_sub(ns);
        self.ns[to as usize] = self.ns[to as usize].saturating_add(ns);
        self.calls[to as usize] += 1;
    }

    /// Sets the replay row to what the whole paint took minus every other row.
    pub fn close(&mut self, whole: Duration) {
        let rest: u64 = Phase::ALL
            .iter()
            .filter(|p| **p != Phase::Replay)
            .map(|p| self.ns[*p as usize])
            .sum();
        let whole = u64::try_from(whole.as_nanos()).unwrap_or(u64::MAX);
        self.ns[Phase::Replay as usize] += whole.saturating_sub(rest);
    }

    /// The sum of every row in nanoseconds.
    #[must_use]
    pub fn total_ns(&self) -> u64 {
        self.ns.iter().sum()
    }
}
