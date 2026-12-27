//! Helpers of the edit tests: a text system with the test font and an edit driven by a clock.

use super::{Change, EditOp, LayoutSegmenter, Motion, TextEdit};
use crate::engine::{ParleyEngine, TextLayoutEngine};
use crate::layout::{Affinity, TextLayout};
use crate::style::TextStyle;
use crate::system::FontSystem;
use crate::test_support::{style, system};

/// A man, a woman and a girl joined into one emoji (18 bytes, one grapheme cluster).
pub const FAMILY: &str = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
/// An `e` with a combining acute accent (3 bytes, one grapheme cluster).
pub const E_ACUTE: &str = "e\u{301}";
/// Three Hebrew letters (6 bytes, right to left).
pub const HEBREW: &str = "\u{5d0}\u{5d1}\u{5d2}";

/// The fonts, engine and style a segmenter borrows.
pub struct Sys {
    pub fonts: FontSystem,
    pub engine: ParleyEngine,
    pub style: TextStyle,
}

impl Sys {
    pub fn new() -> Self {
        Self {
            fonts: system(),
            engine: ParleyEngine::new(),
            style: style(),
        }
    }

    pub fn seg(&mut self) -> LayoutSegmenter<'_> {
        LayoutSegmenter {
            fonts: &mut self.fonts,
            engine: &mut self.engine,
            style: &self.style,
        }
    }

    pub fn layout(&mut self, text: &str) -> TextLayout {
        self.engine
            .layout(&mut self.fonts, text, &self.style, None)
            .unwrap()
    }
}

/// An edit with its text system and input clock.
pub struct Ed {
    pub sys: Sys,
    pub edit: TextEdit,
    pub now: u64,
}

impl Ed {
    pub fn new(text: &str) -> Self {
        let mut sys = Sys::new();
        let edit = TextEdit::new(text, &mut sys.seg());
        Self { sys, edit, now: 0 }
    }

    #[expect(
        clippy::needless_pass_by_value,
        reason = "the tests read better with owned operations"
    )]
    pub fn op(&mut self, op: EditOp) -> Change {
        self.edit.apply(&op, &mut self.sys.seg(), self.now)
    }

    /// Types each character as its own insertion, 10 ms apart.
    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.now += 10;
            self.op(EditOp::Insert(c.to_string()));
        }
    }

    pub fn go(&mut self, motion: Motion, extend: bool) -> Change {
        self.op(EditOp::Move { motion, extend })
    }

    pub fn caret_at(&mut self, index: usize) -> Change {
        self.op(EditOp::SetCaret {
            index,
            affinity: Affinity::Downstream,
            extend: false,
        })
    }

    pub fn select(&mut self, anchor: usize, caret: usize) {
        self.caret_at(anchor);
        self.op(EditOp::SetCaret {
            index: caret,
            affinity: Affinity::Downstream,
            extend: true,
        });
    }

    pub fn wait(&mut self, ms: u64) {
        self.now += ms;
    }

    pub fn text(&self) -> &str {
        self.edit.text()
    }

    pub fn at(&self) -> usize {
        self.edit.caret().index
    }

    /// The x of the caret in the layout of the current text.
    pub fn caret_x(&mut self) -> f32 {
        let c = self.edit.caret();
        let text = self.edit.text().to_owned();
        self.sys.layout(&text).caret_rect(c.index, c.affinity).x
    }
}
