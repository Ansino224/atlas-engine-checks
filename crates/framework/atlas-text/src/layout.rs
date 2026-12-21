//! The result of laying a text out: lines, glyph runs and the queries of the interface (hit
//! test, caret, selection, intrinsic widths). Parley builds and owns the layout; everything
//! this module returns is plain data of ours.

use std::ops::Range;

use parley::editing::{Cursor, Selection};
use parley::layout::{Affinity as PAffinity, Alignment, AlignmentOptions, PositionedLayoutItem};
use parley::Layout;

use crate::face::FontId;
use crate::style::{TextAlign, WrapMode};

/// A rectangle in layout pixels, y down.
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
    /// The centre point.
    pub fn centre(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

/// Which side of a character boundary a caret belongs to at a change of direction or a line
/// break.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Affinity {
    /// Attached to the character that follows in the logical text.
    #[default]
    Downstream,
    /// Attached to the character that precedes in the logical text.
    Upstream,
}

impl From<Affinity> for PAffinity {
    fn from(a: Affinity) -> Self {
        match a {
            Affinity::Downstream => Self::Downstream,
            Affinity::Upstream => Self::Upstream,
        }
    }
}

impl From<PAffinity> for Affinity {
    fn from(a: PAffinity) -> Self {
        match a {
            PAffinity::Downstream => Self::Downstream,
            PAffinity::Upstream => Self::Upstream,
        }
    }
}

/// The result of a hit test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Byte index of the caret position, on a character boundary.
    pub index: usize,
    /// The side of the boundary.
    pub affinity: Affinity,
}

/// One line.
#[derive(Clone, Debug, PartialEq)]
pub struct LineInfo {
    /// The bytes of the text on this line (trailing break included).
    pub range: Range<usize>,
    /// Top edge.
    pub top: f32,
    /// Baseline, measured from the top of the layout.
    pub baseline: f32,
    /// Height of the line box.
    pub height: f32,
    /// Width of the content without trailing whitespace that hangs past the end.
    pub width: f32,
    /// Offset of the line start from the left edge (alignment).
    pub x: f32,
}

/// One glyph placed in the layout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedGlyph {
    /// Glyph id in the font.
    pub id: u32,
    /// Origin x from the left edge of the layout.
    pub x: f32,
    /// Baseline y from the top of the layout.
    pub y: f32,
    /// Advance in pixels.
    pub advance: f32,
    /// The bytes of the text this glyph shows (a ligature covers all its characters).
    pub cluster: (usize, usize),
}

/// A run of glyphs of one font, direction and line.
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphRunInfo {
    /// The font.
    pub font: FontId,
    /// Size in pixels per em.
    pub size_px: f32,
    /// The line index.
    pub line: usize,
    /// Bidi embedding level as far as the layout reports it: 0 for left-to-right text in a
    /// left-to-right paragraph, 1 for right-to-left text, 2 for left-to-right text in a
    /// right-to-left paragraph (deeper nesting is not reported).
    pub level: u8,
    /// Right-to-left.
    pub rtl: bool,
    /// The bytes of the text of the run.
    pub text: Range<usize>,
    /// The glyphs of the run, in visual order (left to right on screen).
    pub glyphs: Range<usize>,
    /// Sum of the advances of the glyphs.
    pub advance: f32,
}

/// What the layout is made of, apart from the Parley layout.
#[derive(Clone, Debug)]
pub struct TextLayout {
    pub(crate) text: String,
    pub(crate) inner: Layout<[u8; 4]>,
    pub(crate) fonts: Vec<(u64, u32, FontId)>,
    pub(crate) align: TextAlign,
    pub(crate) wrap: WrapMode,
    pub(crate) fallback_height: f32,
    pub(crate) fallback_ascent: f32,
    lines: Vec<LineInfo>,
    runs: Vec<GlyphRunInfo>,
    glyphs: Vec<PlacedGlyph>,
    byte_glyph: Vec<u32>,
    width: f32,
    height: f32,
    min_content: f32,
    max_content: f32,
    base_rtl: bool,
}

const CARET_WIDTH: f32 = 1.0; // fixed: logical pixel width of a caret rectangle
const NO_GLYPH: u32 = u32::MAX; // fixed: marks a byte with no glyph in the byte index

