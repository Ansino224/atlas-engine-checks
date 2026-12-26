//! The parser: tokens to a lossless concrete syntax tree, with recovery (grammar sections 3 to 7).
//!
//! Recursive descent over the significant tokens; trivia is attached to the tree as it is passed.
//! Every loop consumes a token or stops, and nesting is capped at [`MAX_DEPTH`], so any input
//! ends with a tree and coded diagnostics.

mod expressions;
mod items;
mod statements;

use atlas_core::{Applicability, AtlasError, Diagnostic, ErrorInfo, Fix, Result, Span};

use crate::errors::{EXPECTED, TOO_DEEP, UNCLOSED, UNEXPECTED};
use crate::lexer::lex;
use crate::syntax::{Element, Node, NodeKind, SyntaxTree};
use crate::token::{Token, TokenKind};

/// The deepest nesting of expressions, statements and types the parser follows; deeper input is
/// reported once (`ATL-LANG-0008`) and skipped, so no input can exhaust the stack.
pub const MAX_DEPTH: usize = 128; // fixed: grammar section 7

/// A parsed file: the tree (always built, even with errors) and every diagnostic.
#[derive(Clone, Debug, PartialEq)]
pub struct Parse {
    /// The tree.
    pub tree: SyntaxTree,
    /// Lexer and parser diagnostics in source order.
    pub diagnostics: Vec<Diagnostic>,
}

impl Parse {
    /// The tree, or the first diagnostic as an error.
    ///
    /// # Errors
    /// The first syntax error of the file (`ATL-LANG-*`).
    pub fn into_result(self) -> Result<SyntaxTree> {
        match self.diagnostics.into_iter().next() {
            Some(first) => Err(AtlasError::coded(first)),
            None => Ok(self.tree),
        }
    }
}

/// Parses `text` (of `file`, used in spans).
#[must_use]
pub fn parse(file: &str, text: &str) -> Parse {
    let lexed = lex(file, text);
    let significant = (0..lexed.tokens.len())
        .filter(|&i| !lexed.tokens[i].kind.is_trivia())
        .collect();
    let mut p = Parser {
        file,
        text,
        tokens: lexed.tokens,
        significant,
        pos: 0,
        emitted: 0,
        stack: Vec::new(),
        children: Vec::new(),
        diagnostics: lexed.diagnostics,
        depth: 0,
        too_deep_reported: false,
        last_error: None,
    };
    p.start(NodeKind::Script);
    p.items(items::Context::Script);
    p.emit_until(p.tokens.len());
    p.finish();
    let root = match p.children.pop() {
        Some(Element::Node(node)) => node,
        _ => Node {
            kind: NodeKind::Script,
            start: 0,
            end: 0,
            children: Vec::new(),
        },
    };
    p.diagnostics
        .sort_by_key(|d| d.span.as_ref().map_or(0, |s| s.start));
    Parse {
        tree: SyntaxTree {
            file: file.to_owned(),
            text: text.to_owned(),
            root,
        },
        diagnostics: p.diagnostics,
    }
}

/// A position in the children of the node being built, to wrap later (a binary expression
/// wraps its left operand once the operator is seen).
#[derive(Clone, Copy)]
struct Checkpoint(usize);

pub(crate) struct Parser<'a> {
    file: &'a str,
    text: &'a str,
    tokens: Vec<Token>,
    /// Indices of the significant (non-trivia) tokens in `tokens`.
    significant: Vec<usize>,
    /// The current significant token.
    pos: usize,
    /// The first token of `tokens` not yet in the tree.
    emitted: usize,
    /// Open nodes: kind and the index of their first child in `children`.
    stack: Vec<(NodeKind, usize)>,
    children: Vec<Element>,
    diagnostics: Vec<Diagnostic>,
    depth: usize,
    too_deep_reported: bool,
    /// The significant position of the last error, so a cascade at one place is reported once.
    last_error: Option<usize>,
}

