//! Composition: resolving a document and everything it extends into one value.
//!
//! A file is applied once, at its first appearance (parents in the order of the `extends`
//! lines, each before the file that names it); a file that is reached again through another
//! parent is skipped, so a shared base cannot undo the overrides of a file applied before the
//! second visit. A cycle is an error that names the files in it. Paths are confined to the
//! project: they are relative, use `/`, and cannot climb out of the root (an untrusted
//! document must not read files outside its project). Every file read is limited like any other
//! document, and so are the length of a chain and the number of files.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use atlas_core::{AtlasError, Diagnostic, Result, Span};
use atlas_reflect::Value;

use crate::errors::{
    BAD_EDIT, BAD_USE, CYCLE, EXTENDS_MISMATCH, LIMIT_EXCEEDED, PATH_ESCAPES, SOURCE,
};
use crate::{parse_layer, Document, Edit, Layer, Limits, Op, Position, Use};

/// Where files come from. Paths are normalised (`a/b.atl`, no `..`, no leading `/`).
pub trait Source {
    /// The text of a file.
    ///
    /// # Errors
    /// Any error; [`resolve`] reports it as `ATL-FORMAT-0014` with the span of the `extends`.
    fn read(&self, path: &str) -> std::result::Result<String, String>;
}

/// Files in memory, for tests and tools.
#[derive(Clone, Debug, Default)]
pub struct MemorySource(pub BTreeMap<String, String>);

impl Source for MemorySource {
    fn read(&self, path: &str) -> std::result::Result<String, String> {
        self.0
            .get(path)
            .cloned()
            .ok_or_else(|| "no such file".to_owned())
    }
}

/// The files under a directory.
#[derive(Clone, Debug)]
pub struct DirectorySource {
    root: PathBuf,
}

impl DirectorySource {
    /// Files below `root`.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }
}

impl Source for DirectorySource {
    fn read(&self, path: &str) -> std::result::Result<String, String> {
        let mut full = self.root.clone();
        full.extend(path.split('/'));
        std::fs::read_to_string(full).map_err(|e| e.to_string())
    }
}

/// Limits of composition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComposeLimits {
    /// Longest chain of `extends` (a file, its parent, its parent's parent...).
    pub max_chain: usize,
    /// Files read for one resolution.
    pub max_files: usize,
}

impl Default for ComposeLimits {
    fn default() -> Self {
        Self {
            max_chain: 16,
            max_files: 256,
        }
    }
}

fn refuse(
    code: &'static atlas_core::ErrorInfo,
    args: &[(&str, String)],
    span: Option<Span>,
) -> AtlasError {
    let diagnostic = Diagnostic::new(code, args);
    AtlasError::coded(match span {
        Some(span) => diagnostic.with_span(span),
        None => diagnostic,
    })
}

/// Joins `relative` to the directory of the file `from` (empty for the root of the project) and
/// normalises the result.
///
/// # Errors
/// `ATL-FORMAT-0011` if the path is absolute, contains a backslash, a drive letter, a NUL or an
/// empty segment, or climbs above the root.
pub fn join_path(from: &str, relative: &str) -> Result<String> {
    let escape = |why: &str| {
        refuse(
            &PATH_ESCAPES,
            &[("path", relative.to_owned()), ("reason", why.to_owned())],
            None,
        )
    };
    if relative.is_empty() || relative.starts_with('/') || relative.contains(['\\', ':', '\0']) {
        return Err(escape("it must be relative and use `/`"));
    }
    let mut parts: Vec<&str> = match from.rsplit_once('/') {
        Some((dir, _)) => dir.split('/').collect(),
        None => Vec::new(),
    };
    for segment in relative.split('/') {
        match segment {
            "" => return Err(escape("it has an empty segment")),
            "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(escape("it climbs above the root of the project"));
                }
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        return Err(escape("it names no file"));
    }
    Ok(parts.join("/"))
}

