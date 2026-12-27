//! Strict JSON (RFC 8259) with limits, without dependencies.
//!
//! It is the format of MCP messages, which may come from an AI or from an untrusted program:
//! everything that is not valid JSON is rejected (trailing commas, comments, leading zeros,
//! `NaN`, repeated keys, lone UTF-16 surrogates) and depth, size, number of elements, string
//! length and number length are bounded.

use std::collections::HashSet;
use std::fmt::Write;

use atlas_core::{err, Result};

use crate::errors::{JSON_LIMIT, JSON_SYNTAX, JSON_UNREPRESENTABLE};

/// JSON value. Objects keep the order of the keys.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// Integer number that fits in `i64`.
    Int(i64),
    /// Any other number.
    Float(f64),
    /// String.
    Str(String),
    /// List.
    Array(Vec<Json>),
    /// Object: key-value pairs in order of appearance.
    Object(Vec<(String, Json)>),
}

impl Json {
    /// Returns the value of a key if this is an object.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Self::Object(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
}

/// Limits when reading untrusted JSON.
#[derive(Clone, Copy, Debug)]
pub struct JsonLimits {
    /// Maximum nesting of lists and objects.
    pub max_depth: usize,
    /// Maximum number of elements (of lists and object members) in the whole document.
    pub max_items: usize,
    /// Maximum length of a decoded string, in bytes.
    pub max_string: usize,
    /// Maximum length of the text of a number.
    pub max_number: usize,
    /// Maximum document size, in bytes.
    pub max_bytes: usize,
}

impl Default for JsonLimits {
    fn default() -> Self {
        Self {
            max_depth: 64,
            max_items: 1 << 20,
            max_string: 1 << 20,
            max_number: 64,
            max_bytes: 16 << 20,
        }
    }
}

fn limit(what: &str, limit: usize) -> atlas_core::AtlasError {
    err!(JSON_LIMIT, what = what, limit = limit)
}

/// Reads a JSON document with the default limits.
///
/// # Errors
/// `ATL-MCP-0001` if it is not valid JSON and `ATL-MCP-0002` if a limit is exceeded.
pub fn parse(text: &str) -> Result<Json> {
    parse_with(text, &JsonLimits::default())
}

/// Reads a JSON document with custom limits.
///
/// # Errors
/// The same as [`parse`].
pub fn parse_with(text: &str, limits: &JsonLimits) -> Result<Json> {
    if text.len() > limits.max_bytes {
        return Err(limit("message size", limits.max_bytes));
    }
    let mut parser = Parser {
        bytes: text.as_bytes(),
        text,
        at: 0,
        items_left: limits.max_items,
        limits,
    };
    let value = parser.value(0)?;
    parser.skip_space();
    if parser.at != parser.bytes.len() {
        return Err(parser.error("characters after the value"));
    }
    Ok(value)
}

struct Parser<'a> {
    bytes: &'a [u8],
    text: &'a str,
    at: usize,
    items_left: usize,
    limits: &'a JsonLimits,
}

