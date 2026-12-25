//! Blocks from spaces (grammar section 2): four a level. Another width is an error whose fix
//! writes every line at the level it was read at, so the fixed file means what the message said.

use atlas_core::{Applicability, Diagnostic, Fix, Span};

use crate::errors::{BAD_INDENT, TAB_INDENT};

/// The spaces of one level.
pub(crate) const STEP: usize = 4; // fixed: grammar section 2

/// The levels that are open and the lines that are not at theirs.
pub(super) struct Indent {
    /// The width of each open level as the file writes it; the first is the file's own, 0.
    widths: Vec<usize>,
    wrong: Vec<Wrong>,
    /// A line of code before had spaces and no tab, and one had a tab.
    spaces: bool,
    tabs: bool,
}

struct Wrong {
    /// The spaces at the start of the line.
    start: usize,
    end: usize,
    width: usize,
    level: usize,
    tab: bool,
    /// The level is the nearest one, not the one the file shows.
    guess: bool,
}

/// What the start of a line does to the blocks.
pub(super) enum Change {
    Deeper,
    /// So many blocks end; none is the same level.
    Closes(usize),
}

impl Indent {
    pub(super) fn new() -> Self {
        Self {
            widths: vec![0],
            wrong: Vec::new(),
            spaces: false,
            tabs: false,
        }
    }

    /// Ends every block and returns how many there were.
    pub(super) fn close_all(&mut self) -> usize {
        let open = self.widths.len() - 1;
        self.widths.truncate(1);
        open
    }

    /// A line of code starts with the spaces `start..end` of `text`; `opens` says that the line
    /// before opened a block.
    pub(super) fn begin(&mut self, text: &str, start: usize, end: usize, opens: bool) -> Change {
        let blank = text.get(start..end).unwrap_or("");
        let width = columns(0, blank);
        let tab = blank.contains('\t');
        self.tabs |= tab;
        self.spaces |= blank.contains(' ');
        let deepest = self.widths.len() - 1;
        let deeper = opens && width > self.widths[deepest];
        let mut guess = false;
        let level = if deeper {
            self.widths.push(width);
            deepest + 1
        } else {
            let level = self.nearest(width);
            // A line at four spaces a level is right; the wrong one was another.
            guess = self.widths[level] != width && width != level * STEP;
            self.widths.truncate(level + 1);
            if level > 0 {
                self.widths[level] = width;
            }
            level
        };
        if tab || width != level * STEP {
            self.wrong.push(Wrong {
                start,
                end,
                width,
                level,
                tab,
                guess,
            });
        }
        if deeper {
            Change::Deeper
        } else {
            Change::Closes(deepest - level)
        }
    }

    /// The open level whose width is nearest, the deeper one of two.
    fn nearest(&self, width: usize) -> usize {
        let mut best = 0;
        for (level, open) in self.widths.iter().enumerate() {
            if open.abs_diff(width) <= self.widths[best].abs_diff(width) {
                best = level;
            }
        }
        best
    }

    /// One message for the tabs of the file, one for its other step, and one for each line whose
    /// level is a guess. The first carries the fix of the whole file.
    pub(super) fn messages(&self, file: &str) -> Vec<Diagnostic> {
        let mut out: Vec<Diagnostic> = Vec::new();
        let (mut tab_said, mut step_said) = (false, false);
        for wrong in &self.wrong {
            let said = match (wrong.guess, wrong.tab) {
                (true, _) => false,
                (false, true) => std::mem::replace(&mut tab_said, true),
                (false, false) => std::mem::replace(&mut step_said, true),
            };
            if said {
                continue;
            }
            let expected = match wrong.level * STEP {
                0 => "none".to_owned(),
                spaces => spaces.to_string(),
            };
            let found = match wrong.width {
                1 => "1 space".to_owned(),
                spaces => format!("{spaces} spaces"),
            };
            let d = if wrong.tab {
                Diagnostic::new(&TAB_INDENT, &[])
            } else {
                Diagnostic::new(&BAD_INDENT, &[("found", found), ("expected", expected)])
            };
            out.push(d.with_span(Span::new(file, wrong.start, wrong.end)));
        }
        if let Some(first) = out.first_mut() {
            first.fixes.push(self.fix(file));
        }
        out
    }

    fn fix(&self, file: &str) -> Fix {
        let unsure = self.wrong.iter().any(|w| w.guess) || self.tabs && self.spaces;
        let how = if unsure {
            Applicability::Maybe
        } else {
            Applicability::Safe
        };
        self.wrong.iter().fold(
            Fix::new("Write four spaces for each level", how),
            |fix, wrong| {
                let span = Span::new(file, wrong.start, wrong.end);
                fix.edit(span, &" ".repeat(wrong.level * STEP))
            },
        )
    }
}

/// The column after `text` when it starts at `column`; a tab goes to the next multiple of four.
pub(crate) fn columns(column: usize, text: &str) -> usize {
    text.chars().fold(column, |at, c| {
        if c == '\t' {
            at / STEP * STEP + STEP
        } else {
            at + 1
        }
    })
}
