//! Where a caret may stand in a text: grapheme cluster boundaries, word boundaries and the
//! visual order of the clusters, as plain data read from a [`TextLayout`]. The boundaries are
//! the ones Parley computed with ICU4X (UAX 29): nothing here classifies a character.

use crate::engine::{ParleyEngine, TextLayoutEngine};
use crate::layout::{Affinity, TextLayout};
use crate::style::{TextStyle, WrapMode};
use crate::system::FontSystem;
use parley::layout::PositionedLayoutItem;

/// A caret position: a byte index on a grapheme boundary and the side it belongs to where two
/// directions meet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caret {
    /// Byte index in the text.
    pub index: usize,
    /// The side of the boundary.
    pub affinity: Affinity,
}

impl Caret {
    /// A caret at `index` attached to the character that follows.
    #[must_use]
    pub const fn at(index: usize) -> Self {
        Self {
            index,
            affinity: Affinity::Downstream,
        }
    }
}

/// One grapheme cluster in visual order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cluster {
    start: usize,
    end: usize,
    rtl: bool,
}

/// The boundaries of one text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Segments {
    len: usize,
    /// Grapheme boundaries, ascending, from 0 to the length of the text.
    bounds: Vec<usize>,
    /// Word boundaries (UAX 29), ascending, from 0 to the length of the text.
    words: Vec<usize>,
    /// The word boundaries that start something that is not white space.
    starts: Vec<usize>,
    /// The clusters left to right on screen, line after line.
    visual: Vec<Cluster>,
    /// For the cluster number `n` in the text, its place in `visual`.
    place: Vec<u32>,
    rtl: bool,
}