fn bad_edit(file: &str, edit: &Edit, reason: &str) -> AtlasError {
    refuse(
        &BAD_EDIT,
        &[
            ("file", file.to_owned()),
            ("path", edit.path.join(".")),
            ("reason", reason.to_owned()),
        ],
        Some(edit.span.clone()),
    )
}

/// Merges `new` into `old`: structs field by field (recursively), anything else replaces.
fn merge(old: &mut Value, new: &Value) {
    if let (Value::Struct(old_fields), Value::Struct(new_fields)) = (&mut *old, new) {
        for (name, value) in new_fields {
            match old_fields.iter_mut().find(|(n, _)| n == name) {
                Some((_, slot)) => merge(slot, value),
                None => old_fields.push((name.clone(), value.clone())),
            }
        }
    } else {
        *old = new.clone();
    }
}

/// A path segment split into the field name and, for a list element, its identifier.
fn split_segment(segment: &str) -> (&str, Option<&str>) {
    match segment.strip_suffix(']').and_then(|s| s.split_once('[')) {
        Some((name, key)) => (name, Some(key)),
        None => (segment, None),
    }
}

/// The text an element's `id` is matched against: strings as they are, integers in decimal.
fn id_text(element: &Value) -> Option<String> {
    match element.field("id")? {
        Value::Str(text) => Some(text.clone()),
        Value::Int(n) => Some(n.to_string()),
        Value::UInt(n) => Some(n.to_string()),
        _ => None,
    }
}

/// The position of the element whose `id` is `key`: `Ok(None)` if there is none, `Err` if two
/// elements have it (an edit would be ambiguous).
fn element_position(items: &[Value], key: &str) -> std::result::Result<Option<usize>, ()> {
    let mut found = None;
    for (at, item) in items.iter().enumerate() {
        if id_text(item).as_deref() == Some(key) {
            if found.is_some() {
                return Err(());
            }
            found = Some(at);
        }
    }
    Ok(found)
}

/// Goes one level down a path: into a field that is a struct, or into the element of a list
/// that has the identifier in the segment.
fn descend<'a>(
    level: &'a mut Vec<(String, Value)>,
    depth: usize,
    file: &str,
    edit: &Edit,
) -> Result<&'a mut Vec<(String, Value)>> {
    let (name, key) = split_segment(&edit.path[depth]);
    let shown = edit.path[..=depth].join(".");
    let at = match level.iter().position(|(n, _)| n == name) {
        Some(at) => at,
        None if key.is_none() && !matches!(edit.op, Op::Unset) => {
            level.push((name.to_owned(), Value::Struct(Vec::new())));
            level.len() - 1
        }
        None => return Err(bad_edit(file, edit, &format!("`{shown}` does not exist"))),
    };
    let slot = &mut level[at].1;
    let target = match key {
        None => slot,
        Some(key) => {
            let Value::List(items) = slot else {
                return Err(bad_edit(file, edit, &format!("`{name}` is not a list")));
            };
            let found = element_position(items, key).map_err(|()| ambiguous(file, edit, key))?;
            let Some(index) = found else {
                return Err(no_element(file, edit, key));
            };
            &mut items[index]
        }
    };
    match target {
        Value::Struct(inner) => Ok(inner),
        _ => Err(bad_edit(
            file,
            edit,
            &format!("`{shown}` holds a value, not a struct"),
        )),
    }
}

fn unexpanded(file: &str, edit: &Edit) -> AtlasError {
    bad_edit(
        file,
        edit,
        "a `use` is expanded by `resolve`, which reads the fragment",
    )
}

fn ambiguous(file: &str, edit: &Edit, key: &str) -> AtlasError {
    bad_edit(
        file,
        edit,
        &format!("two elements have id `{key}`, so the edit would be ambiguous"),
    )
}

fn no_element(file: &str, edit: &Edit, key: &str) -> AtlasError {
    bad_edit(
        file,
        edit,
        &format!("there is no element with id `{key}` (add it first with a `[{key}]: {{ id: .. }}` edit)"),
    )
}

