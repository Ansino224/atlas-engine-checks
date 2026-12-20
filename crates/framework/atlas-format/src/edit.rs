//! Comment-preserving edits of a document's text (stage F4, [ADR 0017](../../../../docs/adr/0017-atl-document-format.md)).
//!
//! An [`Editor`] changes the text of a document without writing it again: it finds the bytes of
//! the value to change and replaces only those (or adds or removes only the lines an inserted or
//! removed field or element needs). Comments, blank lines, indentation, the trailing comma style
//! and the line ending (LF or CRLF) of everything else stay as they were.
//!
//! Every edit parses the input first, and parses the result again: text that would not read, or
//! whose value is not the old value with exactly that edit applied, is refused with
//! `ATL-FORMAT-0012` naming the path. Setting the value a path already has returns the text
//! unchanged, byte for byte.

use std::fmt::Write as _;

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_reflect::Value;

use crate::errors::BAD_EDIT;
use crate::write::{is_identifier, value as write_value};
use crate::{parse, to_text, Document, Header, Limits, Position};

mod batch;
mod update;

pub use batch::ElementEdit;
pub use update::update_text;

/// One step of a path into a document (the header is not part of it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// A field of a struct.
    Field(String),
    /// An element of a list, by index.
    Index(usize),
}

/// Edits the text of one document.
#[derive(Clone, Copy, Debug)]
pub struct Editor<'a> {
    file: &'a str,
    limits: Limits,
}

/// The bytes of one value in the text, and what it holds.
struct Node {
    start: usize,
    end: usize,
    kind: Kind,
}

enum Kind {
    Scalar,
    List(Vec<Node>),
    Struct(Vec<Field>),
}

struct Field {
    name: String,
    start: usize,
    node: Node,
}

/// An item of a struct (from its name) or of a list: where it starts and where its value ends.
struct Item {
    start: usize,
    end: usize,
}

/// Replaces `remove` bytes at `at` with `text`.
struct Splice {
    at: usize,
    remove: usize,
    text: String,
}

/// Locates the values of a text that already parsed.
struct Scan<'a> {
    text: &'a str,
    at: usize,
}

impl Scan<'_> {
    fn skip_space(&mut self) {
        self.at = skip_space(self.text, self.at);
    }

    fn peek(&self) -> Option<char> {
        self.text.get(self.at..)?.chars().next()
    }

    fn token(&mut self, accept: impl Fn(char) -> bool) -> Option<&str> {
        let rest = self.text.get(self.at..)?;
        let len = rest.find(|c: char| !accept(c)).unwrap_or(rest.len());
        self.at += len;
        (len > 0).then(|| &rest[..len])
    }

    fn items(&mut self, close: char, mut item: impl FnMut(&mut Self) -> Option<()>) -> Option<()> {
        self.at += 1;
        loop {
            self.skip_space();
            if self.peek()? == close {
                self.at += 1;
                return Some(());
            }
            item(self)?;
            self.skip_space();
            if self.peek() == Some(',') {
                self.at += 1;
            }
        }
    }

    fn node(&mut self) -> Option<Node> {
        self.skip_space();
        let start = self.at;
        let kind = match self.peek()? {
            '{' => {
                let mut fields = Vec::new();
                self.items('}', |scan| {
                    let start = scan.at;
                    let name = scan
                        .token(|c| c.is_ascii_alphanumeric() || c == '_')?
                        .to_owned();
                    scan.skip_space();
                    if scan.peek()? != ':' {
                        return None;
                    }
                    scan.at += 1;
                    fields.push(Field {
                        name,
                        start,
                        node: scan.node()?,
                    });
                    Some(())
                })?;
                Kind::Struct(fields)
            }
            '[' => {
                let mut elements = Vec::new();
                self.items(']', |scan| {
                    elements.push(scan.node()?);
                    Some(())
                })?;
                Kind::List(elements)
            }
            '"' => {
                self.at += 1;
                loop {
                    match self.peek()? {
                        '"' => break,
                        '\\' => self.at += 1,
                        _ => {}
                    }
                    self.at += self.peek()?.len_utf8();
                }
                self.at += 1;
                Kind::Scalar
            }
            _ => {
                self.token(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-' | '_'))?;
                Kind::Scalar
            }
        };
        Some(Node {
            start,
            end: self.at,
            kind,
        })
    }
}

