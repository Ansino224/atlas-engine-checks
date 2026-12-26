//! The reader of a console statement's words (quotes, escapes, `name=value`, `[..]` and
//! `{..}`), split from `line.rs` by size. Errors are `ATL-CMD-0017` with the byte in the line.

use atlas_core::{AtlasError, Result};

use crate::errors::LINE_SYNTAX;
use crate::line::{Atom, Word};
use crate::schema::MAX_DEPTH;
/// Reads the words of one statement.
pub(crate) struct Lexer<'a> {
    text: &'a str,
    chars: Vec<(usize, char)>,
    pos: usize,
    base: usize,
}

impl<'a> Lexer<'a> {
    pub(crate) fn new(text: &'a str, base: usize) -> Self {
        Self {
            text,
            chars: text.char_indices().collect(),
            pos: 0,
            base,
        }
    }

    pub(crate) fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).map(|&(_, c)| c)
    }

    fn peek_at(&self, pos: usize) -> Option<char> {
        self.chars.get(pos).map(|&(_, c)| c)
    }

    /// The byte offset in the whole line of the current character.
    fn at(&self) -> usize {
        self.base
            + self
                .chars
                .get(self.pos)
                .map_or(self.text.len(), |&(i, _)| i)
    }

    fn fail_at(at: usize, reason: &str) -> AtlasError {
        atlas_core::err!(LINE_SYNTAX, at = at, reason = reason)
    }

    fn fail(&self, reason: &str) -> AtlasError {
        Self::fail_at(self.at(), reason)
    }

    pub(crate) fn skip_space(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
    }

    pub(crate) fn skip_first_word(&mut self) {
        self.skip_space();
        while self.peek().is_some_and(|c| !c.is_whitespace()) {
            self.pos += 1;
        }
    }

    /// `name=value` or a positional value, followed by a space or the end.
    pub(crate) fn word(&mut self) -> Result<Word> {
        let name = self.field_name();
        let value = if matches!(self.peek(), Some('[' | '{')) {
            let group = self.group(1)?;
            if self.peek().is_some_and(|c| !c.is_whitespace()) {
                return Err(self.fail("expected a space after the closing bracket"));
            }
            group
        } else {
            self.text_word()?
        };
        Ok(Word { name, value })
    }

    /// A field name (`[a-z_][a-z0-9_]*`) right before an `=`, consumed with the `=`.
    fn field_name(&mut self) -> Option<String> {
        let start = self.pos;
        let mut end = start;
        while let Some(c) = self.peek_at(end) {
            let ok = c.is_ascii_lowercase() || c == '_' || (end > start && c.is_ascii_digit());
            if !ok {
                break;
            }
            end += 1;
        }
        if end == start || self.peek_at(end) != Some('=') {
            return None;
        }
        let name = self
            .chars
            .get(start..end)
            .map(|cs| cs.iter().map(|&(_, c)| c).collect());
        self.pos = end + 1;
        name
    }

    /// Bare characters and quoted parts up to a space, joined.
    fn text_word(&mut self) -> Result<Atom> {
        let mut text = String::new();
        let mut quoted = false;
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                break;
            }
            if c == '"' || c == '\'' {
                self.quoted(&mut text)?;
                quoted = true;
            } else {
                text.push(c);
                self.pos += 1;
            }
        }
        Ok(Atom::Text { text, quoted })
    }

    /// A quoted part; `\"`, `\'`, `\\`, `\n`, `\t` and `\r` are the escapes.
    fn quoted(&mut self, out: &mut String) -> Result<()> {
        let open_at = self.at();
        let quote = self.peek();
        self.pos += 1;
        loop {
            let Some(c) = self.peek() else {
                return Err(Self::fail_at(open_at, "this quote is never closed"));
            };
            if Some(c) == quote {
                self.pos += 1;
                return Ok(());
            }
            if c != '\\' {
                out.push(c);
                self.pos += 1;
                continue;
            }
            let escape = match self.peek_at(self.pos + 1) {
                Some('n') => '\n',
                Some('t') => '\t',
                Some('r') => '\r',
                Some(other @ ('"' | '\'' | '\\')) => other,
                _ => {
                    return Err(
                        self.fail("unknown escape; the escapes are \\\" \\' \\\\ \\n \\t and \\r")
                    )
                }
            };
            out.push(escape);
            self.pos += 2;
        }
    }

    /// `[a, b]` or `{name: value}`; `depth` counts this group.
    fn group(&mut self, depth: usize) -> Result<Atom> {
        if depth > MAX_DEPTH {
            return Err(self.fail("the value nests too deeply"));
        }
        let open_at = self.at();
        let object = self.peek() == Some('{');
        let close = if object { '}' } else { ']' };
        self.pos += 1;
        let mut items = Vec::new();
        let mut entries = Vec::new();
        loop {
            self.skip_space();
            match self.peek() {
                None => return Err(Self::fail_at(open_at, "this bracket is never closed")),
                Some(c) if c == close => break,
                Some(_) => {}
            }
            if object {
                let key = self.key()?;
                self.skip_space();
                if self.peek() != Some(':') {
                    return Err(self.fail("expected `:` after the field name"));
                }
                self.pos += 1;
                self.skip_space();
                entries.push((key, self.item(depth)?));
            } else {
                items.push(self.item(depth)?);
            }
            self.skip_space();
            match self.peek() {
                Some(',') => self.pos += 1,
                Some(c) if c == close => {}
                None => return Err(Self::fail_at(open_at, "this bracket is never closed")),
                Some(_) => return Err(self.fail("expected `,` or the closing bracket")),
            }
        }
        self.pos += 1;
        Ok(if object {
            Atom::Object(entries)
        } else {
            Atom::List(items)
        })
    }

    /// One item of a group: quoted text, a nested group, or a bare word.
    fn item(&mut self, depth: usize) -> Result<Atom> {
        match self.peek() {
            Some('"' | '\'') => {
                let mut text = String::new();
                self.quoted(&mut text)?;
                Ok(Atom::Text { text, quoted: true })
            }
            Some('[' | '{') => self.group(depth + 1),
            _ => {
                let text = self.bare(&[',', ']', '}']);
                if text.is_empty() {
                    return Err(self.fail("a value is missing"));
                }
                Ok(Atom::Text {
                    text,
                    quoted: false,
                })
            }
        }
    }

    /// The name of an object entry: quoted text or a bare word.
    fn key(&mut self) -> Result<String> {
        if matches!(self.peek(), Some('"' | '\'')) {
            let mut text = String::new();
            self.quoted(&mut text)?;
            return Ok(text);
        }
        let text = self.bare(&[':', ',', ']', '}', '[', '{', '"', '\'']);
        if text.is_empty() {
            return Err(self.fail("expected a field name"));
        }
        Ok(text)
    }

    /// Characters up to a space or one of `stops`.
    fn bare(&mut self, stops: &[char]) -> String {
        let mut text = String::new();
        while let Some(c) = self.peek() {
            if c.is_whitespace() || stops.contains(&c) {
                break;
            }
            text.push(c);
            self.pos += 1;
        }
        text
    }
}
