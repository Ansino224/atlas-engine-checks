//! The strict reader: text to [`Document`]. It never executes anything, never recurses deeper
//! than the limit, never allocates more than the limits allow, and reports every problem as a
//! coded diagnostic with a byte span (so the text renderer, editors and tools can point at it).

use std::collections::BTreeMap;

use atlas_core::{Applicability, AtlasError, Diagnostic, Fix, Result, Span};
use atlas_reflect::Value;

use crate::errors::{BAD_HEADER, BAD_NUMBER, DUPLICATE_FIELD, LIMIT_EXCEEDED, SYNTAX};
use crate::{Document, Header, Limits};

/// Reads a document. `file` names the text in diagnostics.
///
/// # Errors
/// `ATL-FORMAT-0001` to `0007` with the span of the problem.
pub fn parse(file: &str, text: &str, limits: &Limits) -> Result<Document> {
    if let Some(error) = size_error(file, text, limits) {
        return Err(error);
    }
    let mut parser = Parser {
        file,
        text,
        at: 0,
        limits,
        items: 0,
    };
    let header = parser.header()?;
    let value = parser.value(0)?;
    parser.skip_space();
    if parser.at < text.len() {
        return Err(parser.syntax(parser.at, "the end of the document"));
    }
    Ok(Document { header, value })
}

/// The error for a text above the byte limit.
fn size_error(file: &str, text: &str, limits: &Limits) -> Option<AtlasError> {
    (text.len() > limits.max_bytes).then(|| {
        AtlasError::coded(Diagnostic::new(
            &LIMIT_EXCEEDED,
            &[
                ("file", file.to_owned()),
                ("limit", format!("{} bytes", limits.max_bytes)),
                ("detail", format!("the text has {} bytes", text.len())),
            ],
        ))
    })
}

mod layer;
pub use layer::parse_layer;

struct Parser<'a> {
    file: &'a str,
    text: &'a str,
    at: usize,
    limits: &'a Limits,
    items: usize,
}

/// A short description of the character at `at`, for "found ...".
fn describe(text: &str, at: usize) -> String {
    match text[at..].chars().next() {
        None => "the end of the document".to_owned(),
        Some('\n') => "a line break".to_owned(),
        Some(c) if c.is_control() => format!("a control character (U+{:04X})", u32::from(c)),
        Some(c) => format!("`{c}`"),
    }
}