impl Parser<'_> {
    // ---- Looking at tokens.

    /// The kind of the significant token `n` places ahead of `i`.
    fn kind_at(&self, i: usize) -> TokenKind {
        self.significant
            .get(i)
            .map_or(TokenKind::Eof, |&t| self.tokens[t].kind)
    }

    fn nth(&self, n: usize) -> TokenKind {
        self.kind_at(self.pos + n)
    }

    fn at(&self, kind: TokenKind) -> bool {
        self.nth(0) == kind
    }

    fn text_at(&self, i: usize) -> &str {
        self.significant.get(i).map_or("", |&t| {
            let token = self.tokens[t];
            self.text.get(token.start..token.end).unwrap_or("")
        })
    }

    /// An identifier with this text (a contextual word such as `get` or `override`).
    fn at_word(&self, word: &str) -> bool {
        self.at(TokenKind::Ident) && self.text_at(self.pos) == word
    }

    fn at_eof(&self) -> bool {
        self.at(TokenKind::Eof)
    }

    /// The index after the `)` that closes the `(` at `i`, or `None` at the end of the input.
    fn after_parens(&self, i: usize) -> Option<usize> {
        let mut balance = 0_usize;
        let mut i = i;
        loop {
            match self.kind_at(i) {
                TokenKind::LParen => balance += 1,
                TokenKind::RParen => {
                    balance = balance.saturating_sub(1);
                    if balance == 0 {
                        return Some(i + 1);
                    }
                }
                TokenKind::Eof => return None,
                _ => {}
            }
            i += 1;
        }
    }

    // ---- Building the tree.

    fn emit_until(&mut self, end: usize) {
        while self.emitted < end {
            self.children
                .push(Element::Token(self.tokens[self.emitted]));
            self.emitted += 1;
        }
    }

    /// Moves the current token (and the trivia before it) into the open node.
    fn bump(&mut self) {
        if let Some(&index) = self.significant.get(self.pos) {
            self.emit_until(index + 1);
            self.pos += 1;
        }
    }

    fn eat(&mut self, kind: TokenKind) -> bool {
        let here = self.at(kind);
        if here {
            self.bump();
        }
        here
    }

    fn start(&mut self, kind: NodeKind) {
        self.stack.push((kind, self.children.len()));
    }

    fn checkpoint(&self) -> Checkpoint {
        Checkpoint(self.children.len())
    }

    /// Opens a node that begins at `checkpoint` and takes the children made since.
    fn start_at(&mut self, checkpoint: Checkpoint, kind: NodeKind) {
        self.stack.push((kind, checkpoint.0));
    }

    fn finish(&mut self) {
        let Some((kind, first)) = self.stack.pop() else {
            return;
        };
        let children: Vec<Element> = self
            .children
            .drain(first.min(self.children.len())..)
            .collect();
        let here = self
            .emitted
            .checked_sub(1)
            .map_or(0, |i| self.tokens[i].end);
        let start = children.first().map_or(here, Element::start);
        let end = children.last().map_or(here, Element::end);
        self.children.push(Element::Node(Node {
            kind,
            start,
            end,
            children,
        }));
    }

    // ---- Depth.

    /// Enters one more level of nesting, or reports the limit and skips the nested part.
    fn enter(&mut self) -> bool {
        if self.depth >= MAX_DEPTH {
            self.too_deep();
            return false;
        }
        self.depth += 1;
        true
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    fn too_deep(&mut self) {
        if !self.too_deep_reported {
            self.too_deep_reported = true;
            let (start, end) = self.current_span();
            let limit = ("limit", MAX_DEPTH.to_string());
            self.diagnostics.push(
                Diagnostic::new(&TOO_DEEP, &[limit]).with_span(Span::new(self.file, start, end)),
            );
        }
        // Skip the nested part: up to a `;` or `,` outside brackets, or the closing bracket of
        // the group the limit was reached in.
        let mut balance = 0_usize;
        self.start(NodeKind::Error);
        loop {
            match self.nth(0) {
                TokenKind::Eof => break,
                TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => balance += 1,
                TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                    if balance == 0 {
                        break;
                    }
                    balance -= 1;
                }
                TokenKind::Semi | TokenKind::Comma if balance == 0 => break,
                _ => {}
            }
            self.bump();
        }
        self.finish();
    }

    // ---- Errors.

    fn current_span(&self) -> (usize, usize) {
        match self.significant.get(self.pos) {
            Some(&i) => (self.tokens[i].start, self.tokens[i].end),
            None => (self.text.len(), self.text.len()),
        }
    }

    /// Where a missing token goes: just after the previous significant token.
    fn insertion_point(&self) -> usize {
        match self
            .pos
            .checked_sub(1)
            .and_then(|p| self.significant.get(p))
        {
            Some(&i) => self.tokens[i].end,
            None => self.current_span().0,
        }
    }

    /// The current token as the message shows it.
    fn found(&self) -> String {
        if self.at_eof() {
            return "the end of the file".to_owned();
        }
        let text = self.text_at(self.pos);
        let short: String = text.chars().take(24).collect();
        let ellipsis = if short.len() < text.len() { "..." } else { "" };
        format!("`{short}{ellipsis}`")
    }

    /// Records a diagnostic unless one was already reported at this token.
    fn report(&mut self, diagnostic: Diagnostic) {
        if self.last_error == Some(self.pos) {
            return;
        }
        self.last_error = Some(self.pos);
        self.diagnostics.push(diagnostic);
    }

    fn diagnostic(
        &self,
        info: &ErrorInfo,
        args: &[(&str, String)],
        start: usize,
        end: usize,
    ) -> Diagnostic {
        Diagnostic::new(info, args).with_span(Span::new(self.file, start, end))
    }

    /// Reports that `what` is missing here.
    fn expected(&mut self, what: &str) {
        let at = self.insertion_point();
        let found = self.found();
        let mut d = self.diagnostic(
            &EXPECTED,
            &[("expected", what.to_owned()), ("found", found)],
            at,
            at,
        );
        if let Some(token) = what.strip_prefix('`').and_then(|w| w.strip_suffix('`')) {
            if matches!(token, ";" | ")" | "]" | "}" | ">" | ":") {
                let fix = Fix::new(&format!("Insert `{token}`"), Applicability::Maybe)
                    .edit(Span::new(self.file, at, at), token);
                d = d.with_fix(fix);
            }
        }
        self.report(d);
    }

    /// Consumes `kind`, or reports it missing.
    fn expect(&mut self, kind: TokenKind, what: &str) -> bool {
        if self.eat(kind) {
            return true;
        }
        self.expected(what);
        false
    }

    /// Consumes the bracket that closes the one at significant position `open`; at the end of
    /// the input the error points at the opening bracket.
    fn expect_close(&mut self, kind: TokenKind, what: &str, open: usize) {
        if self.eat(kind) {
            return;
        }
        if self.at_eof() {
            if let Some(&i) = self.significant.get(open) {
                let token = self.tokens[i];
                let text = self.text_at(open).to_owned();
                let d = self.diagnostic(
                    &UNCLOSED,
                    &[("open", format!("`{text}`"))],
                    token.start,
                    token.end,
                );
                self.report(d);
                return;
            }
        }
        self.expected(what);
    }

    /// Reports the current token as out of place and skips to a point where parsing can go on:
    /// past a `;`, or before a `}` or the start of a declaration or statement (brackets in
    /// between are skipped whole). At least one token is consumed.
    fn skip_unexpected(&mut self, place: &str) {
        let found = self.found();
        let (start, end) = self.current_span();
        let d = self.diagnostic(
            &UNEXPECTED,
            &[("found", found), ("place", place.to_owned())],
            start,
            end,
        );
        self.report(d);
        self.start(NodeKind::Error);
        let mut balance = 0_usize;
        let mut first = true;
        loop {
            let kind = self.nth(0);
            if kind == TokenKind::Eof {
                break;
            }
            if balance == 0
                && !first
                && (kind == TokenKind::RBrace || starts_item_or_statement(kind))
            {
                break;
            }
            match kind {
                TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => balance += 1,
                TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                    balance = balance.saturating_sub(1);
                }
                _ => {}
            }
            self.bump();
            first = false;
            if balance == 0 && kind == TokenKind::Semi {
                break;
            }
        }
        self.finish();
    }
}

/// A reserved word that only starts a declaration or a statement (a recovery point).
pub(super) fn starts_item_or_statement(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Class
            | TokenKind::Interface
            | TokenKind::Enum
            | TokenKind::Namespace
            | TokenKind::Funcdef
            | TokenKind::Typedef
            | TokenKind::Import
            | TokenKind::Mixin
            | TokenKind::If
            | TokenKind::For
            | TokenKind::While
            | TokenKind::Do
            | TokenKind::Switch
            | TokenKind::Return
            | TokenKind::Break
            | TokenKind::Continue
            | TokenKind::Try
    )
}
