//! [`TextEdit`]: the text of a field, the caret, the selection, the composition and the undo
//! history, changed only through [`EditOp`]s. Every operation is total (any byte index snaps to
//! a grapheme boundary), deterministic, and reports what changed in a [`Change`].

use std::ops::Range;

use super::history::{Kind, Selection, Splice};
use super::segments::{Caret, Segmenter, Segments};
use crate::edit::history::History;
use crate::layout::Affinity;

/// The default window, in milliseconds of input time, in which typed characters join one undo
/// step.
pub const DEFAULT_COALESCE_MS: u64 = 1000; // fixed: about the pause between typed words; a field may set its own

/// A caret movement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    /// One grapheme cluster to the left on screen.
    Left,
    /// One grapheme cluster to the right on screen.
    Right,
    /// To the start of a word, backwards in the paragraph direction (left in left-to-right
    /// text).
    WordLeft,
    /// To the start of the next word, forwards in the paragraph direction.
    WordRight,
    /// To the start of the line (of the text: a field has one line).
    LineStart,
    /// To the end of the line.
    LineEnd,
}

/// One operation on a [`TextEdit`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditOp {
    /// Typed text: replaces the selection; typed runs join one undo step.
    Insert(String),
    /// Pasted text: replaces the selection; always its own undo step.
    Paste(String),
    /// Backspace: the selection, or the cluster before the caret.
    DeleteBackward,
    /// Delete: the selection, or the cluster after the caret.
    DeleteForward,
    /// Ctrl+Backspace: the selection, or back to the start of the word.
    DeleteWordBackward,
    /// Ctrl+Delete: the selection, or on to the start of the next word.
    DeleteWordForward,
    /// Removes the selection (the host read it first with [`TextEdit::selected_text`]).
    Cut,
    /// Moves the caret; `extend` keeps the anchor (Shift).
    Move {
        /// Where to.
        motion: Motion,
        /// Keep the anchor.
        extend: bool,
    },
    /// Puts the caret at a byte index (snapped down to a cluster boundary), as a pointer does.
    SetCaret {
        /// Any byte index.
        index: usize,
        /// The side of the boundary.
        affinity: Affinity,
        /// Keep the anchor.
        extend: bool,
    },
    /// Selects the whole text.
    SelectAll,
    /// Selects the word segment at a byte index.
    SelectWord(usize),
    /// Undoes one step.
    Undo,
    /// Redoes one step.
    Redo,
    /// The composition of an input method: shown at the caret, outside the text and the
    /// history. An empty text ends it.
    Preedit {
        /// The composed text.
        text: String,
        /// The cursor inside it, as a byte range of `text`.
        cursor: Option<[usize; 2]>,
    },
    /// The input method commits text: ends the composition and inserts it (one undo step).
    Commit(String),
    /// The composition is dropped.
    CancelPreedit,
}

/// What an operation changed, so the interface marks the right dirty bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "four independent dirty flags the interface reads one by one"
)]
pub struct Change {
    /// The text changed.
    pub text: bool,
    /// The caret or the anchor changed.
    pub selection: bool,
    /// The composition started, changed or ended.
    pub preedit: bool,
    /// Inserted text was cut short by the maximum length.
    pub truncated: bool,
}

/// The editing state of one single-line text.
#[derive(Clone, Debug)]
pub struct TextEdit {
    text: String,
    segs: Segments,
    caret: Caret,
    anchor: usize,
    preedit: Option<(String, Option<[usize; 2]>)>,
    history: History,
    max_chars: Option<usize>,
    filter: Option<fn(char) -> bool>,
    coalesce_ms: u64,
}

impl TextEdit {
    /// An edit of `text` with the caret at its end.
    pub fn new(text: &str, seg: &mut dyn Segmenter) -> Self {
        Self {
            text: text.to_owned(),
            segs: seg.segments(text),
            caret: Caret::at(text.len()),
            anchor: text.len(),
            preedit: None,
            history: History::default(),
            max_chars: None,
            filter: None,
            coalesce_ms: DEFAULT_COALESCE_MS,
        }
    }