/// Checks that `value` can be the element `key`: a struct that carries `id: key` (or, when it
/// `may_omit_id`, one that carries no `id` at all).
fn check_element(
    value: &Value,
    key: &str,
    may_omit_id: bool,
    file: &str,
    edit: &Edit,
) -> Result<()> {
    if !matches!(value, Value::Struct(_)) {
        return Err(bad_edit(
            file,
            edit,
            &format!("the value of `[{key}]` must be a struct"),
        ));
    }
    match (id_text(value), value.field("id")) {
        (Some(id), _) if id == key => Ok(()),
        (None, None) if may_omit_id => Ok(()),
        _ => Err(bad_edit(
            file,
            edit,
            &format!("the element must have the field `id: {key}`"),
        )),
    }
}

/// The index a new element goes to: next to its anchor, or the index asked for.
fn insertion_index(items: &[Value], position: &Position, file: &str, edit: &Edit) -> Result<usize> {
    let (anchor, shift) = match position {
        Position::Index(index) if *index <= items.len() => return Ok(*index),
        Position::Index(index) => {
            return Err(bad_edit(
                file,
                edit,
                &format!(
                    "the position is index {index}, but the list has {} elements (an index may be at most the length)",
                    items.len()
                ),
            ));
        }
        Position::Before(anchor) => (anchor, 0),
        Position::After(anchor) => (anchor, 1),
    };
    match element_position(items, anchor).map_err(|()| ambiguous(file, edit, anchor))? {
        Some(at) => Ok(at + shift),
        None => Err(no_element(file, edit, anchor)),
    }
}

/// Applies the last segment of an edit when it names a list element.
fn apply_to_element(
    level: &mut Vec<(String, Value)>,
    name: &str,
    key: &str,
    file: &str,
    edit: &Edit,
) -> Result<()> {
    let at = match level.iter().position(|(n, _)| n == name) {
        Some(at) => at,
        None if matches!(edit.op, Op::Unset) => {
            return Err(bad_edit(file, edit, &format!("`{name}` does not exist")));
        }
        None => {
            level.push((name.to_owned(), Value::List(Vec::new())));
            level.len() - 1
        }
    };
    let Value::List(items) = &mut level[at].1 else {
        return Err(bad_edit(file, edit, &format!("`{name}` is not a list")));
    };
    let found = element_position(items, key).map_err(|()| ambiguous(file, edit, key))?;
    match (&edit.op, found) {
        (Op::Unset, Some(index)) => {
            items.remove(index);
        }
        (Op::Unset, None) => return Err(no_element(file, edit, key)),
        (Op::Use(_), _) => return Err(unexpanded(file, edit)),
        (Op::Set(value) | Op::Insert(_, value), Some(index)) => {
            check_element(value, key, true, file, edit)?;
            merge(&mut items[index], value);
        }
        (Op::Replace(value), Some(index)) => {
            check_element(value, key, false, file, edit)?;
            items[index] = value.clone();
        }
        (Op::Set(value) | Op::Replace(value), None) => {
            check_element(value, key, false, file, edit)?;
            items.push(value.clone());
        }
        (Op::Insert(position, value), None) => {
            check_element(value, key, false, file, edit)?;
            let at = insertion_index(items, position, file, edit)?;
            items.insert(at, value.clone());
        }
    }
    Ok(())
}