impl Parser<'_> {
    fn span(&self, start: usize, end: usize) -> Span {
        Span::new(self.file, start, end)
    }

    fn syntax(&self, at: usize, expected: &str) -> AtlasError {
        let width = self.text[at..].chars().next().map_or(0, char::len_utf8);
        AtlasError::coded(
            Diagnostic::new(
                &SYNTAX,
                &[
                    ("file", self.file.to_owned()),
                    ("expected", expected.to_owned()),
                    ("found", describe(self.text, at)),
                ],
            )
            .with_span(self.span(at, at + width)),
        )
    }

    fn limit(&self, at: usize, limit: &str, detail: &str) -> AtlasError {
        AtlasError::coded(
            Diagnostic::new(
                &LIMIT_EXCEEDED,
                &[
                    ("file", self.file.to_owned()),
                    ("limit", limit.to_owned()),
                    ("detail", detail.to_owned()),
                ],
            )
            .with_span(self.span(at, at)),
        )
    }

    fn header(&mut self) -> Result<Header> {
        let end = self.text.find('\n').unwrap_or(self.text.len());
        let line = self.text[..end].trim_end_matches('\r');
        let bad = |reason: &str| {
            AtlasError::coded(
                Diagnostic::new(
                    &BAD_HEADER,
                    &[
                        ("file", self.file.to_owned()),
                        ("reason", reason.to_owned()),
                    ],
                )
                .with_span(self.span(0, line.len())),
            )
        };
        let Some(rest) = line.strip_prefix("//! atlas ") else {
            return Err(bad("the first line does not start with `//! atlas `"));
        };
        let mut words = rest.split(' ').filter(|w| !w.is_empty());
        let doc_type = words.next().ok_or_else(|| bad("the type is missing"))?;
        let valid_type = doc_type.len() <= 32
            && doc_type.starts_with(|c: char| c.is_ascii_lowercase())
            && doc_type
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !valid_type {
            return Err(bad(
                "the type is lowercase letters, digits and underscores, at most 32",
            ));
        }
        let version_text = words.next().ok_or_else(|| bad("the version is missing"))?;
        let version: u32 = version_text
            .parse()
            .ok()
            .filter(|v| *v >= 1)
            .ok_or_else(|| bad("the version is a whole number from 1"))?;
        let mut schema = None;
        if let Some(word) = words.next() {
            let hex = word
                .strip_prefix("schema=")
                .ok_or_else(|| bad("only `schema=<16 hex digits>` may follow the version"))?;
            if hex.len() != 16
                || !hex
                    .chars()
                    .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
            {
                return Err(bad("the schema is 16 lowercase hexadecimal digits"));
            }
            schema = u64::from_str_radix(hex, 16).ok();
        }
        if words.next().is_some() {
            return Err(bad("there is text after the schema"));
        }
        self.at = end;
        Ok(Header {
            doc_type: doc_type.to_owned(),
            version,
            schema,
        })
    }

    /// Skips spaces, line breaks and `//` comments.
    fn skip_space(&mut self) {
        loop {
            let rest = &self.text[self.at..];
            let trimmed = rest.trim_start_matches([' ', '\t', '\r', '\n']);
            self.at += rest.len() - trimmed.len();
            if trimmed.starts_with("//") {
                self.at += trimmed.find('\n').unwrap_or(trimmed.len());
            } else {
                return;
            }
        }
    }

    fn peek(&self) -> Option<char> {
        self.text[self.at..].chars().next()
    }

    fn count_item(&mut self) -> Result<()> {
        self.items += 1;
        if self.items > self.limits.max_items {
            return Err(self.limit(
                self.at,
                &format!("{} values", self.limits.max_items),
                "the document has more values",
            ));
        }
        Ok(())
    }

    fn value(&mut self, depth: usize) -> Result<Value> {
        self.skip_space();
        self.count_item()?;
        let Some(c) = self.peek() else {
            return Err(self.syntax(self.at, "a value"));
        };
        match c {
            '{' | '[' => {
                if depth >= self.limits.max_depth {
                    return Err(self.limit(
                        self.at,
                        &format!("depth {}", self.limits.max_depth),
                        "values are nested deeper",
                    ));
                }
                if c == '{' {
                    self.structure(depth + 1)
                } else {
                    self.list(depth + 1)
                }
            }
            '"' => self.string().map(Value::Str),
            '-' | '0'..='9' => self.number(),
            c if c.is_ascii_alphabetic() => self.word(),
            _ => Err(self.syntax(self.at, "a value")),
        }
    }

    fn identifier(&mut self, what: &str) -> Result<String> {
        let start = self.at;
        let rest = &self.text[start..];
        let len = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        let name = &rest[..len];
        if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
            return Err(self.syntax(start, what));
        }
        if len > self.limits.max_name {
            return Err(self.limit(
                start,
                &format!("{} characters in a name", self.limits.max_name),
                "a name is longer",
            ));
        }
        self.at += len;
        Ok(name.to_owned())
    }

    fn word(&mut self) -> Result<Value> {
        let start = self.at;
        let word = self.identifier("a value")?;
        match word.as_str() {
            "null" => Ok(Value::Null),
            "true" => Ok(Value::Bool(true)),
            "false" => Ok(Value::Bool(false)),
            "nan" => Ok(Value::Float(f64::NAN)),
            "inf" => Ok(Value::Float(f64::INFINITY)),
            _ => {
                self.at = start;
                Err(self.syntax(start, "a value (`null`, `true`, `false`, `nan`, `inf`, a number, a string, `[` or `{`)"))
            }
        }
    }

    fn string(&mut self) -> Result<String> {
        let start = self.at;
        self.at += 1;
        let mut out = String::new();
        loop {
            let Some(c) = self.peek() else {
                return Err(self.syntax(self.at, "a closing `\"`"));
            };
            match c {
                '"' => {
                    self.at += 1;
                    return Ok(out);
                }
                '\n' | '\r' => return Err(self.syntax(self.at, "a closing `\"` on the same line")),
                c if u32::from(c) < 0x20 || u32::from(c) == 0x7f => {
                    return Err(self.syntax(self.at, "a character, or an escape such as `\\n`"));
                }
                '\\' => {
                    self.at += 1;
                    out.push(self.escape()?);
                }
                c => {
                    self.at += c.len_utf8();
                    out.push(c);
                }
            }
            if out.len() > self.limits.max_string {
                return Err(self.limit(
                    start,
                    &format!("{} bytes in a string", self.limits.max_string),
                    "a string is longer",
                ));
            }
        }
    }

    fn escape(&mut self) -> Result<char> {
        let Some(c) = self.peek() else {
            return Err(self.syntax(self.at, "an escape character"));
        };
        let simple = match c {
            '"' => Some('"'),
            '\\' => Some('\\'),
            'n' => Some('\n'),
            'r' => Some('\r'),
            't' => Some('\t'),
            _ => None,
        };
        if let Some(out) = simple {
            self.at += 1;
            return Ok(out);
        }
        if c != 'u' {
            return Err(self.syntax(
                self.at,
                "an escape (`\\\"`, `\\\\`, `\\n`, `\\r`, `\\t` or `\\u{..}`)",
            ));
        }
        self.at += 1;
        if self.peek() != Some('{') {
            return Err(self.syntax(self.at, "`{` after `\\u`"));
        }
        self.at += 1;
        let rest = &self.text[self.at..];
        let close = rest
            .find('}')
            .filter(|n| (1..=6).contains(n) && rest[..*n].chars().all(|c| c.is_ascii_hexdigit()))
            .ok_or_else(|| self.syntax(self.at, "one to six hexadecimal digits and `}`"))?;
        let code = u32::from_str_radix(&rest[..close], 16).unwrap_or(u32::MAX);
        let Some(out) = char::from_u32(code) else {
            return Err(self.syntax(self.at, "a Unicode scalar value (not a surrogate)"));
        };
        self.at += close + 1;
        Ok(out)
    }

    fn number(&mut self) -> Result<Value> {
        let start = self.at;
        let rest = &self.text[start..];
        // `-inf` is the one number that is a word.
        if let Some(after) = rest.strip_prefix("-inf") {
            if !after.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
                self.at += 4;
                return Ok(Value::Float(f64::NEG_INFINITY));
            }
        }
        let len = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-' | '_')))
            .unwrap_or(rest.len());
        let token = &rest[..len];
        self.at += len;
        if len > self.limits.max_number {
            return Err(self.limit(
                start,
                &format!("{} characters in a number", self.limits.max_number),
                "a number is longer",
            ));
        }
        let bad = |reason: &str| {
            AtlasError::coded(
                Diagnostic::new(
                    &BAD_NUMBER,
                    &[
                        ("file", self.file.to_owned()),
                        ("text", token.to_owned()),
                        ("reason", reason.to_owned()),
                    ],
                )
                .with_span(self.span(start, start + len)),
            )
        };
        let b = token.as_bytes();
        let mut i = usize::from(b.first() == Some(&b'-'));
        let digits = |from: usize| b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
        let int_digits = digits(i);
        if int_digits == 0 {
            return Err(bad("digits are expected after `-`"));
        }
        if int_digits > 1 && b[i] == b'0' {
            return Err(bad("an integer part cannot have leading zeros"));
        }
        i += int_digits;
        let mut float = false;
        if b.get(i) == Some(&b'.') {
            float = true;
            i += 1;
            let frac = digits(i);
            if frac == 0 {
                return Err(bad("digits are expected after the point"));
            }
            i += frac;
        }
        if matches!(b.get(i), Some(b'e' | b'E')) {
            float = true;
            i += 1;
            if matches!(b.get(i), Some(b'+' | b'-')) {
                i += 1;
            }
            let exp = digits(i);
            if exp == 0 {
                return Err(bad("digits are expected in the exponent"));
            }
            i += exp;
        }
        if i != b.len() {
            return Err(bad("it is not a valid number"));
        }
        if float {
            return match token.parse::<f64>() {
                Ok(f) if f.is_finite() => Ok(Value::Float(f)),
                _ => Err(bad(
                    "it does not fit a 64-bit float (write `inf` for infinity)",
                )),
            };
        }
        if token.starts_with('-') {
            token
                .parse::<i64>()
                .map(Value::Int)
                .map_err(|_| bad("it is below the smallest 64-bit integer"))
        } else {
            token
                .parse::<u64>()
                .map(Value::UInt)
                .map_err(|_| bad("it is above the largest 64-bit unsigned integer"))
        }
    }

    /// Expects `,` or the closing character after an element that ended at `end`.
    fn separator(&mut self, close: char, end: usize) -> Result<bool> {
        self.skip_space();
        match self.peek() {
            Some(',') => {
                self.at += 1;
                Ok(true)
            }
            Some(c) if c == close => Ok(false),
            Some(c)
                if c == '"' || c == '{' || c == '[' || c.is_ascii_alphanumeric() || c == '-' =>
            {
                let fix =
                    Fix::new("Insert a comma", Applicability::Maybe).edit(self.span(end, end), ",");
                let at = self.at;
                let AtlasError::Coded(diagnostic) = self.syntax(at, &format!("`,` or `{close}`"))
                else {
                    return Err(self.syntax(at, "`,`"));
                };
                Err(AtlasError::coded(diagnostic.with_fix(fix)))
            }
            _ => Err(self.syntax(self.at, &format!("`,` or `{close}`"))),
        }
    }

    fn list(&mut self, depth: usize) -> Result<Value> {
        self.at += 1;
        let mut items = Vec::new();
        loop {
            self.skip_space();
            if self.peek() == Some(']') {
                self.at += 1;
                return Ok(Value::List(items));
            }
            items.push(self.value(depth)?);
            let end = self.at;
            if !self.separator(']', end)? {
                self.at += 1;
                return Ok(Value::List(items));
            }
        }
    }

    fn structure(&mut self, depth: usize) -> Result<Value> {
        self.at += 1;
        let mut fields: Vec<(String, Value)> = Vec::new();
        let mut first_at: BTreeMap<String, usize> = BTreeMap::new();
        loop {
            self.skip_space();
            if self.peek() == Some('}') {
                self.at += 1;
                return Ok(Value::Struct(fields));
            }
            let name_at = self.at;
            let name = self.identifier("a field name or `}`")?;
            if let Some(&first) = first_at.get(&name) {
                return Err(AtlasError::coded(
                    Diagnostic::new(
                        &DUPLICATE_FIELD,
                        &[("file", self.file.to_owned()), ("name", name.clone())],
                    )
                    .with_span(self.span(name_at, name_at + name.len()))
                    .with_label(self.span(first, first + name.len()), "first defined here"),
                ));
            }
            first_at.insert(name.clone(), name_at);
            self.skip_space();
            if self.peek() != Some(':') {
                return Err(self.syntax(self.at, "`:` after the field name"));
            }
            self.at += 1;
            let value = self.value(depth)?;
            fields.push((name, value));
            let end = self.at;
            if !self.separator('}', end)? {
                self.at += 1;
                return Ok(Value::Struct(fields));
            }
        }
    }
}