impl TextLayout {
    pub(crate) fn new(
        text: &str,
        inner: Layout<[u8; 4]>,
        fonts: Vec<(u64, u32, FontId)>,
        align: TextAlign,
        wrap: WrapMode,
        metrics: (f32, f32),
    ) -> Self {
        Self {
            text: text.to_owned(),
            inner,
            fonts,
            align,
            wrap,
            fallback_height: metrics.0,
            fallback_ascent: metrics.1,
            lines: Vec::new(),
            runs: Vec::new(),
            glyphs: Vec::new(),
            byte_glyph: Vec::new(),
            width: 0.0,
            height: 0.0,
            min_content: 0.0,
            max_content: 0.0,
            base_rtl: false,
        }
    }

    /// Breaks the lines for `width` (`None`: no limit), aligns them and refreshes the data. The
    /// shaped runs are reused: only the line breaks change.
    pub(crate) fn break_for(&mut self, width: Option<f32>) {
        self.inner.break_all_lines(match self.wrap {
            WrapMode::None => None,
            _ => width,
        });
        let alignment = match self.align {
            TextAlign::Start => Alignment::Start,
            TextAlign::Center => Alignment::Center,
            TextAlign::End => Alignment::End,
            TextAlign::Justify => Alignment::Justify,
        };
        self.inner.align(alignment, AlignmentOptions::default());
        self.extract();
    }

