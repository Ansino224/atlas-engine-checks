// fixed-constants: limit of the document format
//! The reader of layers: `extends` directives and a struct of edits (see [`crate::Layer`]).

use std::collections::BTreeMap;

use atlas_core::{AtlasError, Diagnostic, Result, Span};

use super::Parser;
use crate::errors::DUPLICATE_FIELD;
use crate::{Edit, Extends, Layer, Limits, Op, Position, Use};

/// Longest path of an edit, in segments.
const MAX_PATH: usize = 32;

/// Reads a document as a layer. A document without directives and with plain `name: value`
/// entries is a layer of `Set` edits, so every document the plain reader accepts (and whose
/// top level is a struct) is accepted here too.
///
/// # Errors
/// The errors of [`crate::parse`], and `ATL-FORMAT-0004` if two edits name the same path.
pub fn parse_layer(file: &str, text: &str, limits: &Limits) -> Result<Layer> {
    if let Some(error) = super::size_error(file, text, limits) {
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
    let mut extends = Vec::new();
    loop {
        parser.skip_space();
        if !parser.at_keyword("extends") {
            break;
        }
        let start = parser.at;
        parser.at += "extends".len();
        parser.skip_space();
        if parser.peek() != Some('"') {
            return Err(parser.syntax(parser.at, "a quoted path after `extends`"));
        }
        let path = parser.string()?;
        parser.count_item()?;
        extends.push(Extends {
            path,
            span: parser.span(start, parser.at),
        });
    }
    parser.skip_space();
    if parser.peek() != Some('{') {
        return Err(parser.syntax(parser.at, "`extends` or `{`"));
    }
    parser.at += 1;
    let edits = parser.edits()?;
    parser.skip_space();
    if parser.at < text.len() {
        return Err(parser.syntax(parser.at, "the end of the document"));
    }
    Ok(Layer {
        header,
        extends,
        edits,
    })
}

impl Parser<'_> {
    /// Whether the text at the cursor is `word` followed by something that is not part of a name.
    fn at_keyword(&self, word: &str) -> bool {
        let rest = &self.text[self.at..];
        rest.strip_prefix(word).is_some_and(|after| {
            !after.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        })
    }

    /// The word at the cursor and whether a path (not `:` or `.`) follows it, which makes it a
    /// keyword (`unset gfx.vsync`) and not a field that happens to be named like one.
    fn is_keyword_form(&self, word: &str) -> bool {
        if !self.at_keyword(word) {
            return false;
        }
        let after = self.text[self.at + word.len()..].trim_start_matches([' ', '\t']);
        after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
    }

    fn path(&mut self) -> Result<Vec<String>> {
        let mut segments = vec![self.segment("a field name")?];
        while self.peek() == Some('.') {
            self.at += 1;
            if segments.len() >= MAX_PATH {
                return Err(self.limit(
                    self.at,
                    &format!("{MAX_PATH} segments in a path"),
                    "a path is longer",
                ));
            }
            segments.push(self.segment("a field name after `.`")?);
        }
        Ok(segments)
    }

    /// A field name, with the identifier of a list element in brackets if one follows
    /// (`props[rock1]`).
    fn segment(&mut self, what: &str) -> Result<String> {
        let mut segment = self.identifier(what)?;
        if self.peek() == Some('[') {
            self.at += 1;
            let start = self.at;
            let rest = &self.text[start..];
            let len = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                .unwrap_or(rest.len());
            if len == 0 {
                return Err(self.syntax(start, "an identifier or a number between `[` and `]`"));
            }
            if len > self.limits.max_name {
                return Err(self.limit(
                    start,
                    &format!("{} characters in a name", self.limits.max_name),
                    "a list identifier is longer",
                ));
            }
            segment.push('[');
            segment.push_str(&rest[..len]);
            self.at += len;
            if self.peek() != Some(']') {
                return Err(self.syntax(self.at, "`]` after the identifier"));
            }
            self.at += 1;
            segment.push(']');
        }
        Ok(segment)
    }

    /// The edits of the body, after the opening `{`, up to and including the closing `}`.
    fn edits(&mut self) -> Result<Vec<Edit>> {
        let mut edits: Vec<Edit> = Vec::new();
        let mut seen: BTreeMap<Vec<String>, Span> = BTreeMap::new();
        loop {
            self.skip_space();
            if self.peek() == Some('}') {
                self.at += 1;
                return Ok(edits);
            }
            let start = self.at;
            let (path, op) = if self.is_keyword_form("unset") {
                self.at += "unset".len();
                self.skip_space();
                (self.path()?, Op::Unset)
            } else if self.is_keyword_form("replace") {
                self.at += "replace".len();
                self.skip_space();
                let path = self.path()?;
                (path, Op::Replace(self.edit_value()?))
            } else {
                let path = self.path()?;
                let op = self.set_op(&path)?;
                (path, op)
            };
            self.count_item()?;
            let span = self.span(start, self.at);
            if let Some(first) = seen.get(&path) {
                return Err(AtlasError::coded(
                    Diagnostic::new(
                        &DUPLICATE_FIELD,
                        &[("file", self.file.to_owned()), ("name", path.join("."))],
                    )
                    .with_span(span)
                    .with_label(first.clone(), "first edit of this path"),
                ));
            }
            seen.insert(path.clone(), span.clone());
            edits.push(Edit { path, op, span });
            let end = self.at;
            if !self.separator('}', end)? {
                self.at += 1;
                return Ok(edits);
            }
        }
    }

    /// `: value` after a path.
    fn edit_value(&mut self) -> Result<atlas_reflect::Value> {
        self.colon()?;
        self.value(1)
    }

    fn colon(&mut self) -> Result<()> {
        self.skip_space();
        if self.peek() != Some(':') {
            return Err(self.syntax(self.at, "`:` after the path"));
        }
        self.at += 1;
        Ok(())
    }

    /// `: value` or `: use "fragment" { arguments }` after a path.
    fn set_op(&mut self, path: &[String]) -> Result<Op> {
        self.colon()?;
        self.skip_space();
        if let Some(position) = self.position(path)? {
            return Ok(Op::Insert(position, self.value(1)?));
        }
        if !self.at_keyword("use") {
            return Ok(Op::Set(self.value(1)?));
        }
        self.at += "use".len();
        self.skip_space();
        if self.peek() != Some('"') {
            return Err(self.syntax(self.at, "a quoted path after `use`"));
        }
        let path = self.string()?;
        self.count_item()?;
        self.skip_space();
        let mut args = Vec::new();
        if self.peek() == Some('{') {
            if let atlas_reflect::Value::Struct(fields) = self.value(1)? {
                args = fields;
            }
        }
        Ok(Op::Use(Use { path, args }))
    }

    /// An insertion position before the value of a list element: `before <id>`, `after <id>` or
    /// `at <index>`. A word that is not followed by a name is an ordinary value (`at: 1`,
    /// `x: before`), so existing documents keep their meaning.
    fn position(&mut self, path: &[String]) -> Result<Option<Position>> {
        let Some(word) = ["before", "after", "at"]
            .into_iter()
            .find(|w| self.is_keyword_form_of_position(w))
        else {
            return Ok(None);
        };
        if !path.last().is_some_and(|s| s.ends_with(']')) {
            return Err(self.syntax(
                self.at,
                "a path ending in a list identifier (`xs[id]`) before a position",
            ));
        }
        self.at += word.len();
        self.skip_space();
        let start = self.at;
        let rest = &self.text[start..];
        let len = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(rest.len());
        if len > self.limits.max_name {
            return Err(self.limit(
                start,
                &format!("{} characters in a name", self.limits.max_name),
                "a list identifier is longer",
            ));
        }
        let name = rest[..len].to_owned();
        self.at += len;
        if word == "at" {
            let index = name
                .parse::<usize>()
                .ok()
                .filter(|_| name.bytes().all(|b| b.is_ascii_digit()));
            let Some(index) = index else {
                return Err(self.syntax(start, "an index (digits) after `at`"));
            };
            return Ok(Some(Position::Index(index)));
        }
        Ok(Some(if word == "before" {
            Position::Before(name)
        } else {
            Position::After(name)
        }))
    }

    /// Whether the cursor is at `word` followed by a space and the start of a name or number.
    fn is_keyword_form_of_position(&self, word: &str) -> bool {
        if !self.at_keyword(word) {
            return false;
        }
        let rest = &self.text[self.at + word.len()..];
        rest.starts_with([' ', '\t'])
            && rest
                .trim_start_matches([' ', '\t'])
                .starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    }
}