/// Skips spaces, line breaks and `//` comments.
fn skip_space(text: &str, mut at: usize) -> usize {
    loop {
        let rest = &text[at..];
        let trimmed = rest.trim_start_matches([' ', '\t', '\r', '\n']);
        at += rest.len() - trimmed.len();
        if trimmed.starts_with("//") {
            at += trimmed.find('\n').unwrap_or(trimmed.len());
        } else {
            return at;
        }
    }
}

fn skip_blank(text: &str, at: usize) -> usize {
    text.len() - text[at..].trim_start_matches([' ', '\t']).len()
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |n| n + 1)
}

/// The spaces and tabs a line starts with.
fn indent_of(text: &str, at: usize) -> &str {
    let from = line_start(text, at);
    let rest = &text[from..];
    &rest[..rest.len() - rest.trim_start_matches([' ', '\t']).len()]
}

fn starts_line(text: &str, at: usize) -> bool {
    text[line_start(text, at)..at]
        .chars()
        .all(|c| c == ' ' || c == '\t')
}

/// If only blanks and a comment follow `at` on its line: where the next line starts.
fn rest_of_line(text: &str, at: usize) -> Option<usize> {
    let rest = &text[skip_blank(text, at)..];
    let skipped = text.len() - rest.len();
    if rest.starts_with("//") {
        return Some(rest.find('\n').map_or(text.len(), |n| skipped + n + 1));
    }
    if rest.starts_with("\r\n") {
        return Some(skipped + 2);
    }
    if rest.starts_with('\n') {
        return Some(skipped + 1);
    }
    rest.is_empty().then_some(text.len())
}

/// Where the comment lines directly above the line starting at `start` begin (a blank line
/// detaches a comment; the header line is never taken).
fn attached_start(text: &str, mut start: usize) -> usize {
    while let Some(end) = start.checked_sub(1) {
        let previous = line_start(text, end);
        let line = text[previous..end].trim_end_matches('\r');
        if previous == 0 || !line.trim_start().starts_with("//") {
            break;
        }
        start = previous;
    }
    start
}

fn eol_of(text: &str) -> &'static str {
    if text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

fn show(path: &[Step]) -> String {
    if path.is_empty() {
        return "(document)".to_owned();
    }
    let mut out = String::new();
    for step in path {
        match step {
            Step::Field(name) => {
                if !out.is_empty() {
                    out.push('.');
                }
                out.push_str(name);
            }
            Step::Index(i) => {
                let _ = write!(out, "[{i}]");
            }
        }
    }
    out
}

fn model<'v>(value: &'v Value, path: &[Step]) -> Option<&'v Value> {
    let Some((first, rest)) = path.split_first() else {
        return Some(value);
    };
    let child = match (first, value) {
        (Step::Field(name), Value::Struct(fields)) => &fields.iter().find(|f| &f.0 == name)?.1,
        (Step::Index(i), Value::List(items)) => items.get(*i)?,
        _ => return None,
    };
    model(child, rest)
}

fn model_mut<'v>(value: &'v mut Value, path: &[Step]) -> Option<&'v mut Value> {
    let Some((first, rest)) = path.split_first() else {
        return Some(value);
    };
    let child = match (first, value) {
        (Step::Field(name), Value::Struct(fields)) => {
            &mut fields.iter_mut().find(|f| &f.0 == name)?.1
        }
        (Step::Index(i), Value::List(items)) => items.get_mut(*i)?,
        _ => return None,
    };
    model_mut(child, rest)
}

