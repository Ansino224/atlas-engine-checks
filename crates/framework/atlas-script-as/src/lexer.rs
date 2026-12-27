//! The lexer (grammar section 2): bytes to tokens, trivia included, with coded errors. It never
//! stops at an error: the bad piece becomes a token (so the output stays lossless) and lexing
//! continues with the next character.

use atlas_core::{Diagnostic, ErrorInfo, Span};

use crate::errors::{BAD_NUMBER, UNKNOWN_CHARACTER, UNTERMINATED_COMMENT, UNTERMINATED_STRING};
use crate::token::{keyword, Token, TokenKind, PUNCTUATION};

/// The tokens of a text and the lexer's diagnostics.
#[derive(Clone, Debug, PartialEq)]
pub struct Lexed {
    /// Every token in order, trivia included; their texts joined give back the input.
    pub tokens: Vec<Token>,
    /// Lexer errors (`ATL-LANG-0001` to `0004`), in source order.
    pub diagnostics: Vec<Diagnostic>,
}

/// Splits `text` (of `file`, used in spans) into tokens.
#[must_use]
pub fn lex(file: &str, text: &str) -> Lexed {
    let mut lexer = Lexer {
        file,
        text,
        bytes: text.as_bytes(),
        at: 0,
        out: Lexed {
            tokens: Vec::new(),
            diagnostics: Vec::new(),
        },
    };
    while lexer.at < text.len() {
        let start = lexer.at;
        let kind = lexer.next_token();
        lexer.out.tokens.push(Token {
            kind,
            start,
            end: lexer.at,
        });
    }
    lexer.out
}

struct Lexer<'a> {
    file: &'a str,
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
    out: Lexed,
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

impl Lexer<'_> {
    fn peek(&self, offset: usize) -> u8 {
        self.bytes.get(self.at + offset).copied().unwrap_or(0)
    }

    fn report(&mut self, info: &ErrorInfo, start: usize, end: usize, args: &[(&str, String)]) {
        self.out
            .diagnostics
            .push(Diagnostic::new(info, args).with_span(Span::new(self.file, start, end)));
    }

    fn next_token(&mut self) -> TokenKind {
        let start = self.at;
        let b = self.peek(0);
        match b {
            b' ' | b'\t' | b'\r' | b'\n' => {
                while matches!(self.peek(0), b' ' | b'\t' | b'\r' | b'\n') {
                    self.at += 1;
                }
                TokenKind::Whitespace
            }
            b'/' if self.peek(1) == b'/' => {
                self.at = self.text[start..]
                    .find('\n')
                    .map_or(self.text.len(), |i| start + i);
                // A comment ends before its line break; a `\r` before it is whitespace.
                if self.at > start + 2 && self.bytes[self.at - 1] == b'\r' {
                    self.at -= 1;
                }
                TokenKind::LineComment
            }
            b'/' if self.peek(1) == b'*' => {
                if let Some(i) = self.text[start + 2..].find("*/") {
                    self.at = start + 2 + i + 2;
                } else {
                    self.at = self.text.len();
                    self.report(&UNTERMINATED_COMMENT, start, self.at, &[]);
                }
                TokenKind::BlockComment
            }
            b'"' if self.peek(1) == b'"' && self.peek(2) == b'"' => {
                if let Some(i) = self.text[start + 3..].find("\"\"\"") {
                    self.at = start + 3 + i + 3;
                } else {
                    self.at = self.text.len();
                    let quote = ("quote", "\"\"\"".to_owned());
                    self.report(&UNTERMINATED_STRING, start, self.at, &[quote]);
                }
                TokenKind::String
            }
            b'"' | b'\'' => {
                self.string(b);
                TokenKind::String
            }
            b'0'..=b'9' => {
                self.number();
                TokenKind::Number
            }
            b'.' if self.peek(1).is_ascii_digit() => {
                self.number();
                TokenKind::Number
            }
            b if is_ident_start(b) => {
                while is_ident_char(self.peek(0)) {
                    self.at += 1;
                }
                keyword(&self.text[start..self.at]).unwrap_or(TokenKind::Ident)
            }
            b'!' if self.text[start..].starts_with("!is") && !is_ident_char(self.peek(3)) => {
                self.at += 3;
                TokenKind::NotIs
            }
            _ => self.punctuation(),
        }
    }

    fn string(&mut self, quote: u8) {
        let start = self.at;
        self.at += 1;
        while self.at < self.bytes.len() {
            match self.bytes[self.at] {
                b'\\' if self.at + 1 < self.bytes.len() && self.peek(1) != b'\n' => self.at += 2,
                b'\n' => break,
                b if b == quote => {
                    self.at += 1;
                    return;
                }
                _ => self.at += 1,
            }
        }
        // Unterminated: the token ends at the line break (an ASCII byte, so on a boundary),
        // without a `\r` before it.
        if self.at > start + 1 && self.bytes[self.at - 1] == b'\r' {
            self.at -= 1;
        }
        let quote = ("quote", char::from(quote).to_string());
        self.report(&UNTERMINATED_STRING, start, self.at, &[quote]);
    }

    fn number(&mut self) {
        let start = self.at;
        let radix = match (self.peek(0), self.peek(1).to_ascii_lowercase()) {
            (b'0', b'x') => Some(16),
            (b'0', b'b') => Some(2),
            (b'0', b'o') => Some(8),
            (b'0', b'd') => Some(10),
            _ => None,
        };
        let valid = if let Some(radix) = radix {
            self.at += 2;
            let digits = self.at;
            while char::from(self.peek(0)).is_digit(radix) {
                self.at += 1;
            }
            self.at > digits
        } else {
            while self.peek(0).is_ascii_digit() {
                self.at += 1;
            }
            if self.peek(0) == b'.' {
                self.at += 1;
                while self.peek(0).is_ascii_digit() {
                    self.at += 1;
                }
            }
            let mut valid = true;
            if matches!(self.peek(0), b'e' | b'E') {
                self.at += 1;
                if matches!(self.peek(0), b'+' | b'-') {
                    self.at += 1;
                }
                let digits = self.at;
                while self.peek(0).is_ascii_digit() {
                    self.at += 1;
                }
                valid = self.at > digits;
            }
            if matches!(self.peek(0), b'f' | b'F') {
                self.at += 1;
            }
            valid
        };
        // Letters or digits glued to the number belong to it and make it malformed (`0x1g`, `12ab`).
        let glued = is_ident_char(self.peek(0));
        while is_ident_char(self.peek(0)) {
            self.at += 1;
        }
        if !valid || glued {
            let text = ("text", self.text[start..self.at].to_owned());
            self.report(&BAD_NUMBER, start, self.at, &[text]);
        }
    }

    fn punctuation(&mut self) -> TokenKind {
        let start = self.at;
        let rest = &self.text[start..];
        if let Some((text, kind)) = PUNCTUATION.iter().find(|(p, _)| rest.starts_with(p)) {
            self.at += text.len();
            return *kind;
        }
        let length = rest.chars().next().map_or(1, char::len_utf8);
        self.at += length;
        let character = ("character", format!("`{}`", &rest[..length]));
        self.report(&UNKNOWN_CHARACTER, start, self.at, &[character]);
        TokenKind::Unknown
    }
}