    /// The text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The boundaries of the text.
    #[must_use]
    pub fn segments(&self) -> &Segments {
        &self.segs
    }

    /// The caret (the moving end of the selection).
    #[must_use]
    pub fn caret(&self) -> Caret {
        self.caret
    }

    /// The anchor (the fixed end of the selection).
    #[must_use]
    pub fn anchor(&self) -> usize {
        self.anchor
    }

    /// The selected byte range, start before end; empty when nothing is selected.
    #[must_use]
    pub fn selection(&self) -> Range<usize> {
        let (a, c) = (self.anchor, self.caret.index);
        a.min(c)..a.max(c)
    }

    /// The selected text: what copy and cut give the clipboard.
    #[must_use]
    pub fn selected_text(&self) -> &str {
        self.text.get(self.selection()).unwrap_or("")
    }

    /// The composition and its cursor, while an input method composes.
    #[must_use]
    pub fn preedit(&self) -> Option<(&str, Option<[usize; 2]>)> {
        self.preedit.as_ref().map(|(t, c)| (t.as_str(), *c))
    }

    /// True when there is a step to undo.
    #[must_use]
    pub fn has_undo(&self) -> bool {
        self.history.has_undo()
    }

    /// True when there is a step to redo.
    #[must_use]
    pub fn has_redo(&self) -> bool {
        self.history.has_redo()
    }

    /// The most characters (Unicode scalar values) the text may hold; `None` for no limit.
    /// Inserted text is cut on a cluster boundary to fit.
    pub fn set_max_chars(&mut self, max: Option<usize>) {
        self.max_chars = max;
    }

    /// The characters an insertion keeps (for example digits only); control characters never
    /// enter whatever the filter says.
    pub fn set_filter(&mut self, filter: Option<fn(char) -> bool>) {
        self.filter = filter;
    }

    /// The window of input time in which typed characters join one undo step.
    pub fn set_coalesce_ms(&mut self, ms: u64) {
        self.coalesce_ms = ms;
    }

    /// Replaces the text with a value from the host: the caret goes to the end, the history and
    /// the composition are dropped. The limits and the filter do not apply.
    pub fn set_text(&mut self, text: &str, seg: &mut dyn Segmenter) -> Change {
        let before = (self.caret, self.anchor);
        let changed = self.text != text;
        if changed {
            text.clone_into(&mut self.text);
            self.segs = seg.segments(text);
        }
        self.caret = Caret::at(self.text.len());
        self.anchor = self.text.len();
        self.history.clear();
        Change {
            text: changed,
            selection: before != (self.caret, self.anchor),
            preedit: self.preedit.take().is_some(),
            truncated: false,
        }
    }

