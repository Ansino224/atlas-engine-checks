//! The formatter (grammar section 7): one layout, written from the tree, comments kept.
//!
//! The tree decides the layout (indentation per brace level, one statement per line); the
//! source decides only where comments and blank lines were. So `format(format(x)) == format(x)`,
//! and the tokens stay the same: two tokens that would merge without a space keep one.

use atlas_core::{err, Result};

use crate::errors::FORMAT_ERRORS;
use crate::lexer::lex;
use crate::parser::{parse, Parse};
use crate::syntax::{Element, Node, NodeKind as N};
use crate::token::{Token, TokenKind as T};

/// Parses and formats `text`.
///
/// # Errors
/// `ATL-LANG-0009` when the text has syntax errors.
pub fn format(file: &str, text: &str) -> Result<String> {
    format_tree(&parse(file, text))
}

/// Formats a parsed file.
///
/// # Errors
/// `ATL-LANG-0009` when the file has syntax errors.
pub fn format_tree(parsed: &Parse) -> Result<String> {
    if !parsed.diagnostics.is_empty() {
        return Err(err!(FORMAT_ERRORS, count = parsed.diagnostics.len()));
    }
    let mut printer = Printer {
        text: &parsed.tree.text,
        out: String::with_capacity(parsed.tree.text.len()),
        indent: 0,
        line_empty: true,
        newline_pending: false,
        newlines: 0,
        block_start: false,
        after_comment: false,
        after_block_close: false,
        in_for_header: false,
        prev: None,
    };
    printer.node(&parsed.tree.root, N::Script);
    if !printer.out.is_empty() {
        printer.out.push('\n');
    }
    Ok(printer.out)
}

/// Nodes whose braces hold one item per line.
fn braces_hold_lines(kind: N) -> bool {
    matches!(
        kind,
        N::Block | N::Class | N::Interface | N::Namespace | N::Enum | N::Switch | N::VirtProp
    )
}

/// What the spacing rules know about a printed token.
#[derive(Clone, Copy)]
struct Printed<'a> {
    kind: T,
    parent: N,
    text: &'a str,
    /// A `::` that begins a scope (`::global`), not one between names.
    leading_scope: bool,
    comment: bool,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "the printer's line state is a set of independent flags"
)]
struct Printer<'a> {
    text: &'a str,
    out: String,
    indent: usize,
    line_empty: bool,
    newline_pending: bool,
    /// Line breaks in the source since the last printed token or comment.
    newlines: usize,
    block_start: bool,
    after_comment: bool,
    after_block_close: bool,
    in_for_header: bool,
    prev: Option<Printed<'a>>,
}

impl<'a> Printer<'a> {
    fn node(&mut self, node: &Node, grandparent: N) {
        let saved_for = self.in_for_header;
        if node.kind == N::For {
            self.in_for_header = true;
        } else if node.kind == N::Block {
            self.in_for_header = false;
        }
        let mut empty_braces = false;
        let mut first = true;
        for (i, child) in node.children.iter().enumerate() {
            match child {
                Element::Node(n) => self.node(n, node.kind),
                Element::Token(t) => {
                    let leading = first && node.kind == N::Scope;
                    if !t.kind.is_trivia() {
                        first = false;
                    }
                    self.token(*t, node, grandparent, leading, &mut empty_braces, i);
                }
            }
        }
        if node.kind == N::Case {
            self.indent = self.indent.saturating_sub(1);
        }
        self.in_for_header = saved_for;
    }

    fn token(
        &mut self,
        token: Token,
        node: &Node,
        grandparent: N,
        leading_scope: bool,
        empty_braces: &mut bool,
        index: usize,
    ) {
        let text = self.text.get(token.start..token.end).unwrap_or("");
        match token.kind {
            T::Whitespace => {
                self.newlines += text.matches('\n').count();
                return;
            }
            T::LineComment | T::BlockComment => {
                self.comment(text, token.kind == T::LineComment);
                return;
            }
            _ => {}
        }
        let printed = Printed {
            kind: token.kind,
            parent: node.kind,
            text,
            leading_scope,
            comment: false,
        };
        let lines = braces_hold_lines(node.kind);
        if token.kind == T::RBrace && lines && *empty_braces {
            // `{}`: printed together, nothing between.
            self.out.push('}');
            self.end_line_after_block(node.kind, grandparent);
            self.prev = Some(printed);
            self.newlines = 0;
            *empty_braces = false;
            return;
        }
        if token.kind == T::RBrace && lines {
            self.indent = self.indent.saturating_sub(1);
            self.newline_pending = true;
            self.block_start = false;
        }
        let joins_block = self.after_block_close
            && matches!(
                (token.kind, node.kind),
                (T::Else, N::If) | (T::While, N::DoWhile) | (T::Catch, N::Try)
            );
        if joins_block {
            self.newline_pending = false;
        }
        if self.after_comment && self.newlines > 0 {
            self.newline_pending = true;
        }
        if self.newline_pending {
            self.newline(token.kind == T::RBrace);
        } else if !self.line_empty && self.prev.is_some_and(|p| space_between(p, printed)) {
            self.out.push(' ');
        }
        self.write(text);
        self.prev = Some(printed);
        self.after_comment = false;
        self.after_block_close = false;
        self.block_start = false;
        self.newlines = 0;

        match (token.kind, node.kind) {
            (T::LBrace, kind) if braces_hold_lines(kind) => {
                *empty_braces = node.children[index + 1..]
                    .iter()
                    .find(|c| !matches!(c, Element::Token(t) if t.kind == T::Whitespace))
                    .is_some_and(|c| matches!(c, Element::Token(t) if t.kind == T::RBrace));
                if !*empty_braces {
                    self.indent += 1;
                    self.newline_pending = true;
                    self.block_start = true;
                }
            }
            (T::RBrace, kind) if braces_hold_lines(kind) => {
                self.end_line_after_block(kind, grandparent);
            }
            (T::Semi, _) if !self.in_for_header => self.newline_pending = true,
            (T::Comma, N::Enum) => self.newline_pending = true,
            (T::Colon, N::Case) => {
                self.indent += 1;
                self.newline_pending = true;
            }
            (T::RParen, N::For) => self.in_for_header = false,
            _ => {}
        }
    }