fn items_of(node: &Node) -> Vec<Item> {
    match &node.kind {
        Kind::Scalar => Vec::new(),
        Kind::List(elements) => elements
            .iter()
            .map(|n| Item {
                start: n.start,
                end: n.end,
            })
            .collect(),
        Kind::Struct(fields) => fields
            .iter()
            .map(|f| Item {
                start: f.start,
                end: f.node.end,
            })
            .collect(),
    }
}

impl<'a> Editor<'a> {
    /// An editor with the default limits. `file` names the text in errors.
    #[must_use]
    pub fn new(file: &'a str) -> Self {
        Self {
            file,
            limits: Limits::default(),
        }
    }

    /// The same editor with other limits (the edited text must read under them).
    #[must_use]
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    fn bad(&self, path: &[Step], reason: &str) -> AtlasError {
        AtlasError::coded(Diagnostic::new(
            &BAD_EDIT,
            &[
                ("path", show(path)),
                ("file", self.file.to_owned()),
                ("reason", reason.to_owned()),
            ],
        ))
    }

    fn read(&self, text: &str) -> Result<(Document, Node)> {
        let document = parse(self.file, text, &self.limits)?;
        let mut scan = Scan {
            text,
            at: text.find('\n').unwrap_or(text.len()),
        };
        let node = scan
            .node()
            .ok_or_else(|| self.bad(&[], "the value could not be located in the text"))?;
        Ok((document, node))
    }