    /// Applies one operation at input time `now_ms` and reports what changed.
    pub fn apply(&mut self, op: &EditOp, seg: &mut dyn Segmenter, now_ms: u64) -> Change {
        let before = (self.caret, self.anchor);
        let mut change = Change::default();
        if !matches!(op, EditOp::Preedit { .. }) {
            change.preedit = self.preedit.take().is_some();
        }
        let mut at = Ctx {
            seg,
            now_ms,
            change: &mut change,
        };
        match op {
            EditOp::Insert(s) => self.insert(s, Kind::Typing, &mut at),
            EditOp::Paste(s) | EditOp::Commit(s) => self.insert(s, Kind::Other, &mut at),
            EditOp::DeleteBackward => {
                let r = self.or_selection(self.segs.prev(self.caret.index));
                self.delete(r, Kind::DeleteBackward, &mut at);
            }
            EditOp::DeleteForward => {
                let r = self.or_selection(self.segs.next(self.caret.index));
                self.delete(r, Kind::DeleteForward, &mut at);
            }
            EditOp::DeleteWordBackward => {
                let r = self.or_selection(self.segs.prev_word(self.caret.index));
                self.delete(r, Kind::Other, &mut at);
            }
            EditOp::DeleteWordForward => {
                let r = self.or_selection(self.segs.next_word(self.caret.index));
                self.delete(r, Kind::Other, &mut at);
            }
            EditOp::Cut => self.delete(self.selection(), Kind::Other, &mut at),
            EditOp::Move { motion, extend } => {
                let to = self.target(*motion, *extend);
                self.place(to, *extend);
            }
            EditOp::SetCaret {
                index,
                affinity,
                extend,
            } => {
                let to = Caret {
                    index: self.segs.snap(*index),
                    affinity: *affinity,
                };
                self.place(to, *extend);
            }
            EditOp::SelectAll => {
                self.history.close();
                self.anchor = 0;
                self.caret = Caret::at(self.text.len());
            }
            EditOp::SelectWord(i) => {
                self.history.close();
                let (start, end) = self.segs.word_at(*i);
                self.anchor = start;
                self.caret = Caret::at(end);
            }
            EditOp::Undo => self.step(false, at.seg, at.change),
            EditOp::Redo => self.step(true, at.seg, at.change),
            EditOp::Preedit { text, cursor } => {
                self.history.close();
                change.preedit = if text.is_empty() {
                    self.preedit.take().is_some()
                } else {
                    let cursor = cursor.map(|c| c.map(|i| floor_char(text, i)));
                    self.preedit = Some((text.clone(), cursor));
                    true
                };
            }
            EditOp::CancelPreedit => {}
        }
        change.selection = before != (self.caret, self.anchor);
        change
    }

    /// The selection, or the range from the caret to `to` when nothing is selected.
    fn or_selection(&self, to: usize) -> Range<usize> {
        let sel = self.selection();
        if !sel.is_empty() {
            return sel;
        }
        let i = self.caret.index;
        i.min(to)..i.max(to)
    }

    fn insert(&mut self, s: &str, kind: Kind, at: &mut Ctx<'_, '_>) {
        let filter = self.filter;
        let mut piece: String = s
            .chars()
            .filter(|c| !c.is_control() && filter.is_none_or(|f| f(*c)))
            .collect();
        let sel = self.selection();
        if let Some(max) = self.max_chars {
            let kept = self.text.chars().count()
                - self.text.get(sel.clone()).map_or(0, |t| t.chars().count());
            let room = max.saturating_sub(kept);
            if piece.chars().count() > room {
                let cut = fit(&piece, room, at.seg);
                piece.truncate(cut);
                at.change.truncated = true;
            }
        }
        if piece.is_empty() && sel.is_empty() {
            return;
        }
        let end = sel.start + piece.len();
        let to = Caret {
            index: end,
            affinity: Affinity::Upstream,
        };
        self.splice(sel.clone(), piece, kind, !sel.is_empty(), to, at);
    }

    fn delete(&mut self, r: Range<usize>, kind: Kind, at: &mut Ctx<'_, '_>) {
        if r.is_empty() {
            return;
        }
        // A forward delete with no selection leaves the caret where it is.
        let to = if self.caret.index == r.start && self.anchor == r.start {
            self.caret
        } else {
            Caret::at(r.start)
        };
        self.splice(r, String::new(), kind, false, to, at);
    }

    /// Replaces `r` with `inserted`, records it and leaves the caret at `to`, collapsed.
    fn splice(
        &mut self,
        r: Range<usize>,
        inserted: String,
        kind: Kind,
        fresh: bool,
        to: Caret,
        at: &mut Ctx<'_, '_>,
    ) {
        let Some(removed) = self.text.get(r.clone()).map(str::to_owned) else {
            return;
        };
        if removed == inserted {
            return;
        }
        let before = Selection {
            anchor: self.anchor,
            caret: self.caret,
        };
        self.text.replace_range(r.clone(), &inserted);
        self.segs = at.seg.segments(&self.text);
        self.caret = to;
        self.anchor = to.index;
        self.snap();
        let after = Selection {
            anchor: self.anchor,
            caret: self.caret,
        };
        let splice = Splice {
            at: r.start,
            removed,
            inserted,
        };
        self.history.record(
            splice,
            (before, after),
            kind,
            fresh,
            at.now_ms,
            self.coalesce_ms,
        );
        at.change.text = true;
    }

