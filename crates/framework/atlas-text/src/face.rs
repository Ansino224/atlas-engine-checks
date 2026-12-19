//! A font face: metrics, character map, advances and outlines behind the [`FontFace`] trait,
//! implemented over `skrifa`.

use atlas_core::{err, AtlasError, Result};
use parley::fontique::Blob;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::{FileRef, FontRef};
use skrifa::string::StringId;
use skrifa::{GlyphId, MetadataProvider};

use crate::errors::FONT_PARSE_FAILED;
use crate::manifest::{source_hash, ManifestEntry};

/// The id of a face in a [`FontSystem`](crate::FontSystem): the order of registration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FontId(pub u32);

/// Vertical metrics in font units. `descent` is negative (below the baseline).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceMetrics {
    /// Font units per em.
    pub units_per_em: u16,
    /// Distance from the baseline to the top of a line.
    pub ascent: f32,
    /// Distance from the baseline to the bottom of a line, negative.
    pub descent: f32,
    /// Extra space between lines.
    pub line_gap: f32,
    /// Number of glyphs, glyph 0 included.
    pub glyph_count: u16,
}

impl FaceMetrics {
    /// The factor from font units to pixels at `size_px` per em.
    pub fn scale(&self, size_px: f32) -> f32 {
        size_px / f32::from(self.units_per_em.max(1))
    }
}

/// Receives the path of a glyph outline, in font units, y up.
pub trait PathSink {
    /// Starts a contour.
    fn move_to(&mut self, x: f32, y: f32);
    /// A straight segment.
    fn line_to(&mut self, x: f32, y: f32);
    /// A quadratic curve with one control point.
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32);
    /// A cubic curve with two control points.
    fn curve_to(&mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32);
    /// Closes the contour.
    fn close(&mut self);
}

/// What a font gives the layout and the rasteriser.
pub trait FontFace: Send + Sync {
    /// The id in the font system.
    fn id(&self) -> FontId;
    /// The manifest entry that describes this face (family, style, hash and licence).
    fn info(&self) -> &ManifestEntry;
    /// Vertical metrics.
    fn metrics(&self) -> FaceMetrics;
    /// The glyph of a character, `None` when the font has none (glyph 0 is not returned).
    fn glyph_for_char(&self, c: char) -> Option<u32>;
    /// The horizontal advance of a glyph in font units.
    fn advance(&self, glyph: u32) -> Option<f32>;
    /// Draws the outline of a glyph; `false` when the glyph has no outline (a space) or does
    /// not exist.
    fn outline(&self, glyph: u32, sink: &mut dyn PathSink) -> bool;
}

/// A face read with `skrifa` from bytes the app owns.
#[derive(Clone)]
pub struct SkrifaFace {
    id: FontId,
    data: Blob<u8>,
    index: u32,
    info: ManifestEntry,
    metrics: FaceMetrics,
}

struct Adapter<'a>(&'a mut dyn PathSink);

impl OutlinePen for Adapter<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.quad_to(cx0, cy0, x, y);
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.curve_to(cx0, cy0, cx1, cy1, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

fn parse_failed(reason: &str) -> AtlasError {
    err!(FONT_PARSE_FAILED, reason = reason)
}

impl SkrifaFace {
    /// All the faces in `data` (one for a font file, several for a collection); ids start at
    /// `first_id`.
    pub fn open_all(data: &Blob<u8>, first_id: u32) -> Result<Vec<Self>> {
        let bytes: &[u8] = data.as_ref();
        let file = FileRef::new(bytes).map_err(|_| parse_failed("not a font file"))?;
        let count = match file {
            FileRef::Font(_) => 1,
            FileRef::Collection(c) => c.len(),
        };
        let mut out = Vec::new();
        for i in 0..count {
            out.push(Self::open(data.clone(), i, FontId(first_id + i))?);
        }
        Ok(out)
    }

    pub(crate) fn open(data: Blob<u8>, index: u32, id: FontId) -> Result<Self> {
        let bytes: &[u8] = data.as_ref();
        let font = FontRef::from_index(bytes, index).map_err(|_| parse_failed("font header"))?;
        let m = font.metrics(Size::unscaled(), LocationRef::default());
        if m.units_per_em == 0 || m.glyph_count == 0 {
            return Err(parse_failed("table head or maxp"));
        }
        let family = font
            .localized_strings(StringId::FAMILY_NAME)
            .english_or_first()
            .map(|s| s.chars().collect::<String>())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| parse_failed("table name: no family"))?;
        let a = font.attributes();
        let info = ManifestEntry {
            family,
            weight: a.weight.value().round().clamp(1.0, 1000.0) as u16,
            stretch: (a.stretch.ratio() * 100.0).round().clamp(1.0, 1000.0) as u16,
            italic: !matches!(a.style, skrifa::attribute::Style::Normal),
            licence: String::new(),
            source_hash: source_hash(bytes),
        };
        let metrics = FaceMetrics {
            units_per_em: m.units_per_em,
            ascent: m.ascent,
            descent: m.descent,
            line_gap: m.leading,
            glyph_count: m.glyph_count,
        };
        Ok(Self {
            id,
            data,
            index,
            info,
            metrics,
        })
    }

    /// The bytes of the file (shared).
    pub fn data(&self) -> &Blob<u8> {
        &self.data
    }

    /// The index inside the file (0 unless it is a collection).
    pub fn index(&self) -> u32 {
        self.index
    }

    fn font(&self) -> Option<FontRef<'_>> {
        FontRef::from_index(self.data.as_ref(), self.index).ok()
    }

    /// Sets the manifest licence.
    pub fn set_licence(&mut self, licence: &str) {
        licence.clone_into(&mut self.info.licence);
    }
}

impl FontFace for SkrifaFace {
    fn id(&self) -> FontId {
        self.id
    }
    fn info(&self) -> &ManifestEntry {
        &self.info
    }
    fn metrics(&self) -> FaceMetrics {
        self.metrics
    }
    fn glyph_for_char(&self, c: char) -> Option<u32> {
        let g = self.font()?.charmap().map(c)?.to_u32();
        (g != 0).then_some(g)
    }
    fn advance(&self, glyph: u32) -> Option<f32> {
        self.font()?
            .glyph_metrics(Size::unscaled(), LocationRef::default())
            .advance_width(GlyphId::new(glyph))
    }
    fn outline(&self, glyph: u32, sink: &mut dyn PathSink) -> bool {
        let Some(font) = self.font() else {
            return false;
        };
        let Some(outline) = font.outline_glyphs().get(GlyphId::new(glyph)) else {
            return false;
        };
        let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
        outline.draw(settings, &mut Adapter(sink)).is_ok()
    }
}