/// Applies one edit to a struct.
///
/// # Errors
/// `ATL-FORMAT-0012` if the path goes through a value that is not a struct, an `unset` names a
/// field or a list element that does not exist, a `use` (only [`resolve`] can expand it), a list identifier is used on something that is
/// not a list or matches two elements, or an element is not a struct carrying its own `id`.
pub fn apply_edit(root: &mut Vec<(String, Value)>, file: &str, edit: &Edit) -> Result<()> {
    if matches!(edit.op, Op::Use(_)) {
        return Err(unexpanded(file, edit));
    }
    let (last, parents) = edit
        .path
        .split_last()
        .ok_or_else(|| bad_edit(file, edit, "the path is empty"))?;
    let mut level = root;
    for depth in 0..parents.len() {
        level = descend(level, depth, file, edit)?;
    }
    let (name, key) = split_segment(last);
    if let Some(key) = key {
        return apply_to_element(level, name, key, file, edit);
    }
    if matches!(edit.op, Op::Insert(..)) {
        return Err(bad_edit(
            file,
            edit,
            "a position needs a path that ends with a list element (`xs[id]`)",
        ));
    }
    let existing = level.iter().position(|(n, _)| n == name);
    match &edit.op {
        Op::Unset => match existing {
            Some(at) => {
                level.remove(at);
            }
            None => {
                return Err(bad_edit(
                    file,
                    edit,
                    "there is no such field to unset (a typo, or a parent that does not define it)",
                ));
            }
        },
        Op::Set(value) => match existing {
            Some(at) => merge(&mut level[at].1, value),
            None => level.push((name.to_owned(), value.clone())),
        },
        Op::Replace(value) => match existing {
            Some(at) => level[at].1 = value.clone(),
            None => level.push((name.to_owned(), value.clone())),
        },
        Op::Use(_) | Op::Insert(..) => return Err(unexpanded(file, edit)),
    }
    Ok(())
}

struct Resolver<'a> {
    source: &'a dyn Source,
    limits: &'a Limits,
    compose: &'a ComposeLimits,
    included: BTreeSet<String>,
    /// The layers in the order they are applied, with the file each came from.
    order: Vec<(String, Layer)>,
}

impl Resolver<'_> {
    fn visit(&mut self, file: &str, stack: &mut Vec<String>, from: Option<&Span>) -> Result<()> {
        if let Some(at) = stack.iter().position(|f| f == file) {
            let mut cycle: Vec<&str> = stack[at..].iter().map(String::as_str).collect();
            cycle.push(file);
            return Err(refuse(
                &CYCLE,
                &[("cycle", cycle.join(" -> "))],
                from.cloned(),
            ));
        }
        if self.included.contains(file) {
            return Ok(());
        }
        if stack.len() >= self.compose.max_chain {
            return Err(refuse(
                &LIMIT_EXCEEDED,
                &[
                    ("file", file.to_owned()),
                    (
                        "limit",
                        format!("a chain of {} files", self.compose.max_chain),
                    ),
                    (
                        "detail",
                        format!("`{}` extends one more level", stack.join(" -> ")),
                    ),
                ],
                from.cloned(),
            ));
        }
        if self.order.len() + stack.len() >= self.compose.max_files {
            return Err(refuse(
                &LIMIT_EXCEEDED,
                &[
                    ("file", file.to_owned()),
                    ("limit", format!("{} files", self.compose.max_files)),
                    ("detail", "the document reads more files".to_owned()),
                ],
                from.cloned(),
            ));
        }
        let text = self.source.read(file).map_err(|reason| {
            refuse(
                &SOURCE,
                &[("path", file.to_owned()), ("reason", reason)],
                from.cloned(),
            )
        })?;
        let layer = parse_layer(file, &text, self.limits)?;
        stack.push(file.to_owned());
        for parent in &layer.extends {
            let target = join_path(file, &parent.path).map_err(|e| match e {
                AtlasError::Coded(d) => AtlasError::coded(d.with_span(parent.span.clone())),
                other => other,
            })?;
            self.visit(&target, stack, Some(&parent.span))?;
            if let Some((_, parent_layer)) = self.order.iter().find(|(f, _)| *f == target) {
                if parent_layer.header.doc_type != layer.header.doc_type {
                    return Err(refuse(
                        &EXTENDS_MISMATCH,
                        &[
                            ("file", file.to_owned()),
                            ("found", layer.header.doc_type.clone()),
                            ("parent", target),
                            ("expected", parent_layer.header.doc_type.clone()),
                        ],
                        Some(parent.span.clone()),
                    ));
                }
            }
        }
        stack.pop();
        self.included.insert(file.to_owned());
        self.order.push((file.to_owned(), layer));
        Ok(())
    }
}

