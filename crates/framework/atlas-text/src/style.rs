//! The style of a text and the options of its layout.

use atlas_core::{err, Result};

use crate::errors::INVALID_TEXT_INPUT;
use crate::system::FontQuery;

/// Where lines may break.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WrapMode {
    /// Never: the text is as wide as its longest hard line.
    None,
    /// At the break opportunities of UAX 14 (spaces, hyphens, between Han characters).
    #[default]
    Word,
    /// At the break opportunities, and inside a word that does not fit.
    Anywhere,
}

/// Where a line sits in the layout width.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextAlign {
    /// At the start of the paragraph direction (left for LTR).
    #[default]
    Start,
    /// Centred.
    Center,
    /// At the end of the paragraph direction.
    End,
    /// Spread to the width; the last line of a paragraph stays at the start.
    Justify,
}

/// The paragraph direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    /// From the first strong character (UAX 9).
    #[default]
    Auto,
    /// Left to right.
    Ltr,
    /// Right to left.
    Rtl,
}

/// The height of a line.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LineHeight {
    /// Ascent plus descent plus line gap of the font.
    #[default]
    Normal,
    /// A multiple of the font size.
    Factor(f32),
    /// Pixels.
    Px(f32),
}

/// How a text looks and wraps.
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    /// Family names in order of preference.
    pub families: Vec<String>,
    /// Size in pixels per em.
    pub size_px: f32,
    /// Weight, 400 regular, 700 bold.
    pub weight: u16,
    /// Italic.
    pub italic: bool,
    /// Extra space after every glyph, in pixels.
    pub letter_spacing: f32,
    /// The line height.
    pub line_height: LineHeight,
    /// Wrapping.
    pub wrap: WrapMode,
    /// Alignment inside the layout width.
    pub align: TextAlign,
    /// Paragraph direction.
    pub direction: Direction,
    /// BCP 47 language tag, for language-specific glyph forms; `None` for none.
    pub language: Option<String>,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            families: Vec::new(),
            size_px: 16.0, // fixed: the usual body size
            weight: 400,
            italic: false,
            letter_spacing: 0.0,
            line_height: LineHeight::Normal,
            wrap: WrapMode::Word,
            align: TextAlign::Start,
            direction: Direction::Auto,
            language: None,
        }
    }
}

impl TextStyle {
    /// A style for the given families and size, the rest default.
    pub fn new(families: &[&str], size_px: f32) -> Self {
        Self {
            families: families.iter().map(|f| (*f).to_owned()).collect(),
            size_px,
            ..Self::default()
        }
    }

    /// The font query this style implies.
    pub fn font_query(&self) -> FontQuery {
        FontQuery {
            families: self.families.clone(),
            weight: self.weight,
            stretch: 100,
            italic: self.italic,
        }
    }

    /// Checks the style at the boundary.
    pub fn validate(&self) -> Result<()> {
        let bad = |reason: &str| Err(err!(INVALID_TEXT_INPUT, reason = reason));
        if !(self.size_px.is_finite() && self.size_px > 0.0) {
            return bad("the font size must be finite and above zero");
        }
        if !self.letter_spacing.is_finite() {
            return bad("the letter spacing must be finite");
        }
        match self.line_height {
            LineHeight::Factor(v) | LineHeight::Px(v) if !(v.is_finite() && v > 0.0) => {
                return bad("the line height must be finite and above zero");
            }
            _ => {}
        }
        if let Some(tag) = &self.language {
            let ok = !tag.is_empty()
                && tag.len() <= 35 // fixed: the longest BCP 47 tag of practice
                && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
            if !ok {
                return bad(
                    "the language tag has characters other than letters, digits and hyphens",
                );
            }
        }
        Ok(())
    }
}