    fn walk<'n>(&self, root: &'n Node, path: &[Step]) -> Result<&'n Node> {
        let mut node = root;
        for (i, step) in path.iter().enumerate() {
            let here = &path[..=i];
            node = match (step, &node.kind) {
                (Step::Field(name), Kind::Struct(fields)) => fields
                    .iter()
                    .find(|f| &f.name == name)
                    .map(|f| &f.node)
                    .ok_or_else(|| self.bad(here, "the struct has no such field"))?,
                (Step::Index(index), Kind::List(elements)) => {
                    elements.get(*index).ok_or_else(|| {
                        self.bad(
                            here,
                            &format!("the list has {} elements, no index {index}", elements.len()),
                        )
                    })?
                }
                (Step::Field(_), _) => return Err(self.bad(here, "the value is not a struct")),
                (Step::Index(_), _) => return Err(self.bad(here, "the value is not a list")),
            };
        }
        Ok(node)
    }

    /// Applies the splices, reads the result and checks that it holds exactly `expected`.
    fn finish(
        &self,
        text: &str,
        mut splices: Vec<Splice>,
        header: &Header,
        expected: Value,
        path: &[Step],
    ) -> Result<String> {
        splices.sort_by_key(|s| std::cmp::Reverse(s.at));
        let mut out = text.to_owned();
        for s in &splices {
            out.replace_range(s.at..s.at + s.remove, &s.text);
        }
        let read = parse(self.file, &out, &self.limits)
            .map_err(|e| self.bad(path, &format!("the result would not read: {e}")))?;
        let canonical = |value: Value| {
            to_text(&Document {
                header: header.clone(),
                value,
            })
        };
        let same = match (canonical(read.value), canonical(expected)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        };
        if !same {
            return Err(self.bad(path, "the result would change more than the edit"));
        }
        Ok(out)
    }

    /// Replaces the value at `path` (empty: the whole content). Only the bytes of that value
    /// change; a value equal to the one there leaves the text as it is.
    ///
    /// # Errors
    /// The parser's error if `text` does not read; `ATL-FORMAT-0012` naming the path if it does
    /// not exist, or if the result would not read.
    pub fn set(&self, text: &str, path: &[Step], value: &Value) -> Result<String> {
        let (document, root) = self.read(text)?;
        let node = self.walk(&root, path)?;
        if model(&document.value, path) == Some(value) {
            return Ok(text.to_owned());
        }
        let rendered = render(text, indent_of(text, node.start), value)?;
        let splice = Splice {
            at: node.start,
            remove: node.end - node.start,
            text: rendered,
        };
        let mut expected = document.value;
        *model_mut(&mut expected, path).ok_or_else(|| self.bad(path, "no such value"))? =
            value.clone();
        self.finish(text, vec![splice], &document.header, expected, path)
    }

    /// Replaces the value at each path as [`Editor::set`] does for one, with one read and one
    /// check of the result for all of them (the cost of one edit, not one per path). A value
    /// equal to the one there is left as it is.
    ///
    /// # Errors
    /// As [`Editor::set`]; also `ATL-FORMAT-0012` when two paths overlap (the same value, or
    /// one inside the other).
    pub fn set_many(&self, text: &str, edits: &[(Vec<Step>, Value)]) -> Result<String> {
        let (document, root) = self.read(text)?;
        let mut expected = document.value.clone();
        let mut splices = Vec::new();
        for (path, value) in edits {
            let node = self.walk(&root, path)?;
            if model(&document.value, path) == Some(value) {
                continue;
            }
            let rendered = render(text, indent_of(text, node.start), value)?;
            splices.push(Splice {
                at: node.start,
                remove: node.end - node.start,
                text: rendered,
            });
            *model_mut(&mut expected, path).ok_or_else(|| self.bad(path, "no such value"))? =
                value.clone();
        }
        if splices.is_empty() {
            return Ok(text.to_owned());
        }
        splices.sort_by_key(|s| s.at);
        if splices.windows(2).any(|w| w[0].at + w[0].remove > w[1].at) {
            return Err(self.bad(&[], "two edits overlap"));
        }
        self.finish(text, splices, &document.header, expected, &[])
    }

    /// Adds field `name` at the end of the struct at `parent`.
    ///
    /// # Errors
    /// As [`Editor::set`]; also if `parent` is not a struct, `name` is not an identifier or the
    /// struct has the field already.
    pub fn insert_field(
        &self,
        text: &str,
        parent: &[Step],
        name: &str,
        value: &Value,
    ) -> Result<String> {
        let (document, root) = self.read(text)?;
        let node = self.walk(&root, parent)?;
        let Kind::Struct(fields) = &node.kind else {
            return Err(self.bad(parent, "the value is not a struct"));
        };
        let mut full = parent.to_vec();
        full.push(Step::Field(name.to_owned()));
        if !is_identifier(name) {
            return Err(self.bad(&full, "the name is not an identifier"));
        }
        if fields.iter().any(|f| f.name == name) {
            return Err(self.bad(&full, "the struct has this field already"));
        }
        let items = items_of(node);
        let splices = insert(
            text,
            node,
            &items,
            items.len(),
            &Piece::of(Some(name), value),
        )?;
        let mut expected = document.value;
        let Some(Value::Struct(target)) = model_mut(&mut expected, parent) else {
            return Err(self.bad(parent, "the value is not a struct"));
        };
        target.push((name.to_owned(), value.clone()));
        self.finish(text, splices, &document.header, expected, &full)
    }

    /// Adds an element to the list at `list`, at the place `at` names (the rule of
    /// `props[x]: before y { .. }`: `Index(n)` makes the element `list[n]`, the length appends).
    ///
    /// # Errors
    /// As [`Editor::set`]; also if `list` is not a list or `at` names no place.
    pub fn insert_element(
        &self,
        text: &str,
        list: &[Step],
        at: &Position,
        value: &Value,
    ) -> Result<String> {
        let (document, root) = self.read(text)?;
        let node = self.walk(&root, list)?;
        let Kind::List(_) = &node.kind else {
            return Err(self.bad(list, "the value is not a list"));
        };
        let Some(Value::List(elements)) = model(&document.value, list) else {
            return Err(self.bad(list, "the value is not a list"));
        };
        let by_id = |id: &str| {
            elements
                .iter()
                .position(|e| matches!(e.field("id"), Some(Value::Str(s)) if s == id))
                .ok_or_else(|| self.bad(list, &format!("no element has the id `{id}`")))
        };
        let index = match at {
            Position::Index(i) if *i <= elements.len() => *i,
            Position::Index(i) => {
                let reason = format!("index {i} is past the end of {} elements", elements.len());
                return Err(self.bad(list, &reason));
            }
            Position::Before(id) => by_id(id)?,
            Position::After(id) => by_id(id)? + 1,
        };
        let items = items_of(node);
        let splices = insert(text, node, &items, index, &Piece::of(None, value))?;
        let mut expected = document.value;
        let Some(Value::List(target)) = model_mut(&mut expected, list) else {
            return Err(self.bad(list, "the value is not a list"));
        };
        target.insert(index, value.clone());
        let mut full = list.to_vec();
        full.push(Step::Index(index));
        self.finish(text, splices, &document.header, expected, &full)
    }

    /// Removes the field at `path` with the comment lines directly above it and the comment
    /// after it on its line.
    ///
    /// # Errors
    /// As [`Editor::set`]; also if the last step of `path` is not a field.
    pub fn remove_field(&self, text: &str, path: &[Step]) -> Result<String> {
        self.remove(text, path, true)
    }

    /// Removes the element at `path` with the comment lines directly above it and the comment
    /// after it on its line.
    ///
    /// # Errors
    /// As [`Editor::set`]; also if the last step of `path` is not a list index.
    pub fn remove_element(&self, text: &str, path: &[Step]) -> Result<String> {
        self.remove(text, path, false)
    }

    fn remove(&self, text: &str, path: &[Step], field: bool) -> Result<String> {
        let (document, root) = self.read(text)?;
        let node = self.walk(&root, path)?;
        let Some((last, parent_path)) = path.split_last() else {
            return Err(self.bad(path, "the content itself cannot be removed"));
        };
        if matches!(last, Step::Field(_)) != field {
            let what = if field { "a field" } else { "a list element" };
            return Err(self.bad(path, &format!("the last step is not {what}")));
        }
        let parent = self.walk(&root, parent_path)?;
        let items = items_of(parent);
        let position = match (&parent.kind, last) {
            (Kind::Struct(fields), Step::Field(name)) => {
                fields.iter().position(|f| &f.name == name)
            }
            (_, Step::Index(i)) => Some(*i),
            _ => None,
        }
        .filter(|i| items.get(*i).is_some_and(|item| item.end == node.end))
        .ok_or_else(|| self.bad(path, "the value could not be located"))?;
        let splices = remove_item(text, &items, position);
        let mut expected = document.value;
        match (model_mut(&mut expected, parent_path), last) {
            (Some(Value::Struct(fields)), Step::Field(name)) => fields.retain(|f| &f.0 != name),
            (Some(Value::List(elements)), Step::Index(i)) => {
                elements.remove(*i);
            }
            _ => return Err(self.bad(path, "the value could not be located")),
        }
        self.finish(text, splices, &document.header, expected, path)
    }
}