    fn extract(&mut self) {
        self.lines.clear();
        self.runs.clear();
        self.glyphs.clear();
        self.base_rtl = self.inner.is_rtl();
        // Parley lays an empty text out as one space; the empty text has no glyph and no width.
        let empty = self.text.is_empty();
        for (li, line) in self.inner.lines().enumerate().filter(|_| !empty) {
            let m = *line.metrics();
            self.lines.push(LineInfo {
                range: line.text_range(),
                top: m.block_min_coord,
                baseline: m.baseline,
                height: m.block_max_coord - m.block_min_coord,
                width: (m.advance - m.hanging_advance).max(0.0),
                x: m.offset,
            });
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(gr) = item else {
                    continue;
                };
                let run = gr.run();
                let font = run.font();
                let id = self
                    .fonts
                    .iter()
                    .find(|f| f.0 == font.data.id() && f.1 == font.index)
                    .map_or(FontId(0), |f| f.2);
                let first = self.glyphs.len();
                let mut positioned = gr.positioned_glyphs();
                for cluster in run.visual_clusters() {
                    let r = cluster.text_range();
                    let mut any = false;
                    for _ in cluster.glyphs() {
                        if let Some(g) = positioned.next() {
                            self.glyphs.push(PlacedGlyph {
                                id: g.id,
                                x: g.x,
                                y: g.y,
                                advance: g.advance,
                                cluster: (r.start, r.end),
                            });
                            any = true;
                        }
                    }
                    if !any && self.glyphs.len() > first {
                        // A continuation of a ligature: the glyph of its start covers it too.
                        if let Some(last) = self.glyphs.last_mut() {
                            last.cluster = (last.cluster.0.min(r.start), last.cluster.1.max(r.end));
                        }
                    }
                }
                let advance = self.glyphs[first..].iter().map(|g| g.advance).sum();
                let level = match (run.is_rtl(), self.base_rtl) {
                    (true, _) => 1,
                    (false, true) => 2,
                    (false, false) => 0,
                };
                self.runs.push(GlyphRunInfo {
                    font: id,
                    size_px: run.font_size(),
                    line: li,
                    level,
                    rtl: run.is_rtl(),
                    text: run.text_range(),
                    glyphs: first..self.glyphs.len(),
                    advance,
                });
            }
        }
        if self.lines.is_empty() {
            // Empty text: one line with the metrics of the font.
            self.lines.push(LineInfo {
                range: 0..0,
                top: 0.0,
                baseline: self.fallback_ascent,
                height: self.fallback_height,
                width: 0.0,
                x: 0.0,
            });
        }
        self.height = self.lines.last().map_or(0.0, |l| l.top + l.height);
        self.width = self.lines.iter().map(|l| l.x + l.width).fold(0.0, f32::max);
        let w = self.inner.calculate_content_widths();
        self.max_content = if empty { 0.0 } else { w.max };
        self.min_content = match self.wrap {
            _ if empty => 0.0,
            WrapMode::None => w.max,
            WrapMode::Word => w.min,
            WrapMode::Anywhere => self.glyphs.iter().map(|g| g.advance).fold(0.0, f32::max),
        };
        self.byte_glyph = vec![NO_GLYPH; self.text.len() + 1];
        for (i, g) in self.glyphs.iter().enumerate() {
            for b in g.cluster.0..g.cluster.1.min(self.text.len()) {
                if self.byte_glyph[b] == NO_GLYPH || (i as u32) < self.byte_glyph[b] {
                    self.byte_glyph[b] = i as u32;
                }
            }
        }
    }

    /// The text this layout was made from.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Number of lines (at least one).
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// The lines, top to bottom.
    pub fn lines(&self) -> &[LineInfo] {
        &self.lines
    }

    /// The glyph runs, line by line, each line left to right on screen.
    pub fn runs(&self) -> &[GlyphRunInfo] {
        &self.runs
    }

    /// Every glyph, run by run.
    pub fn glyphs(&self) -> &[PlacedGlyph] {
        &self.glyphs
    }

    /// The glyphs of a run.
    pub fn run_glyphs(&self, run: &GlyphRunInfo) -> &[PlacedGlyph] {
        &self.glyphs[run.glyphs.clone()]
    }

    /// The width of the widest line.
    pub fn width(&self) -> f32 {
        self.width
    }

    /// The height of all lines.
    pub fn height(&self) -> f32 {
        self.height
    }

    /// The baseline of the first line.
    pub fn baseline(&self) -> f32 {
        self.lines.first().map_or(0.0, |l| l.baseline)
    }

    /// The width of the longest unbreakable piece (the smallest width that does not overflow).
    pub fn min_content_width(&self) -> f32 {
        self.min_content
    }

    /// The width of the text on as few lines as its hard breaks allow.
    pub fn max_content_width(&self) -> f32 {
        self.max_content
    }

    /// True when the paragraph direction is right to left.
    pub fn is_rtl(&self) -> bool {
        self.base_rtl
    }

    /// The height this text would have at `width`, re-breaking the lines without shaping again.
    pub fn height_for_width(&self, width: f32) -> f32 {
        let mut copy = self.clone();
        copy.break_for(Some(width));
        copy.height
    }

    /// Lays the lines out again for another width (no reshaping).
    pub fn relayout(&mut self, width: Option<f32>) {
        self.break_for(width);
    }

    fn snap(&self, index: usize) -> usize {
        let mut i = index.min(self.text.len());
        while !self.text.is_char_boundary(i) {
            i -= 1;
        }
        i
    }

    /// The caret position under a point.
    pub fn hit_test(&self, x: f32, y: f32) -> Hit {
        let c = Cursor::from_point(&self.inner, x, y);
        Hit {
            index: c.index(),
            affinity: c.affinity().into(),
        }
    }

    /// The caret rectangle at a byte index (snapped down to a character boundary).
    pub fn caret_rect(&self, index: usize, affinity: Affinity) -> Rect {
        let c = Cursor::from_byte_index(&self.inner, self.snap(index), affinity.into());
        let b = c.geometry(&self.inner, CARET_WIDTH);
        let r = Rect {
            x: b.x0 as f32,
            y: b.y0 as f32,
            w: (b.x1 - b.x0) as f32,
            h: (b.y1 - b.y0) as f32,
        };
        if self.glyphs.is_empty() && self.text.is_empty() {
            return Rect {
                x: self.lines.first().map_or(0.0, |l| l.x),
                y: 0.0,
                w: CARET_WIDTH,
                h: self.fallback_height,
            };
        }
        r
    }

    /// The rectangles that cover a byte range, one or more per line.
    pub fn selection_rects(&self, range: Range<usize>) -> Vec<Rect> {
        let a = Cursor::from_byte_index(&self.inner, self.snap(range.start), PAffinity::Downstream);
        let b = Cursor::from_byte_index(&self.inner, self.snap(range.end), PAffinity::Upstream);
        Selection::new(a, b)
            .geometry(&self.inner)
            .into_iter()
            .map(|(r, _)| Rect {
                x: r.x0 as f32,
                y: r.y0 as f32,
                w: (r.x1 - r.x0) as f32,
                h: (r.y1 - r.y0) as f32,
            })
            .collect()
    }

    /// The index in [`TextLayout::glyphs`] of the first glyph that shows the byte.
    pub fn byte_to_glyph(&self, byte: usize) -> Option<usize> {
        match self.byte_glyph.get(byte) {
            Some(&g) if g != NO_GLYPH => Some(g as usize),
            _ => None,
        }
    }

    /// The bytes of the text that a glyph shows.
    pub fn glyph_to_bytes(&self, glyph: usize) -> Option<Range<usize>> {
        self.glyphs.get(glyph).map(|g| g.cluster.0..g.cluster.1)
    }
}
