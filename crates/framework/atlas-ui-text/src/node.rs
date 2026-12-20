//! The text part of a node's resolved style: what the bridge needs to lay the node's text out.

use atlas_text::{LineHeight, TextStyle};
use atlas_ui_style::component::StyleValues;
use atlas_ui_style::tokens::FontFamily;

/// Size, line height, weight, family and letter spacing of a node, from its resolved style
/// tokens. Small and ordered, so the bridge interns one text style per distinct value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeText {
    /// Font size in logical pixels.
    pub size: u8,
    /// Line height in logical pixels, 0 for the font's own.
    pub line_height: u8,
    /// Weight (400 regular).
    pub weight: u16,
    /// The monospace family instead of the interface one.
    pub mono: bool,
    /// Letter spacing in thousandths of an em.
    pub letter_spacing_milli: i8,
}

impl NodeText {
    /// The text values of a resolved style.
    #[must_use]
    pub fn of(v: &StyleValues) -> Self {
        Self {
            size: v.font_size,
            line_height: v.line_height,
            weight: v.font_weight,
            mono: v.font_family == FontFamily::Mono,
            letter_spacing_milli: v.letter_spacing_milli,
        }
    }

    /// The text style: `base` (its families, wrap, alignment, direction, language) with these
    /// values; a monospace node tries `mono` families first. A size of 0 keeps the base size.
    #[must_use]
    pub fn style(self, base: &TextStyle, mono: &[String]) -> TextStyle {
        let mut s = base.clone();
        if self.size > 0 {
            s.size_px = f32::from(self.size);
        }
        s.weight = self.weight;
        s.letter_spacing = f32::from(self.letter_spacing_milli) * s.size_px / 1000.0;
        if self.line_height > 0 {
            s.line_height = LineHeight::Px(f32::from(self.line_height));
        }
        if self.mono && !mono.is_empty() {
            s.families = mono.iter().chain(&base.families).cloned().collect();
        }
        s
    }
}