impl Parser<'_> {
    fn error(&self, what: &str) -> atlas_core::AtlasError {
        err!(JSON_SYNTAX, at = self.at, what = what)
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn expect(&mut self, byte: u8, what: &str) -> Result<()> {
        if self.peek() == Some(byte) {
            self.at += 1;
            Ok(())
        } else {
            Err(self.error(what))
        }
    }

    fn literal(&mut self, word: &str, value: Json) -> Result<Json> {
        if self.bytes[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(self.error("invalid literal"))
        }
    }

    fn count_item(&mut self) -> Result<()> {
        if self.items_left == 0 {
            return Err(limit("item count", self.limits.max_items));
        }
        self.items_left -= 1;
        Ok(())
    }

    fn enter(&self, depth: usize) -> Result<()> {
        if depth >= self.limits.max_depth {
            return Err(limit("nesting depth", self.limits.max_depth));
        }
        Ok(())
    }

    fn value(&mut self, depth: usize) -> Result<Json> {
        self.skip_space();
        match self.peek() {
            None => Err(self.error("unexpected end of input")),
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b't') => self.literal("true", Json::Bool(true)),
            Some(b'f') => self.literal("false", Json::Bool(false)),
            Some(b'n') => self.literal("null", Json::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.error("unexpected character")),
        }
    }

    fn array(&mut self, depth: usize) -> Result<Json> {
        self.enter(depth)?;
        self.at += 1;
        let mut items = Vec::new();
        self.skip_space();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Ok(Json::Array(items));
        }
        loop {
            self.count_item()?;
            items.push(self.value(depth + 1)?);
            self.skip_space();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;
                    return Ok(Json::Array(items));
                }
                _ => return Err(self.error("expected ',' or ']'")),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Json> {
        self.enter(depth)?;
        self.at += 1;
        let mut fields = Vec::new();
        let mut seen = HashSet::new();
        self.skip_space();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Ok(Json::Object(fields));
        }
        loop {
            self.count_item()?;
            self.skip_space();
            if self.peek() != Some(b'"') {
                return Err(self.error("expected a string key"));
            }
            let key_at = self.at;
            let key = self.string()?;
            if !seen.insert(key.clone()) {
                self.at = key_at;
                return Err(self.error("duplicate key"));
            }
            self.skip_space();
            self.expect(b':', "expected ':'")?;
            fields.push((key, self.value(depth + 1)?));
            self.skip_space();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;
                    return Ok(Json::Object(fields));
                }
                _ => return Err(self.error("expected ',' or '}'")),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32> {
        let end = self.at + 4;
        let digits = self
            .text
            .get(self.at..end)
            .filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| self.error("invalid \\u escape"))?;
        self.at = end;
        u32::from_str_radix(digits, 16).map_err(|_| self.error("invalid \\u escape"))
    }

    fn string(&mut self) -> Result<String> {
        self.at += 1;
        let mut out = String::new();
        loop {
            let Some(byte) = self.peek() else {
                return Err(self.error("unterminated string"));
            };
            match byte {
                b'"' => {
                    self.at += 1;
                    return Ok(out);
                }
                0..=0x1f => return Err(self.error("unescaped control character")),
                b'\\' => {
                    self.at += 1;
                    let Some(escape) = self.peek() else {
                        return Err(self.error("unterminated escape"));
                    };
                    self.at += 1;
                    out.push(match escape {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => self.unicode_escape()?,
                        _ => return Err(self.error("invalid escape")),
                    });
                }
                _ => {
                    // Complete UTF-8 character (the input text is already a valid `&str`).
                    let c = self.text[self.at..]
                        .chars()
                        .next()
                        .ok_or_else(|| self.error("unterminated string"))?;
                    out.push(c);
                    self.at += c.len_utf8();
                }
            }
            if out.len() > self.limits.max_string {
                return Err(limit("string length", self.limits.max_string));
            }
        }
    }

    fn unicode_escape(&mut self) -> Result<char> {
        let first = self.hex4()?;
        let code = match first {
            0xd800..=0xdbff => {
                if self.bytes[self.at..].starts_with(b"\\u") {
                    self.at += 2;
                    let second = self.hex4()?;
                    if !(0xdc00..=0xdfff).contains(&second) {
                        return Err(self.error("high surrogate without a low surrogate"));
                    }
                    0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00)
                } else {
                    return Err(self.error("high surrogate without a low surrogate"));
                }
            }
            0xdc00..=0xdfff => return Err(self.error("lone low surrogate")),
            other => other,
        };
        char::from_u32(code).ok_or_else(|| self.error("invalid code point"))
    }

    fn digits(&mut self) -> usize {
        let start = self.at;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        self.at - start
    }

    fn number(&mut self) -> Result<Json> {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        match self.peek() {
            Some(b'0') => self.at += 1,
            Some(b'1'..=b'9') => {
                self.digits();
            }
            _ => return Err(self.error("expected a digit")),
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.at += 1;
            if self.digits() == 0 {
                return Err(self.error("expected a digit after '.'"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if self.digits() == 0 {
                return Err(self.error("expected a digit in the exponent"));
            }
        }
        let token = &self.text[start..self.at];
        if token.len() > self.limits.max_number {
            return Err(limit("number length", self.limits.max_number));
        }
        if !is_float {
            if let Ok(i) = token.parse::<i64>() {
                return Ok(Json::Int(i));
            }
        }
        match token.parse::<f64>() {
            Ok(f) if f.is_finite() => Ok(Json::Float(f)),
            _ => Err(self.error("number out of range")),
        }
    }
}

/// Writes a value as compact, deterministic JSON.
///
/// # Errors
/// `ATL-MCP-0003` if there is a non-finite real and `ATL-MCP-0002` if it is nested too deeply.
pub fn write(value: &Json) -> Result<String> {
    let mut out = String::new();
    write_value(value, &mut out, 0)?;
    Ok(out)
}

fn write_string(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write_value(value: &Json, out: &mut String, depth: usize) -> Result<()> {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Int(i) => out.push_str(&i.to_string()),
        Json::Float(f) => {
            if !f.is_finite() {
                return Err(err!(JSON_UNREPRESENTABLE, value = f));
            }
            let _ = write!(out, "{f:?}");
        }
        Json::Str(s) => write_string(s, out),
        Json::Array(items) => {
            if depth >= JsonLimits::default().max_depth {
                return Err(limit("nesting depth", JsonLimits::default().max_depth));
            }
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(item, out, depth + 1)?;
            }
            out.push(']');
        }
        Json::Object(fields) => {
            if depth >= JsonLimits::default().max_depth {
                return Err(limit("nesting depth", JsonLimits::default().max_depth));
            }
            out.push('{');
            for (i, (key, field)) in fields.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string(key, out);
                out.push(':');
                write_value(field, out, depth + 1)?;
            }
            out.push('}');
        }
    }
    Ok(())
}
