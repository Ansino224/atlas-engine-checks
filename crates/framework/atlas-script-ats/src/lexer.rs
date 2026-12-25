//! The lexer (grammar section 2): text to tokens, trivia included, with the lines and the blocks.
//!
//! It never stops at an error: the bad piece becomes a token and reading goes on. One line of the
//! text gives one message at most, and the lines that have one are handed to the parser, which
//! says nothing more about them.

mod indent;
mod numbers;
mod texts;
mod words;

use std::collections::BTreeSet;

use atlas_core::{Applicability, Diagnostic, ErrorInfo, Fix, Span};

use crate::errors::{BAD_HEADER, LOOSE_DOC, UNCLOSED, UNKNOWN_EDITION};
use crate::token::{Token, TokenKind as T};
use crate::EDITION;

pub(crate) use indent::{columns, STEP};

/// The first line of a file.
pub(crate) const HEADER: &str = "#! atlas script 1"; // fixed: grammar section 2
const HEADER_START: &str = "#! atlas script "; // fixed: the header without its edition

/// The tokens of a text and what the lexer said about it.
pub(crate) struct Lexed {
    /// Every token in order; their texts joined give the text back.
    pub(crate) tokens: Vec<Token>,
    pub(crate) diagnostics: Vec<Diagnostic>,
    /// The lines, from 0, that already have a message.
    pub(crate) bad: BTreeSet<usize>,
    /// Where each line starts.
    pub(crate) lines: Vec<usize>,
}

pub(crate) fn lex(file: &str, text: &str) -> Lexed {
    let mut lexer = Lexer {
        file,
        text,
        at: 0,
        brackets: Vec::new(),
        counts: [0; 3],
        last: None,
        after_attribute: false,
        line_first: 0,
        colon: false,
        indent: indent::Indent::new(),
        out: Lexed {
            tokens: Vec::new(),
            diagnostics: Vec::new(),
            bad: BTreeSet::new(),
            lines: std::iter::once(0)
                .chain(text.match_indices('\n').map(|(i, _)| i + 1))
                .collect(),
        },
    };
    lexer.run();
    lexer.out
}

struct Lexer<'a> {
    file: &'a str,
    text: &'a str,
    at: usize,
    /// The brackets that are open: their kind, place and whether they belong to an attribute.
    brackets: Vec<Open>,
    /// How many of them are `(`, `[` and `{`.
    counts: [usize; 3],
    /// The last token that is no trivia.
    last: Option<usize>,
    /// The last token ends an attribute, so a name may follow it inside brackets.
    after_attribute: bool,
    /// The token that begins the current line of code.
    line_first: usize,
    /// The current line of code has a colon outside brackets.
    colon: bool,
    indent: indent::Indent,
    out: Lexed,
}

#[derive(Clone, Copy)]
struct Open {
    kind: T,
    at: usize,
    of_attribute: bool,
}

impl<'a> Lexer<'a> {
    // ---- The text.

    fn rest(&self) -> &'a str {
        self.text.get(self.at..).unwrap_or("")
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    /// Passes the characters that `take` accepts.
    fn skip_while(&mut self, take: impl Fn(char) -> bool) {
        let rest = self.rest();
        self.at += rest.find(|c| !take(c)).unwrap_or(rest.len());
    }

    /// The length of the line break here: 2 for `\r\n`, 1 for `\n`, 0 for anything else.
    fn break_here(&self) -> usize {
        let rest = self.rest();
        if rest.starts_with("\r\n") {
            2
        } else {
            usize::from(rest.starts_with('\n'))
        }
    }

