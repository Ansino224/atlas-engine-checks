//! The parser: tokens to a lossless tree, with recovery (grammar sections 3 to 6).
//!
//! Recursive descent, one function for each production. Every loop takes a token or stops, and
//! nesting is capped at [`crate::MAX_DEPTH`], so any input ends with a tree and coded messages.
//! One line of the text gives one message; after it the parser goes on with the next line, and
//! the lines under a broken head are read as if the head were right.

mod expressions;
mod items;
mod parts;
mod statements;
mod types;

use std::collections::BTreeSet;

use atlas_core::{Applicability, Diagnostic, ErrorInfo, Fix, Span};

use crate::errors::{EMPTY_BLOCK, EXPECTED, MISPLACED, NAME_CASE, RESERVED_NAME, TOO_DEEP};
use crate::lexer::{lex, STEP};
use crate::syntax::{Element, Node, NodeKind as N};
use crate::token::{Token, TokenKind as T};
use crate::MAX_DEPTH;

/// The tree of a text, the messages so far and the lines that have one.
pub(crate) struct Parsed {
    pub(crate) root: Node,
    pub(crate) said: Said,
}

pub(crate) fn parse(file: &str, text: &str, snippet: bool) -> Parsed {
    let lexed = lex(file, text);
    let significant = (0..lexed.tokens.len())
        .filter(|&i| !lexed.tokens[i].kind.is_trivia())
        .collect();
    let mut p = Parser {
        text,
        tokens: lexed.tokens,
        significant,
        pos: 0,
        emitted: 0,
        open: Vec::new(),
        children: Vec::new(),
        said: Said {
            file: file.to_owned(),
            diagnostics: lexed.diagnostics,
            bad: lexed.bad,
            lines: lexed.lines,
        },
        depth: 0,
        too_deep: false,
        level: 0,
        snippet,
    };
    p.file();
    p.pass_trivia(p.tokens.len());
    let children = std::mem::take(&mut p.children);
    Parsed {
        root: Node {
            kind: N::File,
            start: 0,
            end: text.len(),
            children,
        },
        said: p.said,
    }
}

/// The messages of a text: one for each of its lines at most.
pub(crate) struct Said {
    pub(crate) file: String,
    pub(crate) diagnostics: Vec<Diagnostic>,
    bad: BTreeSet<usize>,
    lines: Vec<usize>,
}

impl Said {
    /// The messages of a text that reads without errors.
    pub(crate) fn of(file: &str, text: &str) -> Self {
        let after = |(at, c)| (c == '\n').then_some(at + 1);
        Self {
            file: file.to_owned(),
            diagnostics: Vec::new(),
            bad: BTreeSet::new(),
            lines: std::iter::once(0)
                .chain(text.char_indices().filter_map(after))
                .collect(),
        }
    }

    pub(crate) fn line_of(&self, offset: usize) -> usize {
        self.lines
            .partition_point(|&start| start <= offset)
            .saturating_sub(1)
    }

    /// Adds a message about `from..to`, unless its line has one.
    pub(crate) fn say(
        &mut self,
        info: &ErrorInfo,
        args: &[(&str, String)],
        from: usize,
        to: usize,
    ) -> Option<&mut Diagnostic> {
        let line = self.line_of(from);
        if !self.bad.insert(line) {
            return None;
        }
        let span = Span::new(&self.file, from, to);
        self.diagnostics
            .push(Diagnostic::new(info, args).with_span(span));
        self.diagnostics.last_mut()
    }

    /// Adds a message whose fix writes `text` in place of `from..to`.
    pub(crate) fn fix(
        &self,
        title: &str,
        how: Applicability,
        from: usize,
        to: usize,
        text: &str,
    ) -> Fix {
        Fix::new(title, how).edit(Span::new(&self.file, from, to), text)
    }
}

/// A place among the children, to wrap what was read since in a node.
#[derive(Clone, Copy)]
struct Mark(usize);

