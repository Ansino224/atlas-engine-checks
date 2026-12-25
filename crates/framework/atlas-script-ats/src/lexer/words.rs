//! Words and signs, the signs of other languages, and what the first word of a line says.

use atlas_core::Applicability;

use super::Lexer;
use crate::errors::{OTHER_SIGN, SPLIT_LETTER, UNKNOWN_CHARACTER};
use crate::letters::{begins_name, continues_name, is_accent, join_accents};
use crate::token::{reserved, TokenKind as T, SIGNS};

/// Signs that people bring from other languages: the sign, what to do instead, what the fix
/// writes in its place (nothing when there is no single answer) and how the parser reads it.
const OTHER_SIGNS: [(&str, &str, &str, T); 12] = [
    ("&&", "write `and`", "and", T::And),
    ("||", "write `or`", "or", T::Or),
    ("++", "write `+= 1`", "+= 1", T::Bad),
    ("**", "write `pow(x, 3)`", "", T::Bad),
    ("=>", "write `:`", ":", T::Colon),
    (":=", "write `=`", "=", T::Assign),
    ("::", "write `.`", ".", T::Dot),
    ("<>", "write `!=`", "!=", T::NotEqual),
    ("!", "write `not`", "not ", T::Not),
    (";", "a line ends by itself", "", T::Bad),
    ("?", "say what to do with `else`", "", T::Bad),
    ("&", "write `x.bit_and(y)`", "", T::Bad),
]; // fixed: language page sections 7.1 and 15

/// Quotes other than `"`: the one that opens and the one that closes.
const OTHER_QUOTES: [(char, char); 3] = [
    ('\'', '\''),
    ('\u{201c}', '\u{201d}'),
    ('\u{2018}', '\u{2019}'),
]; // fixed: the quotes of keyboards and of text programs

impl Lexer<'_> {
    pub(super) fn word(&mut self) {
        let start = self.at;
        self.skip_while(continues_name);
        let text = &self.text[start..self.at];
        let kind = reserved(text).unwrap_or(if text.starts_with(char::is_uppercase) {
            T::Capital
        } else {
            T::Name
        });
        self.push(kind, start);
        if text.contains(is_accent) {
            let mut d = self.diagnostic(&SPLIT_LETTER, &[], start, self.at);
            if let Some(joined) = join_accents(text) {
                d = d.with_fix(self.fix(
                    "Write each letter as one character",
                    Applicability::Safe,
                    start,
                    self.at,
                    &joined,
                ));
            }
            self.report(d);
        }
    }

    pub(super) fn sign(&mut self, c: char) {
        let start = self.at;
        let rest = self.rest();
        if let Some((open, close)) = OTHER_QUOTES.iter().find(|(open, _)| *open == c) {
            let line = &self.rest_of_line()[open.len_utf8()..];
            if let Some((inside, _)) = line.split_once(*close) {
                self.other_quotes(inside, *open, *close);
                return;
            }
        }
        let own = SIGNS.iter().find(|(text, _)| rest.starts_with(text));
        let other = OTHER_SIGNS.iter().find(|(text, ..)| rest.starts_with(text));
        match (own, other) {
            // `!=` is ours, and so is `:` when `:=` is not meant.
            (Some((text, kind)), other)
                if other.is_none_or(|(sign, ..)| sign.len() <= text.len()) =>
            {
                self.at += text.len();
                self.push(*kind, start);
                if kind.opens() {
                    self.open(*kind, start);
                } else if kind.closes() {
                    self.close(*kind);
                }
                self.colon |= *kind == T::Colon && self.brackets.is_empty();
            }
            (_, Some((text, instead, write, kind))) => {
                self.at += text.len();
                self.push(*kind, start);
                let args = [
                    ("found", format!("`{text}`")),
                    ("instead", (*instead).to_owned()),
                ];
                let mut d = self.diagnostic(&OTHER_SIGN, &args, start, self.at);
                if !write.is_empty() || *text == ";" {
                    let title = if write.is_empty() {
                        "Remove it".to_owned()
                    } else {
                        format!("Write `{}`", write.trim_end())
                    };
                    d = d.with_fix(self.fix(&title, Applicability::Maybe, start, self.at, write));
                }
                self.report(d);
            }
            _ => self.unknown(c),
        }
    }

    fn other_quotes(&mut self, inside: &str, open: char, close: char) {
        let start = self.at;
        self.at += open.len_utf8() + inside.len() + close.len_utf8();
        self.push(T::Text, start);
        let args = [
            ("found", format!("`{open}`")),
            ("instead", "a text stands between two `\"`".to_owned()),
        ];
        let mut d = self.diagnostic(&OTHER_SIGN, &args, start, self.at);
        if !inside.contains(['"', '{', '}', '\\']) {
            let text = format!("\"{inside}\"");
            d = d.with_fix(self.fix(
                &format!("Write `{text}`"),
                Applicability::Safe,
                start,
                self.at,
                &text,
            ));
        }
        self.report(d);
    }

    fn unknown(&mut self, c: char) {
        let start = self.at;
        self.at += c.len_utf8();
        self.push(T::Bad, start);
        let shown = if c.is_control() || c.is_whitespace() || is_accent(c) {
            format!("The character U+{:04X}", u32::from(c))
        } else {
            format!("`{c}`")
        };
        let mut d = self.diagnostic(&UNKNOWN_CHARACTER, &[("character", shown)], start, self.at);
        if c.is_whitespace() {
            d = d.with_fix(self.fix("Write a space", Applicability::Safe, start, self.at, " "));
        }
        self.report(d);
    }
}

