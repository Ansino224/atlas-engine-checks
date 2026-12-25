//! The formatter (language page, section 8.1): one format, no options.
//!
//! The tree decides the spaces, the text only where empty lines, comments and one-line blocks
//! are. So `format(format(x)) == format(x)`, and the tokens stay the same but for the last comma
//! of a group that stands one item on a line.

mod layout;

use atlas_core::{err, Result, Severity};

use crate::errors::NOT_FORMATTED;
use crate::lexer::{columns, HEADER, STEP};
use crate::syntax::{Element, Node, NodeKind as N, SyntaxTree};
use crate::token::TokenKind as T;
use crate::{parse, parse_snippet, Parse};

/// Formats a `.ats` file, and writes its first line when it is missing.
///
/// # Errors
/// `ATL-ATS-0032` when the file has errors.
pub fn format(file: &str, text: &str) -> Result<String> {
    let parsed = parse(file, text);
    let body = pretty(&parsed)?;
    Ok(match parsed.tree.root.token(T::Header) {
        Some(_) => body,
        None if body.is_empty() => std::format!("{HEADER}\n"),
        None => std::format!("{HEADER}\n\n{body}"),
    })
}

/// Formats a piece of a file (see [`parse_snippet`]).
///
/// # Errors
/// `ATL-ATS-0032` when the text has errors.
pub fn format_snippet(file: &str, text: &str) -> Result<String> {
    pretty(&parse_snippet(file, text))
}

fn pretty(parsed: &Parse) -> Result<String> {
    let errors = parsed
        .diagnostics
        .iter()
        .filter(|d| d.severity >= Severity::Error);
    let count = errors.count();
    if count > 0 {
        return Err(err!(NOT_FORMATTED, count = count));
    }
    let mut pieces = Pieces {
        tree: &parsed.tree,
        column: 0,
        fresh: true,
        open: 0,
        out: Vec::new(),
    };
    pieces.node(&parsed.tree.root);
    let mut printer = Printer {
        out: String::with_capacity(parsed.tree.text.len()),
        level: 0,
        last_level: 0,
        breaks: 0,
        opened: true,
        comments: Vec::new(),
    };
    printer.run(&pieces.out);
    Ok(printer.out)
}

/// A token as the formatter sees it; a text with values inside is one.
pub(super) struct Piece {
    pub(super) kind: T,
    /// The node it stands in, which decides the spaces around it.
    pub(super) parent: N,
    pub(super) text: String,
    /// Where it started in its line.
    pub(super) column: usize,
    /// It was the first of its line.
    pub(super) first: bool,
}

struct Pieces<'a> {
    tree: &'a SyntaxTree,
    column: usize,
    fresh: bool,
    /// How many brackets are open.
    open: usize,
    out: Vec<Piece>,
}

impl Pieces<'_> {
    fn node(&mut self, node: &Node) {
        if node.kind == N::Template {
            // Read on its own, then joined: a text is never broken over lines.
            let from = self.out.len();
            let (column, first) = (self.column, self.fresh);
            self.children(node);
            let inside = self.out.split_off(from);
            self.out.push(Piece {
                kind: T::Text,
                parent: node.kind,
                text: layout::flat(&inside),
                column,
                first,
            });
        } else {
            self.children(node);
        }
    }

    fn children(&mut self, node: &Node) {
        for child in &node.children {
            match child {
                Element::Node(inner) => self.node(inner),
                Element::Token(token) => {
                    let text = self.tree.text_of(token);
                    self.open += usize::from(token.kind.opens());
                    self.open -= usize::from(token.kind.closes()).min(self.open);
                    let inside = token.kind == T::LineBreak && self.open > 0;
                    if token.kind != T::Space && !inside {
                        self.out.push(Piece {
                            kind: token.kind,
                            parent: node.kind,
                            text: text.to_owned(),
                            column: self.column,
                            first: self.fresh,
                        });
                    }
                    match token.kind {
                        T::Newline | T::LineBreak => {
                            self.column = 0;
                            self.fresh = true;
                        }
                        T::Space if text == "\u{feff}" => {}
                        T::Space => self.column = columns(self.column, text),
                        T::Indent | T::Dedent => {}
                        _ => {
                            self.column = columns(self.column, text);
                            self.fresh = false;
                        }
                    }
                }
            }
        }
    }
}

struct Printer {
    out: String,
    /// The level of the line that comes, and that of the last one written.
    level: usize,
    last_level: usize,
    /// Line breaks since the last thing written; two or more are an empty line.
    breaks: usize,
    /// Nothing is written yet, or the last line opened a block: no empty line comes here.
    opened: bool,
    /// Comments on lines of their own that wait for the level of the line after them: the text,
    /// its column and whether an empty line was before.
    comments: Vec<(String, usize, bool)>,
}

impl Printer {
    fn run(&mut self, pieces: &[Piece]) {
        let mut at = 0;
        while let Some(piece) = pieces.get(at) {
            match piece.kind {
                T::Newline | T::LineBreak => self.breaks += 1,
                T::Indent => self.level += 1,
                T::Dedent => self.level = self.level.saturating_sub(1),
                T::Comment => {
                    let empty = self.breaks > 1;
                    self.comments
                        .push((piece.text.clone(), piece.column, empty));
                    self.breaks = 0;
                }
                _ => {
                    let line = &pieces[at..];
                    let end = line
                        .iter()
                        .position(|p| p.kind == T::Newline)
                        .unwrap_or(line.len());
                    self.line(&line[..end]);
                    at += end;
                    continue;
                }
            }
            at += 1;
        }
        self.level = 0;
        self.flush();
    }

    /// The waiting comments, each at the level nearest to its column between those of the lines
    /// around it.
    fn flush(&mut self) {
        for (text, column, empty) in std::mem::take(&mut self.comments) {
            let level = if self.last_level > self.level {
                column.div_ceil(STEP).clamp(self.level, self.last_level)
            } else {
                self.level
            };
            self.empty_line(empty);
            self.out.push_str(&" ".repeat(level * STEP));
            self.out.push_str(&text);
            self.out.push('\n');
            self.opened = false;
        }
    }

    fn empty_line(&mut self, wanted: bool) {
        if wanted && !self.opened {
            self.out.push('\n');
        }
    }

    fn line(&mut self, pieces: &[Piece]) {
        self.flush();
        self.empty_line(self.breaks > 1);
        self.breaks = 0;
        let code = pieces
            .iter()
            .rposition(|p| p.kind != T::Comment)
            .map_or(0, |i| i + 1);
        layout::write(&pieces[..code], self.level, &mut self.out);
        if let Some(comment) = pieces.get(code) {
            layout::comment(comment, &mut self.out);
        }
        self.out.push('\n');
        self.last_level = self.level;
        self.opened = pieces
            .get(code.wrapping_sub(1))
            .is_some_and(|p| p.kind == T::Colon);
    }
}