/// Resolves `root_file` and everything it extends into one document: the header of the root file
/// and the value that all the edits, parents first, produce from an empty struct.
///
/// # Errors
/// The errors of reading and parsing each file, `ATL-FORMAT-0010` for a cycle, `0011` for a path
/// that leaves the project, `0012` for an edit that cannot apply, `0013` for a parent of
/// another document type, `0014` for a file that cannot be read, and `0002` for a chain or a
/// number of files above the limits.
pub fn resolve(
    source: &dyn Source,
    root_file: &str,
    limits: &Limits,
    compose: &ComposeLimits,
) -> Result<Document> {
    let mut budget = compose.max_files;
    resolve_with(source, root_file, limits, compose, &[], &mut budget)
}

/// Resolves a document; `active` are the files whose `use` led here (so a fragment that uses
/// its user again is a cycle) and `budget` the fragments that may still be expanded.
fn resolve_with(
    source: &dyn Source,
    root_file: &str,
    limits: &Limits,
    compose: &ComposeLimits,
    active: &[String],
    budget: &mut usize,
) -> Result<Document> {
    let root = join_path("", root_file)?;
    let mut resolver = Resolver {
        source,
        limits,
        compose,
        included: BTreeSet::new(),
        order: Vec::new(),
    };
    resolver.visit(&root, &mut active.to_vec(), None)?;
    let mut fields: Vec<(String, Value)> = Vec::new();
    for (file, layer) in &resolver.order {
        for edit in &layer.edits {
            if let Op::Use(fragment) = &edit.op {
                let mut chain = active.to_vec();
                chain.push(file.clone());
                let value = expand_use(
                    source, limits, compose, &chain, budget, file, edit, fragment,
                )?;
                let expanded = Edit {
                    path: edit.path.clone(),
                    op: Op::Set(value),
                    span: edit.span.clone(),
                };
                apply_edit(&mut fields, file, &expanded)?;
            } else {
                apply_edit(&mut fields, file, edit)?;
            }
        }
    }
    let header = resolver
        .order
        .last()
        .map(|(_, layer)| layer.header.clone())
        .ok_or_else(|| AtlasError::Internal("nothing was resolved".into()))?;
    Ok(Document {
        header,
        value: Value::Struct(fields),
    })
}

/// The value of a fragment with its arguments applied.
#[expect(
    clippy::too_many_arguments,
    reason = "the pieces of one resolution, passed through"
)]
fn expand_use(
    source: &dyn Source,
    limits: &Limits,
    compose: &ComposeLimits,
    chain: &[String],
    budget: &mut usize,
    file: &str,
    edit: &Edit,
    fragment: &Use,
) -> Result<Value> {
    let target = join_path(file, &fragment.path).map_err(|e| match e {
        AtlasError::Coded(d) => AtlasError::coded(d.with_span(edit.span.clone())),
        other => other,
    })?;
    if *budget == 0 {
        return Err(refuse(
            &LIMIT_EXCEEDED,
            &[
                ("file", file.to_owned()),
                ("limit", format!("{} fragments", compose.max_files)),
                ("detail", format!("`{target}` would be one more")),
            ],
            Some(edit.span.clone()),
        ));
    }
    *budget -= 1;
    let mut value = resolve_with(source, &target, limits, compose, chain, budget)
        .map_err(|e| match e {
            AtlasError::Coded(d) if d.span.is_none() => {
                AtlasError::coded(d.with_span(edit.span.clone()))
            }
            other => other,
        })?
        .value;
    let bad_use = |reason: String| {
        refuse(
            &BAD_USE,
            &[
                ("fragment", target.clone()),
                ("file", file.to_owned()),
                ("reason", reason),
            ],
            Some(edit.span.clone()),
        )
    };
    for (name, arg) in &fragment.args {
        let slot = match &mut value {
            Value::Struct(fields) => fields.iter_mut().find(|(n, _)| n == name),
            _ => None,
        };
        let Some((_, slot)) = slot else {
            return Err(bad_use(format!(
                "it has no field `{name}` to give a value to"
            )));
        };
        merge(slot, arg);
    }
    Ok(value)
}