impl Segments {
    /// The boundaries of the text of a layout.
    #[must_use]
    pub fn from_layout(layout: &TextLayout) -> Self {
        let text = layout.text();
        let len = text.len();
        let mut s = Self {
            len,
            bounds: vec![0, len],
            words: vec![0, len],
            rtl: layout.is_rtl(),
            ..Self::default()
        };
        if text.is_empty() {
            s.bounds.dedup();
            s.words.dedup();
            return s;
        }
        for line in layout.inner.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(gr) = item else {
                    continue;
                };
                for c in gr.run().visual_clusters() {
                    let r = c.text_range();
                    let ok = r.start < r.end
                        && r.end <= len
                        && text.is_char_boundary(r.start)
                        && text.is_char_boundary(r.end);
                    if !ok {
                        continue;
                    }
                    s.bounds.extend([r.start, r.end]);
                    if c.is_word_boundary() {
                        s.words.push(r.start);
                        if !c.is_space_or_nbsp() {
                            s.starts.push(r.start);
                        }
                    }
                    s.visual.push(Cluster {
                        start: r.start,
                        end: r.end,
                        rtl: c.is_rtl(),
                    });
                }
            }
        }
        s.finish(text);
        s
    }

    /// Boundaries at every character, left to right, with no word: what is left when no layout
    /// can be made (a font system with no font).
    #[must_use]
    pub fn by_char(text: &str) -> Self {
        let mut s = Self {
            len: text.len(),
            bounds: text.char_indices().map(|(i, _)| i).collect(),
            words: vec![0, text.len()],
            ..Self::default()
        };
        s.bounds.push(text.len());
        s.finish(text);
        s
    }

    fn finish(&mut self, text: &str) {
        for v in [&mut self.bounds, &mut self.words, &mut self.starts] {
            v.sort_unstable();
            v.dedup();
        }
        if !text.starts_with(char::is_whitespace)
            && !text.is_empty()
            && self.starts.first() != Some(&0)
        {
            self.starts.insert(0, 0);
        }
        // The visual clusters must be exactly the graphemes; if the layout skipped a piece
        // (it should not), fall back to the order of the text.
        let mut seen: Vec<(usize, usize)> = self.visual.iter().map(|c| (c.start, c.end)).collect();
        seen.sort_unstable();
        let exact = seen.len() + 1 == self.bounds.len()
            && seen
                .iter()
                .zip(self.bounds.windows(2))
                .all(|(c, w)| c.0 == w[0] && c.1 == w[1]);
        if !exact {
            self.visual = self
                .bounds
                .windows(2)
                .map(|w| Cluster {
                    start: w[0],
                    end: w[1],
                    rtl: false,
                })
                .collect();
        }
        self.place = vec![0; self.visual.len()];
        for (at, c) in self.visual.iter().enumerate() {
            if let Ok(n) = self.bounds.binary_search(&c.start) {
                if let Some(p) = self.place.get_mut(n) {
                    *p = u32::try_from(at).unwrap_or(u32::MAX);
                }
            }
        }
    }

    /// The length of the text in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// True for the empty text.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// How many grapheme clusters the text has.
    #[must_use]
    pub fn count(&self) -> usize {
        self.bounds.len().saturating_sub(1)
    }

    /// True when the paragraph direction is right to left.
    #[must_use]
    pub fn is_rtl(&self) -> bool {
        self.rtl
    }

    /// The grapheme boundaries, ascending, from 0 to the length of the text.
    #[must_use]
    pub fn boundaries(&self) -> &[usize] {
        &self.bounds
    }

    /// True when `index` is a grapheme boundary.
    #[must_use]
    pub fn is_boundary(&self, index: usize) -> bool {
        self.bounds.binary_search(&index).is_ok()
    }

    /// The number of the boundary at or before `index` (so also the count of clusters before it).
    #[must_use]
    pub fn ordinal(&self, index: usize) -> usize {
        self.bounds
            .partition_point(|b| *b <= index)
            .saturating_sub(1)
    }

    /// The nearest grapheme boundary at or before `index`; an index past the end gives the end.
    #[must_use]
    pub fn snap(&self, index: usize) -> usize {
        self.bounds.get(self.ordinal(index)).copied().unwrap_or(0)
    }

    /// The boundary after `index` (the end when there is none).
    #[must_use]
    pub fn next(&self, index: usize) -> usize {
        let at = self.bounds.partition_point(|b| *b <= index);
        self.bounds.get(at).copied().unwrap_or(self.len)
    }

    /// The boundary before `index` (0 when there is none).
    #[must_use]
    pub fn prev(&self, index: usize) -> usize {
        let at = self.bounds.partition_point(|b| *b < index);
        at.checked_sub(1)
            .and_then(|i| self.bounds.get(i))
            .copied()
            .unwrap_or(0)
    }

    /// The start of the next word after `index` (the end of the text when there is none).
    #[must_use]
    pub fn next_word(&self, index: usize) -> usize {
        let at = self.starts.partition_point(|b| *b <= index);
        self.starts.get(at).copied().unwrap_or(self.len)
    }

    /// The start of the word before `index` (0 when there is none).
    #[must_use]
    pub fn prev_word(&self, index: usize) -> usize {
        let at = self.starts.partition_point(|b| *b < index);
        at.checked_sub(1)
            .and_then(|i| self.starts.get(i))
            .copied()
            .unwrap_or(0)
    }

    /// The word segment that holds `index`: a word, a run of white space or a punctuation mark.
    /// The end of the text belongs to the last segment.
    #[must_use]
    pub fn word_at(&self, index: usize) -> (usize, usize) {
        let i = self.snap(index);
        let after = self.words.partition_point(|b| *b <= i);
        let end = self.words.get(after).copied().unwrap_or(self.len);
        let mut start = after
            .checked_sub(1)
            .and_then(|n| self.words.get(n))
            .copied()
            .unwrap_or(0);
        if start == end {
            // At the end of the text: the segment before it.
            start = after
                .checked_sub(2)
                .and_then(|n| self.words.get(n))
                .copied()
                .unwrap_or(0);
        }
        (start, end)
    }

    /// The caret slot (0 is the far left, `count` the far right of the visual order) of a caret.
    fn slot(&self, caret: Caret) -> usize {
        let n = self.ordinal(caret.index);
        let exact = self.bounds.get(n) == Some(&caret.index);
        let place = |n: usize| self.place.get(n).map(|p| *p as usize);
        let cluster = |at: usize| self.visual.get(at).copied();
        // The cluster that starts at the index (its leading edge) and the one that ends there
        // (its trailing edge).
        let down = place(n)
            .filter(|_| exact && n < self.count())
            .and_then(|at| cluster(at).map(|c| if c.rtl { at + 1 } else { at }));
        let up = n
            .checked_sub(1)
            .filter(|_| exact)
            .and_then(place)
            .and_then(|at| cluster(at).map(|c| if c.rtl { at } else { at + 1 }));
        match caret.affinity {
            Affinity::Downstream => down.or(up),
            Affinity::Upstream => up.or(down),
        }
        .unwrap_or(0)
    }

    /// The caret of a slot as the cluster on its `left` (or right) side names it.
    fn name(&self, slot: usize, left: bool) -> Option<Caret> {
        let c = if left {
            self.visual.get(slot.checked_sub(1)?)?
        } else {
            self.visual.get(slot)?
        };
        // A cluster names its trailing edge "end, upstream" and its leading edge "start,
        // downstream"; the leading edge of a right-to-left cluster is its right side.
        Some(if left == c.rtl {
            Caret::at(c.start)
        } else {
            Caret {
                index: c.end,
                affinity: Affinity::Upstream,
            }
        })
    }

    /// One step of the caret on screen: to the right (or to the left) by one grapheme cluster,
    /// whatever the direction of the text under it. At the edge the caret stays.
    #[must_use]
    pub fn visual_step(&self, caret: Caret, right: bool) -> Caret {
        let from = Caret {
            index: self.snap(caret.index),
            affinity: caret.affinity,
        };
        let slot = self.slot(from);
        let to = if right {
            (slot + 1).min(self.visual.len())
        } else {
            slot.saturating_sub(1)
        };
        if to == slot {
            return from;
        }
        // The cluster that was crossed names the new position; when the cluster on the other
        // side names the same index the place is not ambiguous and the caret is downstream.
        let Some(crossed) = self.name(to, right) else {
            return from;
        };
        match self.name(to, !right) {
            Some(other) if other.index != crossed.index => crossed,
            _ => Caret::at(crossed.index),
        }
    }
}

/// Gives the boundaries of a text. The edit model asks after every change of the text.
pub trait Segmenter {
    /// The boundaries of `text`.
    fn segments(&mut self, text: &str) -> Segments;
}

/// The segmenter over a font system: lays the text out on one line and reads the boundaries.
/// With no font in the system the boundaries are the characters ([`Segments::by_char`]).
pub struct LayoutSegmenter<'a> {
    /// The fonts.
    pub fonts: &'a mut FontSystem,
    /// The engine.
    pub engine: &'a mut ParleyEngine,
    /// The style of the text.
    pub style: &'a TextStyle,
}

impl Segmenter for LayoutSegmenter<'_> {
    fn segments(&mut self, text: &str) -> Segments {
        let mut style = self.style.clone();
        style.wrap = WrapMode::None;
        match self.engine.layout(self.fonts, text, &style, None) {
            Ok(layout) => Segments::from_layout(&layout),
            Err(_) => Segments::by_char(text),
        }
    }
}