/// A line that begins with this token has a colon at its end and a block under it.
pub(super) fn opens_a_block(kind: T, text: &str) -> bool {
    matches!(
        kind,
        T::Component
            | T::Struct
            | T::Enum
            | T::Func
            | T::On
            | T::If
            | T::Elif
            | T::Else
            | T::While
            | T::For
            | T::Match
    ) || kind == T::Name
        && matches!(
            text,
            "system" | "interface" | "error" | "test" | "bench" | "tool" | "restart" | "queue"
        )
}

/// The token may be the last one of a value.
pub(super) fn ends_a_value(kind: T) -> bool {
    matches!(
        kind,
        T::Name
            | T::Capital
            | T::Int
            | T::Float
            | T::Duration
            | T::Angle
            | T::Text
            | T::TextClose
            | T::True
            | T::False
            | T::None
    ) || kind.closes()
}

/// The line begins with a value, or with an attribute: after another value it is a new line.
pub(super) fn begins_a_value(line: &str) -> bool {
    let word = first_word(line);
    if word.is_empty() {
        return line.starts_with(|c: char| c == '"' || c == '@' || c.is_ascii_digit());
    }
    !matches!(word, "and" | "or" | "not" | "in" | "is" | "then" | "else")
}

/// The line, inside brackets, begins as only a statement or a declaration does. `spaces` is what
/// it has before it.
pub(super) fn begins_a_statement(line: &str, spaces: usize) -> bool {
    let word = first_word(line);
    let after = line[word.len()..].trim_start();
    // `to: target` and `Turn: 3` are arguments.
    if word.is_empty() || after.starts_with([':', ',', ')']) {
        return false;
    }
    let apart = line.len() > word.len() + after.len();
    let named = apart && after.starts_with(|c: char| begins_name(c) || c == '"');
    match word {
        "let" | "const" | "component" | "struct" | "enum" | "on" | "return" | "while" | "for"
        | "pub" | "export" | "import" | "shared" | "emit" | "fail" | "stop" | "skip" | "pass"
        | "check" | "require" | "match" | "elif" | "wait" => true,
        "func" => named,
        "var" => after.contains('='),
        "if" => line
            .split('#')
            .next()
            .unwrap_or("")
            .trim_end()
            .ends_with(':'),
        "event" | "error" | "interface" | "system" | "test" | "bench" | "tool" => {
            named && spaces == 0
        }
        _ => false,
    }
}

fn first_word(line: &str) -> &str {
    if !line.starts_with(begins_name) {
        return "";
    }
    &line[..line.find(|c| !continues_name(c)).unwrap_or(line.len())]
}