struct Parser<'a> {
    text: &'a str,
    tokens: Vec<Token>,
    /// The tokens that are no trivia, as places in `tokens`.
    significant: Vec<usize>,
    /// The current one.
    pos: usize,
    /// The first token of `tokens` that is not in the tree yet.
    emitted: usize,
    /// The nodes that are open: kind and place of the first child.
    open: Vec<(N, usize)>,
    children: Vec<Element>,
    said: Said,
    depth: usize,
    too_deep: bool,
    /// How many blocks are open.
    level: usize,
    snippet: bool,
}

impl<'a> Parser<'a> {
    // ---- Looking.

    fn token(&self, ahead: usize) -> Token {
        let end = self.text.len();
        self.significant.get(self.pos + ahead).map_or(
            Token {
                kind: T::Eof,
                start: end,
                end,
            },
            |&i| self.tokens[i],
        )
    }

    fn nth(&self, ahead: usize) -> T {
        self.token(ahead).kind
    }

    fn at(&self, kind: T) -> bool {
        self.nth(0) == kind
    }

    fn at_end(&self) -> bool {
        matches!(self.nth(0), T::Newline | T::Dedent | T::Indent | T::Eof)
    }

    fn text_of(&self, ahead: usize) -> &'a str {
        let token = self.token(ahead);
        self.text.get(token.start..token.end).unwrap_or("")
    }

    /// A name with this text: a word that means something only in its place.
    fn at_name(&self, word: &str) -> bool {
        self.at(T::Name) && self.text_of(0) == word
    }

    /// The end of the last token taken.
    fn last_end(&self) -> usize {
        let last = self
            .pos
            .checked_sub(1)
            .and_then(|p| self.significant.get(p));
        last.map_or(0, |&i| self.tokens[i].end)
    }

    // ---- Building.

    fn pass_trivia(&mut self, end: usize) {
        while self.emitted < end {
            self.children
                .push(Element::Token(self.tokens[self.emitted]));
            self.emitted += 1;
        }
    }

    fn bump(&mut self) {
        if let Some(&i) = self.significant.get(self.pos) {
            self.pass_trivia(i + 1);
            self.pos += 1;
        }
    }

    fn eat(&mut self, kind: T) -> bool {
        let here = self.at(kind);
        if here {
            self.bump();
        }
        here
    }

    /// The place before the current token; the spaces and comments before it stay outside.
    fn mark(&mut self) -> Mark {
        if let Some(&i) = self.significant.get(self.pos) {
            self.pass_trivia(i);
        }
        Mark(self.children.len())
    }

    fn start(&mut self, kind: N) {
        let mark = self.mark();
        self.start_at(mark, kind);
    }

    fn start_at(&mut self, mark: Mark, kind: N) {
        self.open.push((kind, mark.0));
    }

    fn finish(&mut self) {
        let Some((kind, first)) = self.open.pop() else {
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
        self.children.push(Element::Node(Node {
            kind,
            start: children.first().map_or(here, Element::start),
            end: children.last().map_or(here, Element::end),
            children,
        }));
    }

    /// A node of one token.
    fn leaf(&mut self, kind: N) {
        self.start(kind);
        self.bump();
        self.finish();
    }

    /// The kind of the last node made, when nothing follows it.
    fn last_node(&self) -> Option<N> {
        match self.children.last() {
            Some(Element::Node(node)) => Some(node.kind),
            _ => None,
        }
    }

    // ---- Depth.

    /// One more level, or the message and the rest of the line passed over.
    fn enter(&mut self) -> bool {
        if self.depth < MAX_DEPTH {
            self.depth += 1;
            return true;
        }
        let here = self.token(0);
        if !self.too_deep {
            self.too_deep = true;
            let args = [("limit", MAX_DEPTH.to_string())];
            self.said.say(&TOO_DEEP, &args, here.start, here.end);
        }
        self.skip_line();
        false
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    // ---- Messages.

    /// The current token as a message shows it.
    fn found(&self) -> String {
        match self.nth(0) {
            T::Eof => "the end of the file".to_owned(),
            T::Newline => "the end of the line".to_owned(),
            T::Indent => "a deeper line".to_owned(),
            T::Dedent => "the end of the block".to_owned(),
            _ => {
                let text = self.text_of(0);
                let short: String = text.chars().take(24).collect();
                let more = if short.len() < text.len() { "..." } else { "" };
                format!("`{short}{more}`")
            }
        }
    }

    /// Something is missing here. A missing sign is offered as a fix.
    fn expected(&mut self, what: &str) {
        let here = self.token(0);
        // What is missing at the end of a line goes after its last token, not on the next line.
        let (from, to) = if self.at_end() {
            (self.last_end(), self.last_end())
        } else {
            (here.start, here.end)
        };
        let args = [("expected", what.to_owned()), ("found", self.found())];
        let at = self.last_end();
        let sign = match what {
            "`:`" => ":",
            "`)`" | "`,` or `)`" => ")",
            "`]`" | "`,` or `]`" => "]",
            "`}`" | "`,` or `}`" => "}",
            _ => "",
        };
        let fix = self.said.fix(
            &format!("Write `{sign}`"),
            Applicability::Maybe,
            at,
            at,
            sign,
        );
        let ends = self.at_end();
        if let Some(d) = self.said.say(&EXPECTED, &args, from, to) {
            if ends && !sign.is_empty() {
                d.fixes.push(fix);
            }
        }
    }

    /// The current token stands where it cannot.
    fn misplaced(&mut self, place: &str) {
        let here = self.token(0);
        let args = [("found", self.found()), ("place", place.to_owned())];
        self.said.say(&MISPLACED, &args, here.start, here.end);
    }

    fn expect(&mut self, kind: T, what: &str) -> bool {
        if self.eat(kind) {
            return true;
        }
        self.expected(what);
        false
    }

    /// A name that begins with a small letter; `what` it names is for the message.
    fn name(&mut self, what: &str) {
        self.named(T::Name, what);
    }

    /// A name that begins with a capital.
    fn capital(&mut self, what: &str) {
        self.named(T::Capital, what);
    }

    fn named(&mut self, kind: T, what: &str) {
        if self.eat(kind) {
            return;
        }
        let here = self.token(0);
        let text = self.text_of(0);
        if matches!(here.kind, T::Name | T::Capital) {
            let (letter, fixed) = recased(text, kind == T::Capital, what == "a constant");
            let args = [
                ("name", format!("`{text}`")),
                ("what", what.to_owned()),
                ("letter", letter.to_owned()),
            ];
            let title = format!("Write `{fixed}`");
            let fix = self
                .said
                .fix(&title, Applicability::Maybe, here.start, here.end, &fixed);
            if let Some(d) = self.said.say(&NAME_CASE, &args, here.start, here.end) {
                if fixed != text {
                    d.fixes.push(fix);
                }
            }
            self.bump();
        } else if here.kind.is_word() {
            let args = [("word", format!("`{text}`")), ("what", what.to_owned())];
            self.said.say(&RESERVED_NAME, &args, here.start, here.end);
            self.bump();
        } else {
            self.expected(&format!("the name of {what}"));
        }
    }

    // ---- Lines and blocks.

    /// Passes over the rest of the line, up to its end.
    fn skip_line(&mut self) {
        if self.at_end() {
            return;
        }
        self.start(N::Error);
        while !self.at_end() {
            self.bump();
        }
        self.finish();
    }

    /// The end of the line; what is left on it is a message and passed over.
    fn line_end(&mut self) {
        if !self.at_end() {
            self.expected("the end of the line");
            self.skip_line();
        }
        self.eat(T::Newline);
    }

    /// Lines until the block ends, each read by `line`. A deeper line that no head opened is read
    /// as a block of its own.
    fn lines(&mut self, line: fn(&mut Self)) {
        while !matches!(self.nth(0), T::Dedent | T::Eof) {
            let before = self.pos;
            if self.at(T::Indent) {
                self.stray_block();
            } else {
                line(self);
            }
            if self.pos == before {
                self.skip_line();
                self.eat(T::Newline);
            }
        }
    }

    /// A deeper line under a line that opens no block. The line before has the message, unless it
    /// only looks like the head of one.
    fn stray_block(&mut self) {
        let before = self
            .pos
            .checked_sub(2)
            .map(|p| self.tokens[self.significant[p]]);
        let (from, to) = before.map_or((0, 0), |t| (t.start, t.end));
        let args = [
            ("found", "a deeper line".to_owned()),
            ("place", "under a line that opens no block".to_owned()),
        ];
        self.said.say(&MISPLACED, &args, from, to);
        self.inside_block(Self::any_line);
    }

    /// The lines between `Indent` and `Dedent`.
    fn inside_block(&mut self, line: fn(&mut Self)) {
        self.start(N::Block);
        if self.enter() {
            self.bump();
            self.level += 1;
            self.lines(line);
            self.level -= 1;
            self.leave();
        } else {
            // Too deep: over the whole block.
            let mut open = 0_usize;
            loop {
                match self.nth(0) {
                    T::Indent => open += 1,
                    T::Dedent => open = open.saturating_sub(1),
                    T::Eof => break,
                    _ => {}
                }
                self.bump();
                if open == 0 {
                    break;
                }
            }
            self.finish();
            return;
        }
        self.eat(T::Dedent);
        self.finish();
    }

    /// The colon of a head and what stands under it. `line` reads each line; `short` reads the one
    /// statement that may stand on the line of the colon, where the grammar has that.
    fn block(&mut self, line: fn(&mut Self), short: Option<fn(&mut Self)>) {
        if !self.expect(T::Colon, "`:`") {
            self.skip_line();
        } else if !self.at(T::Newline) {
            let colon = self.last_end();
            if self.at_end() {
                self.empty_block(colon);
                return;
            }
            self.start(N::Block);
            match short {
                Some(short) => short(self),
                None => self.expected("the end of the line"),
            }
            self.line_end();
            self.finish();
            return;
        }
        let colon = self.last_end();
        self.eat(T::Newline);
        if self.at(T::Indent) {
            self.inside_block(line);
        } else {
            self.empty_block(colon);
        }
    }

    fn empty_block(&mut self, colon: usize) {
        let text = format!("\n{}pass", " ".repeat((self.level + 1) * STEP));
        let fix = self
            .said
            .fix("Write `pass`", Applicability::Maybe, colon, colon, &text);
        let from = colon.saturating_sub(1);
        if let Some(d) = self.said.say(&EMPTY_BLOCK, &[], from, colon) {
            d.fixes.push(fix);
        }
    }

    // ---- Groups.

    /// A bracket, items with commas and the closing bracket, as a node; a last comma is allowed.
    fn group(&mut self, kind: N, some: bool, item: fn(&mut Self)) {
        self.start(kind);
        let close = self.nth(0).closer();
        self.bump();
        while some || !self.at(close) {
            let before = self.pos;
            item(self);
            if !self.eat(T::Comma) || self.at(close) || self.pos == before {
                break;
            }
        }
        self.close(close, true);
        self.finish();
    }

    /// The closing bracket. When something else is there, the tokens up to it are passed over.
    fn close(&mut self, close: T, list: bool) {
        if self.eat(close) {
            return;
        }
        self.expected(match (close, list) {
            (T::RParen, true) => "`,` or `)`",
            (T::RParen, false) => "`)`",
            (T::RBracket, true) => "`,` or `]`",
            (T::RBracket, false) => "`]`",
            (_, true) => "`,` or `}`",
            _ => "`}`",
        });
        if self.at_end() || matches!(self.nth(0), T::TextMid | T::TextClose | T::Format) {
            return;
        }
        self.start(N::Error);
        let mut open = 0_usize;
        while !self.at_end() && !matches!(self.nth(0), T::TextMid | T::TextClose | T::Format) {
            let kind = self.nth(0);
            if kind.opens() {
                open += 1;
            } else if kind.closes() {
                if open == 0 {
                    break;
                }
                open -= 1;
            }
            self.bump();
        }
        self.finish();
        self.eat(close);
    }
}

/// The name with the first letter that its place asks for, and that letter for the message.
fn recased(name: &str, capital: bool, constant: bool) -> (&'static str, String) {
    if constant {
        return ("a capital", name.to_uppercase());
    }
    let mut letters = name.chars();
    let first = letters.next();
    let rest = letters.as_str();
    if capital {
        let first: String = first
            .map(char::to_uppercase)
            .into_iter()
            .flatten()
            .collect();
        ("a capital", first + rest)
    } else {
        let first: String = first
            .map(char::to_lowercase)
            .into_iter()
            .flatten()
            .collect();
        ("a small letter", first + rest)
    }
}
