//! The undo stack of [`TextEdit`](super::TextEdit): groups of splices and the rule that joins
//! typed runs into one step.
//!
//! A group joins the next edit when both are of the same coalescing kind (typing, backspace or
//! forward delete), the group is still open (no caret move, undo or other kind came between),
//! the edit starts where the group left the caret, and the pause since the group's last edit is
//! at most the window. Paste, cut, word deletes and commits are always their own group.

use super::segments::Caret;

/// The most groups kept; the oldest is dropped past it.
const MAX_GROUPS: usize = 1000; // fixed: bounds the memory of a long editing session

/// What made an edit, for the joining rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Typed text: runs join.
    Typing,
    /// Backspace by one cluster: runs join.
    DeleteBackward,
    /// Delete by one cluster: runs join.
    DeleteForward,
    /// Anything else: always a group of its own.
    Other,
}

/// One replacement in the text: `removed` at byte `at` became `inserted`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Splice {
    /// Byte index where the replacement starts.
    pub at: usize,
    /// The text that was there.
    pub removed: String,
    /// The text that replaced it.
    pub inserted: String,
}

/// The caret and the anchor of a selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    /// The fixed end.
    pub anchor: usize,
    /// The moving end.
    pub caret: Caret,
}

/// One undo step.
#[derive(Clone, Debug)]
pub struct Group {
    /// The replacements in the order they were made.
    pub splices: Vec<Splice>,
    /// The selection before the first replacement.
    pub before: Selection,
    /// The selection after the last replacement.
    pub after: Selection,
    kind: Kind,
    last_ms: u64,
    open: bool,
}

impl Group {
    fn joins(&self, kind: Kind, before: Selection, now_ms: u64, window_ms: u64) -> bool {
        self.open
            && kind != Kind::Other
            && self.kind == kind
            && self.after == before
            && now_ms.saturating_sub(self.last_ms) <= window_ms
    }
}

/// The undo and redo stacks.
#[derive(Clone, Debug, Default)]
pub struct History {
    undo: Vec<Group>,
    redo: Vec<Group>,
}

impl History {
    /// Records one replacement made between the selections `sel` (before, after). `fresh`
    /// forces a new group (typing over a selection).
    pub fn record(
        &mut self,
        splice: Splice,
        sel: (Selection, Selection),
        kind: Kind,
        fresh: bool,
        now_ms: u64,
        window_ms: u64,
    ) {
        let (before, after) = sel;
        self.redo.clear();
        if let Some(top) = self.undo.last_mut() {
            if !fresh && top.joins(kind, before, now_ms, window_ms) {
                top.splices.push(splice);
                top.after = after;
                top.last_ms = now_ms;
                return;
            }
        }
        if self.undo.len() >= MAX_GROUPS {
            self.undo.remove(0);
        }
        self.undo.push(Group {
            splices: vec![splice],
            before,
            after,
            kind,
            last_ms: now_ms,
            open: kind != Kind::Other,
        });
    }

    /// Ends the open group: the next edit starts a new one.
    pub fn close(&mut self) {
        if let Some(top) = self.undo.last_mut() {
            top.open = false;
        }
    }

    /// Forgets everything (a value set by the host).
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    /// True when there is a step to undo.
    #[must_use]
    pub fn has_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// True when there is a step to redo.
    #[must_use]
    pub fn has_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Moves the newest step to the redo stack and returns it.
    pub fn undo(&mut self) -> Option<&Group> {
        let mut g = self.undo.pop()?;
        g.open = false;
        self.redo.push(g);
        self.redo.last()
    }

    /// Moves the newest undone step back and returns it.
    pub fn redo(&mut self) -> Option<&Group> {
        let g = self.redo.pop()?;
        self.undo.push(g);
        self.undo.last()
    }
}
