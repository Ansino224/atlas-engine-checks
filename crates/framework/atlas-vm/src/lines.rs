//! The line of the source a refusal names (SDB-1a): a table beside the instructions of each
//! function, never in the encoded program, and read only when a call fails.

use atlas_core::AtlasError;
use atlas_lang::ir::{Block, Function};

use crate::program::{Code, Instr};

/// What the context of a refusal calls its line.
const LINE: &str = "line"; // fixed: the key every script language gives its line under

/// The line of each instruction of `function` as the lowering lays them out, `length` being how
/// many each block has; 0 is an instruction without one, and a function without marks has no
/// table.
pub(crate) fn of(function: &Function, length: impl Fn(&Block) -> usize) -> Vec<u32> {
    let mut lines = Vec::new();
    if function.blocks.iter().all(|b| b.marks.is_empty()) {
        return lines;
    }
    for block in &function.blocks {
        let mut marks = block.marks.iter().peekable();
        let mut line = 0;
        for at in (0..).take(length(block)) {
            while let Some(mark) = marks.next_if(|m| m.at <= at) {
                line = mark.line;
            }
            lines.push(line);
        }
    }
    lines
}

impl Code {
    /// The line of the instruction at `pc`: its own, or that of the table.
    fn line(&self, pc: usize) -> Option<u32> {
        let line = match self.instrs.get(pc) {
            Some(Instr::Checked { line, .. } | Instr::CheckedNeg { line, .. }) => Some(line),
            _ => self.lines.get(pc),
        };
        line.copied().filter(|&line| line != 0)
    }

    /// `error`, refused at the instruction at `pc`, with its line in the context.
    pub(crate) fn located(&self, error: AtlasError, pc: usize) -> AtlasError {
        match (error, self.line(pc)) {
            (AtlasError::Coded(d), Some(line)) => {
                AtlasError::coded((*d).with_context(LINE, line.to_string()))
            }
            (error, _) => error,
        }
    }
}

/// The line of the source (from 1) where a call was refused, read back from its diagnostic;
/// `None` when the program does not know its lines, as one read from bytes.
#[must_use]
pub fn refusal_line(error: &AtlasError) -> Option<u32> {
    let AtlasError::Coded(d) = error else {
        return None;
    };
    let line = d.context.iter().find(|(key, _)| key == LINE);
    line.and_then(|(_, line)| line.parse().ok())
}