    /// After the `}` of a block: the line ends, except after the body of a lambda.
    fn end_line_after_block(&mut self, kind: N, grandparent: N) {
        if !(kind == N::Block && grandparent == N::Lambda) {
            self.newline_pending = true;
            self.after_block_close = true;
        }
    }

    fn comment(&mut self, text: &'a str, line: bool) {
        let same_line = self.newlines == 0 && !self.out.is_empty();
        if same_line {
            if !self.line_empty && self.prev.is_some_and(|p| !opens(p)) {
                self.out.push(' ');
            }
        } else {
            self.newline(false);
        }
        self.write(text);
        self.prev = Some(Printed {
            kind: T::BlockComment,
            parent: N::Script,
            text,
            leading_scope: false,
            comment: true,
        });
        self.newlines = 0;
        self.block_start = false;
        self.after_block_close = false;
        if line {
            self.newline_pending = true;
        } else {
            self.after_comment = true;
        }
    }

    /// Ends the current line; keeps one blank line where the source had one, except at the
    /// start of a block and before its closing brace.
    fn newline(&mut self, before_close: bool) {
        if !self.line_empty {
            self.out.push('\n');
        }
        if self.newlines >= 2 && !self.block_start && !before_close && !self.out.is_empty() {
            self.out.push('\n');
        }
        self.line_empty = true;
        self.newline_pending = false;
    }

    fn write(&mut self, text: &str) {
        if self.line_empty {
            for _ in 0..self.indent {
                self.out.push_str("    ");
            }
            self.line_empty = false;
        }
        self.out.push_str(text);
    }
}

/// The token is an opening bracket or an operator glued to what follows.
fn opens(p: Printed<'_>) -> bool {
    !p.comment
        && (matches!(p.kind, T::LParen | T::LBracket | T::Dot | T::ColonColon)
            || (p.kind == T::LBrace && p.parent == N::InitList)
            || (p.kind == T::Lt && matches!(p.parent, N::TemplateArgs | N::Cast))
            || (p.kind == T::Tilde && p.parent == N::Func)
            || (p.kind == T::Amp && p.parent != N::Binary)
            || (p.parent == N::Prefix && p.kind != T::Not))
}

/// A `(` after this token is spaced (`if (`, `= (`), not glued (`f(`, `cast<int>(`).
fn spaces_paren(p: Printed<'_>) -> bool {
    matches!(
        p.kind,
        T::If
            | T::For
            | T::While
            | T::Switch
            | T::Return
            | T::Case
            | T::And
            | T::Or
            | T::Xor
            | T::Not
            | T::Is
            | T::NotIs
            | T::Else
            | T::Do
            | T::Comma
            | T::Eq
            | T::Colon
            | T::Question
            | T::Semi
    ) || matches!(p.parent, N::Binary | N::Assign | N::Cond)
        || p.comment
}

fn space_between(p: Printed<'_>, n: Printed<'_>) -> bool {
    if p.comment {
        return true;
    }
    let glued_before = matches!(
        n.kind,
        T::RParen | T::RBracket | T::Comma | T::Semi | T::Dot | T::LBracket
    ) || (n.kind == T::ColonColon && !n.leading_scope)
        || n.parent == N::Postfix
        || (n.kind == T::RBrace && n.parent == N::InitList)
        || (matches!(n.kind, T::Lt | T::Gt) && matches!(n.parent, N::TemplateArgs | N::Cast))
        || (n.kind == T::At && n.parent == N::Type)
        || (n.kind == T::Colon && matches!(n.parent, N::Case | N::Arg | N::Index))
        || (n.kind == T::LParen && !spaces_paren(p))
        || (p.kind == T::Gt
            && matches!(n.kind, T::Gt | T::Eq)
            && p.parent == n.parent
            && matches!(p.parent, N::Binary | N::Assign));
    if !(opens(p) || glued_before) {
        return true;
    }
    would_join(p.text, n.text)
}

/// Two tokens written with nothing between them would read as other tokens (`-` `-` as `--`).
fn would_join(left: &str, right: &str) -> bool {
    let joined = format!("{left}{right}");
    let tokens = lex("", &joined).tokens;
    !(tokens.len() == 2 && tokens[0].end == left.len())
}
