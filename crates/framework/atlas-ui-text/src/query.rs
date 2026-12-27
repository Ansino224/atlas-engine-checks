//! What a text field asks of the bridge about one line of text in the style of its node: the
//! caret position under a point, the caret rectangle, the selection rectangles and the
//! boundaries of the editing model. Coordinates are logical pixels from the top-left of the
//! line box, unscaled. The last layout is kept, so the queries of one frame on one text shape
//! it once.

use std::ops::Range;

use atlas_text::{
    source_hash, Affinity, Hit, Rect, Segmenter, Segments, TextLayout, TextLayoutEngine,
};

use crate::{NodeText, TextBridge};

/// The layout the queries of a field share: (text hash, style id, text, layout).
pub(crate) type LastLayout = Option<(u64, u32, String, TextLayout)>;

impl TextBridge {
    /// Calls `f` with the one-line layout of `text` in the style of a node; `None` when it
    /// cannot be laid out (no font).
    fn with_line<R>(&self, text: &str, t: NodeText, f: impl FnOnce(&TextLayout) -> R) -> Option<R> {
        let mut g = self.lock();
        let id = g.node_style_id(t);
        let hash = source_hash(text.as_bytes());
        let fresh = matches!(&g.last_layout, Some((hh, sid, tx, _)) if *hh == hash && *sid == id && tx == text);
        if !fresh {
            let inner = &mut *g;
            let style = inner.styles.get(id as usize)?.clone();
            let layout = inner
                .engine
                .layout(&mut inner.fonts, text, &style, None)
                .ok()?;
            inner.last_layout = Some((hash, id, text.to_owned(), layout));
        }
        g.last_layout.as_ref().map(|(_, _, _, l)| f(l))
    }

    /// The caret position under the point `(x, y)` of the line of `text`.
    pub fn hit_index(&self, text: &str, t: NodeText, x: f32, y: f32) -> Hit {
        self.with_line(text, t, |l| l.hit_test(x, y))
            .unwrap_or(Hit {
                index: 0,
                affinity: Affinity::Downstream,
            })
    }

    /// The caret rectangle at a byte index of `text`.
    pub fn caret_rect(&self, text: &str, t: NodeText, index: usize, affinity: Affinity) -> Rect {
        self.with_line(text, t, |l| l.caret_rect(index, affinity))
            .unwrap_or_default()
    }

    /// The rectangles that cover a byte range of `text` (none for an empty range).
    pub fn selection_rects(&self, text: &str, t: NodeText, range: Range<usize>) -> Vec<Rect> {
        if range.is_empty() {
            return Vec::new();
        }
        self.with_line(text, t, |l| l.selection_rects(range))
            .unwrap_or_default()
    }

    /// The grapheme and word boundaries and the visual order of `text`.
    pub fn segments(&self, text: &str, t: NodeText) -> Segments {
        self.with_line(text, t, Segments::from_layout)
            .unwrap_or_else(|| Segments::by_char(text))
    }

    /// The width of the line of `text`.
    pub fn line_width(&self, text: &str, t: NodeText) -> f32 {
        self.with_line(text, t, TextLayout::width).unwrap_or(0.0)
    }

    /// The segmenter of the editing model for text in the style of a node.
    #[must_use]
    pub fn segmenter(&self, t: NodeText) -> NodeSegmenter<'_> {
        NodeSegmenter { bridge: self, t }
    }
}

/// The [`Segmenter`] of a node's text over a bridge.
#[derive(Debug)]
pub struct NodeSegmenter<'a> {
    bridge: &'a TextBridge,
    t: NodeText,
}

impl Segmenter for NodeSegmenter<'_> {
    fn segments(&mut self, text: &str) -> Segments {
        self.bridge.segments(text, self.t)
    }
}