    /// Undo (`forward` false) or redo one step.
    fn step(&mut self, forward: bool, seg: &mut dyn Segmenter, change: &mut Change) {
        self.history.close();
        let group = if forward {
            self.history.redo()
        } else {
            self.history.undo()
        };
        let Some(g) = group else {
            return;
        };
        let old = self.text.clone();
        let sel = if forward {
            for s in &g.splices {
                replace(&mut self.text, s.at, s.removed.len(), &s.inserted);
            }
            g.after
        } else {
            for s in g.splices.iter().rev() {
                replace(&mut self.text, s.at, s.inserted.len(), &s.removed);
            }
            g.before
        };
        self.segs = seg.segments(&self.text);
        self.caret = sel.caret;
        self.anchor = sel.anchor;
        self.snap();
        change.text = old != self.text;
    }

    /// Where a motion takes the caret.
    fn target(&mut self, motion: Motion, extend: bool) -> Caret {
        self.history.close();
        let sel = self.selection();
        let collapse = !extend && !sel.is_empty();
        let rtl = self.segs.is_rtl();
        match motion {
            Motion::Left | Motion::Right => {
                let right = motion == Motion::Right;
                if collapse {
                    // The side of the selection the arrow points at, in the paragraph order.
                    Caret::at(if right == rtl { sel.start } else { sel.end })
                } else {
                    self.segs.visual_step(self.caret, right)
                }
            }
            Motion::WordLeft | Motion::WordRight => {
                let forward = (motion == Motion::WordRight) != rtl;
                let i = self.caret.index;
                let t = if forward {
                    self.segs.next_word(i)
                } else {
                    self.segs.prev_word(i)
                };
                // Extending by words never jumps over the anchor: it stops there first.
                let a = self.anchor;
                let crosses = (i > a && t < a) || (i < a && t > a);
                Caret::at(if extend && crosses { a } else { t })
            }
            Motion::LineStart => Caret::at(0),
            Motion::LineEnd => Caret::at(self.text.len()),
        }
    }

    fn place(&mut self, to: Caret, extend: bool) {
        self.history.close();
        self.caret = to;
        if !extend {
            self.anchor = to.index;
        }
        self.snap();
    }

    /// Keeps the caret and the anchor on cluster boundaries of the current text.
    fn snap(&mut self) {
        self.caret.index = self.segs.snap(self.caret.index);
        self.anchor = self.segs.snap(self.anchor);
    }
}

/// What every edit borrows: the segmenter, the input time and the report.
struct Ctx<'s, 'c> {
    seg: &'s mut dyn Segmenter,
    now_ms: u64,
    change: &'c mut Change,
}

/// The longest prefix of `piece` (in bytes, ending on a cluster boundary) of at most `room`
/// characters.
fn fit(piece: &str, room: usize, seg: &mut dyn Segmenter) -> usize {
    let segs = seg.segments(piece);
    let mut cut = 0;
    for &b in segs.boundaries() {
        match piece.get(..b) {
            Some(p) if p.chars().count() <= room => cut = b,
            _ => break,
        }
    }
    cut
}

/// Replaces `len` bytes at `at` with `with`, when that range is valid.
fn replace(text: &mut String, at: usize, len: usize, with: &str) {
    let end = at.saturating_add(len);
    if text.get(at..end).is_some() {
        text.replace_range(at..end, with);
    }
}

/// The nearest character boundary of `s` at or before `i`.
fn floor_char(s: &str, i: usize) -> usize {
    let mut i = i.min(s.len());
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}
