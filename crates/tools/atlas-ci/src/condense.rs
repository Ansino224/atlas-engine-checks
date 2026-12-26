//! Shortening cargo's human-readable standard error for the console and for agents.
//!
//! A compiler error is long: source context, repeated labels, notes and, for linker errors, a
//! command line of thousands of characters. The reader (a person or an agent paying for every
//! token) needs the code and message, the location and the first label. [`Condenser`] keeps
//! exactly that; the full text is still written to `target/ci/cargo.log` by [`crate::exec`], and
//! `ATLAS_CI_RAW=1` turns the shortening off.

/// Longest line printed as it is; longer lines are cut and say how long they were.
const LONGEST_LINE: usize = 240; // fixed: console line length cap

/// Progress words cargo prints at the start of a line.
const PROGRESS: [&str; 6] = [
    "Compiling",
    "Checking",
    "Fresh",
    "Documenting",
    "Downloading",
    "Downloaded",
];

/// Where the reader is inside a diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Block {
    /// Between diagnostics.
    #[default]
    Outside,
    /// After the header; the location line is next.
    Header,
    /// After the location; waiting for the first label.
    Located,
    /// The label was printed; everything else of the block is dropped.
    Done,
}

/// Decides, line by line, what of cargo's standard error is printed.
#[derive(Debug, Default)]
pub struct Condenser {
    block: Block,
    dropped: usize,
}

/// Removes ANSI colour sequences so a coloured line is recognised.
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.peek() == Some(&'[') {
            for next in chars.by_ref() {
                if next.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn is_header(text: &str) -> bool {
    text.starts_with("error") || text.starts_with("warning")
}

fn is_progress(text: &str) -> bool {
    let word = text.split_whitespace().next().unwrap_or("");
    PROGRESS.contains(&word)
}

fn cut(line: &str) -> String {
    let count = line.chars().count();
    if count <= LONGEST_LINE {
        return line.to_string();
    }
    let head: String = line.chars().take(LONGEST_LINE).collect();
    format!("{head}... ({count} characters)")
}

impl Condenser {
    /// How many progress lines were dropped.
    #[must_use]
    pub fn dropped_progress(&self) -> usize {
        self.dropped
    }

    /// The line to print for `line`, or `None` when it is dropped.
    pub fn feed(&mut self, line: &str) -> Option<String> {
        let text = plain(line);
        let trimmed = text.trim_start();
        if trimmed.is_empty() {
            self.block = Block::Outside;
            return None;
        }
        if is_progress(trimmed) {
            self.dropped += 1;
            return None;
        }
        if is_header(trimmed) && !text.starts_with(' ') {
            self.block = Block::Header;
            return Some(cut(line));
        }
        match self.block {
            Block::Header if trimmed.starts_with("-->") => {
                self.block = Block::Located;
                Some(cut(line))
            }
            Block::Located if trimmed.contains('^') => {
                self.block = Block::Done;
                Some(cut(line))
            }
            Block::Header | Block::Located | Block::Done => {
                let note = trimmed.strip_prefix("= note:")?.trim();
                note.contains("error:").then(|| cut(&format!("  {note}")))
            }
            Block::Outside => Some(cut(line)),
        }
    }
}

/// The condensed form of a whole text (used by the tests).
pub fn condense(lines: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut condenser = Condenser::default();
    lines
        .into_iter()
        .filter_map(|line| condenser.feed(&line))
        .collect()
}
