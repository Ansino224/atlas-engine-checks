//! The layout engine seam: [`TextLayoutEngine`] and its Parley implementation.

use std::borrow::Cow;

use atlas_core::{err, Result};
use parley::style::{FontFamily, FontFamilyName, FontStyle, FontWeight, FontWidth, Language};
use parley::style::{
    LineHeight as PLineHeight, OverflowWrap, StyleProperty, TextWrapMode, WordBreak,
};
use parley::{BaseDirection, LayoutContext, PositionedLayoutItem};

use crate::errors::INVALID_TEXT_INPUT;
use crate::face::FontFace;
use crate::layout::TextLayout;
use crate::style::{Direction, LineHeight, TextStyle, WrapMode};
use crate::system::FontSystem;

/// Lays a text out. The one implementation is [`ParleyEngine`]; a second one (cosmic-text) can
/// implement the same trait.
pub trait TextLayoutEngine {
    /// Shapes and breaks `text` in `style` for `width` pixels (`None`: unlimited). Fails only
    /// on invalid input (see [`TextStyle::validate`]) or a font system with no font.
    fn layout(
        &mut self,
        fonts: &mut FontSystem,
        text: &str,
        style: &TextStyle,
        width: Option<f32>,
    ) -> Result<TextLayout>;
}

/// Parley behind [`TextLayoutEngine`]. It holds only scratch buffers: results do not depend on
/// earlier calls, on threads or on the machine.
#[derive(Default)]
pub struct ParleyEngine {
    context: LayoutContext<[u8; 4]>,
}

impl ParleyEngine {
    /// A new engine.
    pub fn new() -> Self {
        Self::default()
    }
}

impl TextLayoutEngine for ParleyEngine {
    fn layout(
        &mut self,
        fonts: &mut FontSystem,
        text: &str,
        style: &TextStyle,
        width: Option<f32>,
    ) -> Result<TextLayout> {
        style.validate()?;
        if let Some(w) = width {
            if !(w.is_finite() && w >= 0.0) {
                return Err(err!(
                    INVALID_TEXT_INPUT,
                    reason = "the layout width must be finite and zero or more"
                ));
            }
        }
        let Some(primary) = fonts.resolve_face(&style.font_query()) else {
            return Err(err!(
                INVALID_TEXT_INPUT,
                reason = "the font system holds no font"
            ));
        };
        let names: Vec<String> = style
            .families
            .iter()
            .chain(fonts.default_families())
            .cloned()
            .collect();
        let family = FontFamily::List(Cow::Owned(
            names
                .iter()
                .map(|n| FontFamilyName::named(n.as_str()))
                .map(FontFamilyName::into_owned)
                .collect(),
        ));
        let metrics = fonts.face(primary).map(FontFace::metrics);

        let mut b = self
            .context
            .ranged_builder(&mut fonts.context, text, 1.0, false);
        b.push_default(StyleProperty::FontFamily(family));
        b.push_default(StyleProperty::FontSize(style.size_px));
        b.push_default(StyleProperty::FontWeight(FontWeight::new(f32::from(
            style.weight,
        ))));
        b.push_default(StyleProperty::FontWidth(FontWidth::NORMAL));
        b.push_default(StyleProperty::FontStyle(if style.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        }));
        b.push_default(StyleProperty::LetterSpacing(style.letter_spacing));
        b.push_default(StyleProperty::LineHeight(match style.line_height {
            LineHeight::Normal => PLineHeight::MetricsRelative(1.0),
            LineHeight::Factor(f) => PLineHeight::FontSizeRelative(f),
            LineHeight::Px(p) => PLineHeight::Absolute(p),
        }));
        match style.wrap {
            WrapMode::None => b.push_default(StyleProperty::TextWrapMode(TextWrapMode::NoWrap)),
            WrapMode::Word => {}
            WrapMode::Anywhere => {
                b.push_default(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
                b.push_default(StyleProperty::WordBreak(WordBreak::BreakAll));
            }
        }
        if let Some(tag) = &style.language {
            if let Ok(lang) = Language::parse(tag) {
                b.push_default(StyleProperty::Locale(Some(lang)));
            }
        }
        b.set_base_direction(match style.direction {
            Direction::Auto => BaseDirection::Auto,
            Direction::Ltr => BaseDirection::Ltr,
            Direction::Rtl => BaseDirection::Rtl,
        });
        let mut layout = b.build(text);
        if fonts.has_system_fonts() {
            adopt_run_faces(fonts, &mut layout);
        }
        let known = known_faces(fonts);

        let (height, ascent) = metrics.map_or((0.0, 0.0), |m| {
            let s = m.scale(style.size_px);
            let h = match style.line_height {
                LineHeight::Normal => (m.ascent - m.descent + m.line_gap) * s,
                LineHeight::Factor(f) => f * style.size_px,
                LineHeight::Px(p) => p,
            };
            // The baseline sits at the ascent plus half of the leading (the line height minus
            // the height of the font itself), as in a laid out line.
            (h, m.ascent * s + (h - (m.ascent - m.descent) * s) / 2.0)
        });
        let mut out = TextLayout::new(
            text,
            layout,
            known,
            style.align,
            style.wrap,
            (height, ascent),
        );
        out.break_for(width);
        Ok(out)
    }
}

/// Adopts the installed faces the shaper picked for scripts the first face lacks, so every run
/// names a face of the system.
fn adopt_run_faces(fonts: &mut FontSystem, layout: &mut parley::Layout<[u8; 4]>) {
    layout.break_all_lines(None);
    let mut used = Vec::new();
    for line in layout.lines() {
        for item in line.items() {
            if let PositionedLayoutItem::GlyphRun(g) = item {
                let f = g.run().font();
                used.push((f.data.clone(), f.index));
            }
        }
    }
    for (data, index) in used {
        fonts.adopt(&data, index);
    }
}

/// (file id, index in the file, face id) of every face, for mapping runs to faces.
fn known_faces(fonts: &FontSystem) -> Vec<(u64, u32, crate::face::FontId)> {
    fonts
        .ids()
        .filter_map(|id| {
            fonts
                .skrifa_face(id)
                .map(|f| (f.data().id(), f.index(), id))
        })
        .collect()
}
