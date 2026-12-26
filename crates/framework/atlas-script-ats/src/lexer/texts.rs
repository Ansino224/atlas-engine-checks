//! Texts: escapes, doubled braces and the values between two braces (grammar section 2).

use atlas_core::Applicability;

use super::Lexer;
use crate::errors::{BAD_ESCAPE, BAD_FORMAT, LONE_BRACE, UNKNOWN_CHARACTER, UNTERMINATED_TEXT};
use crate::token::TokenKind as T;

impl Lexer<'_> {
    /// A text from its first quote to its last, as one token or, with values inside, as its pieces
    /// with the tokens of the values between them. It ends at the end of the line in any case.
    pub(super) fn string(&mut self) {
        let start = self.at;
        let mut piece = start;
        self.at += 1;
        loop {
            let rest = self.rest_of_line();
            self.at += rest.find(['"', '\\', '{', '}']).unwrap_or(rest.len());
            let whole = piece == start;
            let rest = self.rest_of_line();
            match rest.chars().next() {
                Some('"') => {
                    self.at += 1;
                    self.push(if whole { T::Text } else { T::TextClose }, piece);
                    return;
                }
                Some('\\') if rest.len() > 1 => self.escape(),
                Some('{') if !rest.starts_with("{{") => {
                    self.at += 1;
                    self.push(if whole { T::TextOpen } else { T::TextMid }, piece);
                    if !self.value() {
                        return;
                    }
                    piece = self.at;
                    self.at += 1;
                }
                Some('}') if !rest.starts_with("}}") => {
                    self.lone_brace(self.at);
                    self.at += 1;
                }
                Some('{' | '}') => self.at += 2,
                _ => {
                    self.at += rest.len();
                    self.push(if whole { T::Text } else { T::TextClose }, piece);
                    let d = self.diagnostic(&UNTERMINATED_TEXT, &[], start, start + 1);
                    let fix = self.fix(
                        "Close it at the end of the line",
                        Applicability::Maybe,
                        self.at,
                        self.at,
                        "\"",
                    );
                    self.report(d.with_fix(fix));
                    return;
                }
            }
        }
    }

    fn escape(&mut self) {
        let start = self.at;
        let rest = &self.rest_of_line()[1..];
        let len = match rest.chars().next() {
            Some('n' | 't' | '"' | '\\') => {
                self.at += 2;
                return;
            }
            Some('u') => {
                let digits = rest
                    .strip_prefix("u{")
                    .and_then(|r| r.split_once('}'))
                    .map(|(d, _)| d);
                let hex = |d: &str| !d.is_empty() && d.bytes().all(|b| b.is_ascii_hexdigit());
                match digits.filter(|d| hex(d)) {
                    Some(d) => {
                        let len = "\\u{}".len() + d.len();
                        if u32::from_str_radix(d, 16)
                            .ok()
                            .and_then(char::from_u32)
                            .is_some()
                        {
                            self.at += len;
                            return;
                        }
                        len
                    }
                    None if rest.starts_with("u{}") => "\\u{}".len(),
                    None => "\\u".len(),
                }
            }
            other => 1 + other.map_or(0, char::len_utf8),
        };
        self.at += len;
        let escape = &self.text[start..self.at];
        let d = self.diagnostic(
            &BAD_ESCAPE,
            &[("escape", format!("`{escape}`"))],
            start,
            self.at,
        );
        self.report(d);
    }

    /// The tokens of a value, up to the `}` that ends it. `false` when the text ends before.
    fn value(&mut self) -> bool {
        let brace = self.at - 1;
        let outside = std::mem::take(&mut self.brackets);
        let counts = std::mem::take(&mut self.counts);
        let mut ended = false;
        while let Some(c) = self.rest_of_line().chars().next() {
            let inner = self.brackets.iter().any(|open| open.kind == T::LBrace);
            match c {
                '}' if !inner => {
                    ended = true;
                    break;
                }
                '"' => {
                    self.at += 1;
                    self.push(T::TextClose, self.at - 1);
                    break;
                }
                ':' if self.brackets.is_empty() => self.how_to_write(),
                '#' => {
                    self.at += 1;
                    self.push(T::Bad, self.at - 1);
                    let sign = ("character", "`#` in a value".to_owned());
                    let d = self.diagnostic(&UNKNOWN_CHARACTER, &[sign], self.at - 1, self.at);
                    self.report(d);
                }
                _ => self.token(),
            }
        }
        self.brackets = outside;
        self.counts = counts;
        if !ended {
            self.lone_brace(brace);
        }
        ended
    }

    fn lone_brace(&mut self, at: usize) {
        let sign = &self.text[at..=at];
        let twice = sign.repeat(2);
        let fix = self.fix(
            &format!("Write `{twice}` to show a brace"),
            Applicability::Maybe,
            at,
            at + 1,
            &twice,
        );
        let d = self.diagnostic(&LONE_BRACE, &[("brace", format!("`{sign}`"))], at, at + 1);
        self.report(d.with_fix(fix));
    }

    /// `:.2`, from the colon to the end of the value.
    fn how_to_write(&mut self) {
        let start = self.at;
        let rest = self.rest_of_line();
        self.at += rest.find(['}', '"']).unwrap_or(rest.len());
        self.push(T::Format, start);
        let text = &self.text[start..self.at];
        let form = text[1..].strip_prefix('+').unwrap_or(&text[1..]);
        let (width, digits) = form
            .split_once('.')
            .map_or((form, None), |(w, d)| (w, Some(d)));
        let number = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
        let good =
            text.len() > 1 && number(width) && digits.is_none_or(|d| !d.is_empty() && number(d));
        if !good {
            let d = self.diagnostic(
                &BAD_FORMAT,
                &[("format", format!("`{text}`"))],
                start,
                self.at,
            );
            self.report(d);
        }
    }
}