/// What an insert adds: a value to write, or text cut from the document with the comment lines
/// that were directly above it and the comment that followed it on its line.
struct Piece<'a> {
    above: &'a str,
    trailing: &'a str,
    name: Option<&'a str>,
    body: Body<'a>,
}

enum Body<'a> {
    Value(&'a Value),
    Text(&'a str),
}

impl<'a> Piece<'a> {
    fn of(name: Option<&'a str>, value: &'a Value) -> Self {
        Self {
            above: "",
            trailing: "",
            name,
            body: Body::Value(value),
        }
    }

    fn entry(&self, text: &str, base: &str) -> Result<String> {
        match self.body {
            Body::Value(value) => entry(text, base, self.name, value),
            Body::Text(cut) => Ok(cut.to_owned()),
        }
    }
}

/// The splices that add an item at `index` of the items of `container`. The comments of a cut
/// piece go with it where the new item gets lines of its own.
fn insert(
    text: &str,
    container: &Node,
    items: &[Item],
    index: usize,
    piece: &Piece<'_>,
) -> Result<Vec<Splice>> {
    let (above, trailing) = (piece.above, piece.trailing);
    let eol = eol_of(text);
    let (open, close) = (container.start, container.end - 1);
    if let Some(item) = items.get(index) {
        let base = indent_of(text, item.start);
        let entry = piece.entry(text, base)?;
        if starts_line(text, item.start) {
            let at = attached_start(text, line_start(text, item.start));
            let line = format!("{above}{base}{entry},{trailing}{eol}");
            return Ok(vec![splice(at, 0, line)]);
        }
        return Ok(vec![splice(item.start, 0, format!("{entry}, "))]);
    }
    let Some(last) = items.last() else {
        if starts_line(text, close) {
            let base = format!("{}  ", indent_of(text, close));
            let entry = piece.entry(text, &base)?;
            let at = line_start(text, close);
            let line = format!("{above}{base}{entry},{trailing}{eol}");
            return Ok(vec![splice(at, 0, line)]);
        }
        let entry = piece.entry(text, indent_of(text, open))?;
        return Ok(vec![splice(
            open + 1,
            close - open - 1,
            format!(" {entry} "),
        )]);
    };
    let after = skip_space(text, last.end);
    let comma = text[after..].starts_with(',').then_some(after);
    let line_end = text[last.end..close].find('\n').map(|n| last.end + n + 1);
    if let Some(line_end) = line_end {
        let base = if starts_line(text, last.start) {
            indent_of(text, last.start).to_owned()
        } else {
            format!("{}  ", indent_of(text, open))
        };
        let entry = piece.entry(text, &base)?;
        let mut out = Vec::new();
        if comma.is_none() {
            out.push(splice(last.end, 0, ",".to_owned()));
        }
        let tail = if comma.is_some() { "," } else { "" };
        let line = format!("{above}{base}{entry}{tail}{trailing}{eol}");
        out.push(splice(line_end, 0, line));
        return Ok(out);
    }
    let entry = piece.entry(text, indent_of(text, open))?;
    Ok(vec![match comma {
        Some(c) => splice(c + 1, 0, format!(" {entry},")),
        None => splice(last.end, 0, format!(", {entry}")),
    }])
}

/// The text of `value` for a line that starts with `base`, with the line ending of `text`.
fn render(text: &str, base: &str, value: &Value) -> Result<String> {
    let mut out = String::new();
    write_value(&mut out, value, 0)?;
    Ok(out.replace('\n', &format!("{}{base}", eol_of(text))))
}

/// The entry of a new item: `name: value` or `value`.
fn entry(text: &str, base: &str, name: Option<&str>, value: &Value) -> Result<String> {
    let rendered = render(text, base, value)?;
    Ok(match name {
        Some(n) => format!("{n}: {rendered}"),
        None => rendered,
    })
}

fn splice(at: usize, remove: usize, text: String) -> Splice {
    Splice { at, remove, text }
}

/// The splices that remove item `k`: its lines when it has them to itself, else just the item
/// and the comma that separates it.
fn remove_item(text: &str, items: &[Item], k: usize) -> Vec<Splice> {
    let item = &items[k];
    let after = skip_blank(text, item.end);
    let comma = text[after..].starts_with(',');
    let past = if comma { after + 1 } else { item.end };
    if starts_line(text, item.start) {
        if let Some(next) = rest_of_line(text, past) {
            let at = attached_start(text, line_start(text, item.start));
            let mut out = vec![splice(at, next - at, String::new())];
            // The new last item keeps the style of the old one: no trailing comma.
            if let Some(previous) = k.checked_sub(1).map(|p| &items[p]).filter(|_| !comma) {
                let at = skip_blank(text, previous.end);
                if text[at..].starts_with(',') {
                    out.push(splice(at, 1, String::new()));
                }
            }
            return out;
        }
    }
    if comma {
        let end = skip_blank(text, past);
        return vec![splice(item.start, end - item.start, String::new())];
    }
    let from = k.checked_sub(1).map_or(item.start, |p| items[p].end);
    vec![splice(from, item.end - from, String::new())]
}