    /// The text from here to the end of the line, without the line break.
    fn rest_of_line(&self) -> &'a str {
        // From the table of lines: a long line is not searched again for each of its tokens.
        let next = self.out.lines.partition_point(|&start| start <= self.at);
        let end = self
            .out
            .lines
            .get(next)
            .map_or(self.text.len(), |start| start - 1);
        let line = self.text.get(self.at..end).unwrap_or("");
        line.strip_suffix('\r').unwrap_or(line)
    }

    // ---- Tokens and messages.

    fn push(&mut self, kind: T, start: usize) {
        if !kind.is_trivia() {
            self.last = Some(self.out.tokens.len());
        }
        self.out.tokens.push(Token {
            kind,
            start,
            end: self.at,
        });
    }

    fn line_of(&self, offset: usize) -> usize {
        self.out.lines.partition_point(|&start| start <= offset) - 1
    }

    fn diagnostic(
        &self,
        info: &ErrorInfo,
        args: &[(&str, String)],
        from: usize,
        to: usize,
    ) -> Diagnostic {
        Diagnostic::new(info, args).with_span(Span::new(self.file, from, to))
    }

    /// Records a message, unless its line has one.
    fn report(&mut self, diagnostic: Diagnostic) {
        let line = self.line_of(diagnostic.span.as_ref().map_or(self.at, |span| span.start));
        if self.out.bad.insert(line) {
            self.out.diagnostics.push(diagnostic);
        }
    }

    fn fix(&self, title: &str, how: Applicability, from: usize, to: usize, text: &str) -> Fix {
        Fix::new(title, how).edit(Span::new(self.file, from, to), text)
    }

    // ---- Lines.

    fn run(&mut self) {
        if self.rest().starts_with('\u{feff}') {
            self.at += '\u{feff}'.len_utf8();
            self.push(T::Space, 0);
        }
        if self.rest().starts_with("#!") {
            self.header();
        }
        while self.at < self.text.len() {
            self.line();
        }
        if !self.brackets.is_empty() {
            self.left_open();
        }
        if self
            .last
            .is_some_and(|i| self.out.tokens[i].kind != T::Newline)
        {
            self.push(T::Newline, self.at);
        }
        for _ in 0..self.indent.close_all() {
            self.push(T::Dedent, self.at);
        }
        let diagnostics = self.indent.messages(self.file);
        self.out.diagnostics.extend(diagnostics);
    }

    /// One line of the text, from its first space to its line break.
    fn line(&mut self) {
        let start = self.at;
        self.skip_while(|c| c == ' ' || c == '\t');
        if self.at > start {
            self.push(T::Space, start);
        }
        if self.at == self.text.len() {
            return;
        }
        if self.break_here() > 0 {
            self.line_break();
            return;
        }
        if self.rest().starts_with('#')
            && (!self.brackets.is_empty() || !self.rest().starts_with("##"))
        {
            self.comment(!self.brackets.is_empty());
            self.line_break();
            return;
        }
        if !self.brackets.is_empty() && self.begins_a_line(self.at - start) {
            self.left_open();
        }
        if self.brackets.is_empty() {
            self.begin_code(start);
        }
        if self.brackets.is_empty() && self.rest().starts_with("##") {
            let doc = self.at;
            self.at += self.rest_of_line().trim_end().len();
            self.push(T::Doc, doc);
        }
        while self.at < self.text.len() && self.break_here() == 0 {
            self.token();
        }
        self.line_break();
    }

    /// The level of the line of code that begins here, whose spaces start at `start`.
    fn begin_code(&mut self, start: usize) {
        let opens = self.last_line_opens();
        let change = self.indent.begin(self.text, start, self.at, opens);
        match change {
            indent::Change::Deeper => self.push(T::Indent, self.at),
            indent::Change::Closes(blocks) => {
                for _ in 0..blocks {
                    self.push(T::Dedent, self.at);
                }
            }
        }
        self.line_first = self.out.tokens.len();
        self.colon = false;
    }

    /// The line break here, or nothing at the end of the text. It ends a line of code when one is
    /// open and no bracket is.
    fn line_break(&mut self) {
        let start = self.at;
        self.at += self.break_here();
        if self.at == start {
            return;
        }
        let in_code = self
            .last
            .is_some_and(|i| !self.out.tokens[i].kind.is_layout());
        let ends = in_code && self.brackets.is_empty();
        self.push(if ends { T::Newline } else { T::LineBreak }, start);
    }

    /// Whether the line of code before this place opens a block: it ends with a colon, or it
    /// begins as a block does and its colon is missing (the parser says that).
    fn last_line_opens(&self) -> bool {
        let line = self.out.tokens.get(self.line_first..).unwrap_or(&[]);
        let mut code = line
            .iter()
            .filter(|t| !t.kind.is_trivia() && !t.kind.is_layout());
        let Some(last) = code.clone().next_back() else {
            return false;
        };
        let first = code.find(|t| t.kind != T::Pub);
        last.kind == T::Colon
            || !self.colon
                && first.is_some_and(|t| words::opens_a_block(t.kind, &self.text[t.start..t.end]))
    }

    // ---- The first line and comments.

    fn header(&mut self) {
        let start = self.at;
        let line = self.rest_of_line();
        let own = line[2..]
            .find('#')
            .map_or(line, |i| &line[..i + 2])
            .trim_end();
        self.at += own.len();
        self.push(T::Header, start);
        let edition = own
            .strip_prefix(HEADER_START)
            .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if edition.is_none() {
            let fix = self.fix(
                "Write the first line",
                Applicability::Safe,
                start,
                self.at,
                HEADER,
            );
            let d = self
                .diagnostic(&BAD_HEADER, &[], start, self.at)
                .with_fix(fix);
            self.report(d);
        } else if edition.is_some_and(|n| n.parse() != Ok(EDITION)) {
            let args = [
                ("edition", edition.unwrap_or("").to_owned()),
                ("known", EDITION.to_string()),
            ];
            let d = self.diagnostic(&UNKNOWN_EDITION, &args, start, self.at);
            self.report(d);
        }
        while self.at < self.text.len() && self.break_here() == 0 {
            self.token();
        }
        self.line_break();
    }

    /// `#` to the end of the line. `loose` is a comment where `##` describes nothing.
    fn comment(&mut self, loose: bool) {
        let start = self.at;
        let text = self.rest_of_line().trim_end();
        self.at += text.len();
        self.push(T::Comment, start);
        if text.starts_with(HEADER_START) {
            let d = self.diagnostic(&BAD_HEADER, &[], start, self.at);
            self.report(d);
        } else if loose && text.starts_with("##") {
            let marks = text.len() - text.trim_start_matches('#').len();
            let fix = self.fix(
                "Make it a plain comment",
                Applicability::Safe,
                start,
                start + marks,
                "#",
            );
            let d = self
                .diagnostic(&LOOSE_DOC, &[], start, self.at)
                .with_fix(fix);
            self.report(d);
        }
        let spaces = self.at;
        self.at += self.rest_of_line().len();
        if self.at > spaces {
            self.push(T::Space, spaces);
        }
    }

    // ---- Brackets.

    /// Notes the opening bracket just pushed.
    fn open(&mut self, kind: T, at: usize) {
        let before = self.out.tokens.len().checked_sub(3);
        let of_attribute = kind == T::LParen
            && before.is_some_and(|i| {
                self.out.tokens[i].kind == T::At && self.out.tokens[i + 1].kind.is_word()
            });
        self.counts[place(kind)] += 1;
        self.brackets.push(Open {
            kind,
            at,
            of_attribute,
        });
    }

    /// Closes the nearest bracket of this kind and those left open inside it; the parser says
    /// what is wrong when they do not match.
    fn close(&mut self, kind: T) {
        while self.counts[place(kind)] > 0 {
            let Some(open) = self.brackets.pop() else {
                return;
            };
            self.counts[place(open.kind)] -= 1;
            if open.kind.closer() == kind {
                self.after_attribute = open.of_attribute;
                return;
            }
        }
    }

    /// Whether the line here, inside brackets and with `spaces` before it, can only be a new line
    /// of code: the bracket before it was left open. Without this one missing `)` would take the
    /// rest of the file.
    fn begins_a_line(&self, spaces: usize) -> bool {
        let line = self.rest_of_line();
        let last = self.last;
        let after = |back: usize| {
            last.and_then(|i| i.checked_sub(back))
                .map(|i| self.out.tokens[i].kind)
        };
        let in_attribute = self.after_attribute || after(1) == Some(T::At);
        words::begins_a_statement(line, spaces)
            || !in_attribute
                && after(0).is_some_and(words::ends_a_value)
                && words::begins_a_value(line)
    }

    /// The brackets still open are closed where the code before this place ended, with a message
    /// at the innermost one.
    fn left_open(&mut self) {
        let Some(open) = self.brackets.last().copied() else {
            return;
        };
        let last = self.last;
        let end = last.map_or(open.at + 1, |i| self.out.tokens[i].end);
        let closers: String = self
            .brackets
            .iter()
            .rev()
            .map(|b| match b.kind {
                T::LParen => ')',
                T::LBracket => ']',
                _ => '}',
            })
            .collect();
        let sign = self.text.get(open.at..=open.at).unwrap_or("");
        let fix = self.fix(
            "Close it at the end of the line",
            Applicability::Maybe,
            end,
            end,
            &closers,
        );
        let d = self
            .diagnostic(
                &UNCLOSED,
                &[("open", format!("`{sign}`"))],
                open.at,
                open.at + 1,
            )
            .with_fix(fix);
        self.report(d);
        let line = self.line_of(end.saturating_sub(1));
        self.out.bad.insert(line);
        self.forget_brackets();
        let from = last.map_or(0, |i| i + 1);
        let ends = (from..self.out.tokens.len()).find(|&i| self.out.tokens[i].kind == T::LineBreak);
        if let Some(i) = ends {
            self.out.tokens[i].kind = T::Newline;
            self.last = Some(i);
        }
    }

    fn forget_brackets(&mut self) {
        self.brackets.clear();
        self.counts = [0; 3];
    }

    // ---- One token.

    fn token(&mut self) {
        let start = self.at;
        let Some(c) = self.peek() else {
            return;
        };
        let attribute_before = self.after_attribute;
        self.after_attribute = false;
        match c {
            ' ' | '\t' => {
                self.after_attribute = attribute_before;
                self.skip_while(|c| c == ' ' || c == '\t');
                self.push(T::Space, start);
            }
            '#' => {
                self.after_attribute = attribute_before;
                self.comment(true);
            }
            '"' => self.string(),
            '0'..='9' => self.number(),
            '.' if self.rest()[1..].starts_with(|c: char| c.is_ascii_digit()) => self.number(),
            c if crate::letters::begins_name(c) => self.word(),
            _ => self.sign(c),
        }
    }
}

/// The place of a bracket, open or closed, in [`Lexer::counts`].
fn place(kind: T) -> usize {
    match kind {
        T::LParen | T::RParen => 0,
        T::LBracket | T::RBracket => 1,
        _ => 2,
    }
}
