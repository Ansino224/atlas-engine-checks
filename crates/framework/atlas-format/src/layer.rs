//! Layers: a document seen as a list of edits to apply on top of what it extends.
//!
//! ```text
//! //! atlas config 1
//! extends "base.config.atl"
//! {
//!   gfx.quality: "low",          // sets one field (a path of identifiers)
//!   gfx: { vsync: false },       // merges into the struct that is already there
//!   replace tags: ["a"],         // replaces instead of merging
//!   unset engine.threads,        // removes a field the parents defined
//! }
//! ```
//! A plain document (no `extends`, only `name: value` entries) is a layer too: its entries set
//! the fields of an empty struct, so one reader serves both.
//!
//! A path segment may name a list element by the `id` field it carries: `props[rock1].hp: 5`
//! changes one field of the element whose `id` is `rock1`, `props[rock2]: { id: "rock2", hp: 3 }`
//! adds that element at the end of the list (or merges into it if it exists),
//! `props[rock3]: before rock1 { id: "rock3" }` (also `after <id>` and `at <index>`) adds it at
//! that place, and `unset props[rock1]` removes it. Elements are found by identity, not by position, so a
//! parent that inserts or removes other elements does not move what a child layer edits.
//!
//! Applying edits: `name: value` merges when the field and the value are both structs (field by
//! field, recursively) and replaces otherwise; `replace name: value` always replaces; `unset
//! name` removes the field and is an error if it does not exist (a typo must not pass silently).
//! Missing structs along a path are created; a path through a value that is not a struct is an
//! error. Edits are applied in the order of the text, parents first.

use std::fmt::Write as _;

use atlas_core::{AtlasError, Diagnostic, Result, Span};
use atlas_reflect::Value;

use crate::errors::UNWRITABLE;
use crate::{write, Header};

/// What an edit does.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// Set the field, merging structs.
    Set(Value),
    /// Set the field, replacing whatever was there.
    Replace(Value),
    /// Remove the field.
    Unset,
    /// Set the field to a fragment, a document that [`crate::resolve`] reads and resolves, with
    /// arguments. Only `resolve` can apply it.
    Use(Use),
    /// Add a list element at a chosen place (`props[rock3]: before rock1 { .. }`). The path must
    /// end with a list identifier. If the element exists already this merges into it exactly
    /// like [`Op::Set`] and the position is ignored.
    Insert(Position, Value),
}

/// Where a new list element goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Position {
    /// Just before the element with this `id`.
    Before(String),
    /// Just after the element with this `id`.
    After(String),
    /// At this index: the new element ends up at `list[index]`; the length itself appends.
    Index(usize),
}

/// A `use "fragment.atl" { argument: value }` edit: the value of another document, with some of
/// its top-level fields given other values.
#[derive(Clone, Debug, PartialEq)]
pub struct Use {
    /// The path of the fragment, relative to the directory of the file that uses it.
    pub path: String,
    /// Values for fields the fragment defines, applied in order (structs merge).
    pub args: Vec<(String, Value)>,
}

/// One edit: an operation on the field at a path.
#[derive(Clone, Debug)]
pub struct Edit {
    /// The path of identifiers (`gfx.vsync` is `["gfx", "vsync"]`), at least one.
    pub path: Vec<String>,
    /// What to do.
    pub op: Op,
    /// Where it was written, for diagnostics.
    pub span: Span,
}

impl PartialEq for Edit {
    /// Two edits are equal when they do the same thing; where they were written does not count.
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path && self.op == other.op
    }
}

/// An `extends "path"` directive.
#[derive(Clone, Debug)]
pub struct Extends {
    /// The path of the parent, relative to the directory of this file.
    pub path: String,
    /// Where it was written.
    pub span: Span,
}

impl PartialEq for Extends {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
    }
}

/// A document as a layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// The header.
    pub header: Header,
    /// The parents, applied in order before this layer's edits.
    pub extends: Vec<Extends>,
    /// The edits, in the order they are applied.
    pub edits: Vec<Edit>,
}

/// Writes a layer as canonical text: the header, one `extends` line per parent, then one edit
/// per line.
///
/// # Errors
/// `ATL-FORMAT-0008` for an invalid type, a path segment that is not an identifier or an
/// `extends` path with a line break.
pub fn layer_to_text(layer: &Layer) -> Result<String> {
    let header = write::header_line(&layer.header)?;
    let mut out = header;
    for parent in &layer.extends {
        if parent.path.contains(['\n', '\r']) {
            return Err(refuse("an extends path has a line break"));
        }
        out.push_str("extends ");
        write::string(&mut out, &parent.path);
        out.push('\n');
    }
    out.push_str("{\n");
    for edit in &layer.edits {
        if edit.path.is_empty() || !edit.path.iter().all(|s| write::is_segment(s)) {
            return Err(refuse(&format!(
                "`{}` is not a path of identifiers",
                edit.path.join(".")
            )));
        }
        let path = edit.path.join(".");
        match &edit.op {
            Op::Insert(position, value) => {
                if !path.ends_with(']') || !position_writable(position) {
                    return Err(refuse(&format!(
                        "`{path}` cannot carry that insertion position"
                    )));
                }
                let _ = write!(out, "  {path}: ");
                match position {
                    Position::Before(id) => {
                        let _ = write!(out, "before {id} ");
                    }
                    Position::After(id) => {
                        let _ = write!(out, "after {id} ");
                    }
                    Position::Index(index) => {
                        let _ = write!(out, "at {index} ");
                    }
                }
                write::value(&mut out, value, 1)?;
            }
            Op::Set(value) => {
                let _ = write!(out, "  {path}: ");
                write::value(&mut out, value, 1)?;
            }
            Op::Replace(value) => {
                let _ = write!(out, "  replace {path}: ");
                write::value(&mut out, value, 1)?;
            }
            Op::Unset => {
                let _ = write!(out, "  unset {path}");
            }
            Op::Use(fragment) => {
                if fragment.path.contains(['\n', '\r']) {
                    return Err(refuse("a use path has a line break"));
                }
                let _ = write!(out, "  {path}: use ");
                write::string(&mut out, &fragment.path);
                if !fragment.args.is_empty() {
                    out.push(' ');
                    write::value(&mut out, &Value::Struct(fragment.args.clone()), 1)?;
                }
            }
        }
        out.push_str(",\n");
    }
    out.push_str("}\n");
    Ok(out)
}

/// Whether the position can be read back: an anchor is a list identifier.
fn position_writable(position: &Position) -> bool {
    match position {
        Position::Index(_) => true,
        Position::Before(id) | Position::After(id) => write::is_key(id),
    }
}

fn refuse(reason: &str) -> AtlasError {
    AtlasError::coded(Diagnostic::new(
        &UNWRITABLE,
        &[("reason", reason.to_owned())],
    ))
}
