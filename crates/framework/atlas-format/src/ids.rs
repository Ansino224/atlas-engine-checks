//! Stable identifiers and references.
//!
//! ```text
//! entity: { id: "ent_9q2x8", name: "Sun" },
//! light:  { target: { ref: "ent_9q2x8" } },       // refers to an element by identifier
//! look:   { material: { ref: "assets/rock.material.atl" } },  // refers to a file
//! ```
//!
//! A **stable identifier** is `<prefix>_<body>`: a prefix of 1 to 8 lowercase letters that says
//! what kind of thing it names, an underscore, and 5 to 16 lowercase letters or digits. It is
//! stored in the file itself (no `.meta` files), and moving or renaming a file never changes it.
//! [`StableId::derive`] makes one from a seed (a path, a name, a counter) with no randomness, so
//! the same seed always gives the same identifier and diffs stay clean.
//!
//! A struct whose `id` field is a text in that shape *has* that identifier; any other `id` (a list
//! key such as `rock1`, a number) is an ordinary field. A **reference** is a struct with the one
//! field `ref`: a text with a `/` or a `.` is a file (relative to the project root, confined to
//! it), an empty text names nothing (a link that is not set), any other text must be an identifier.

use std::collections::BTreeMap;

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_math::fnv1a64;
use atlas_reflect::Value;

use crate::compose::join_path;
use crate::errors::{BAD_ID, DUPLICATE_ID, UNRESOLVED_REF};

/// Longest prefix of an identifier.
const PREFIX_MAX: usize = 8; // fixed: a short kind tag keeps identifiers readable in diffs
/// Shortest part after the underscore.
const BODY_MIN: usize = 5; // fixed: below this, accidental collisions are too likely
/// Longest part after the underscore.
const BODY_MAX: usize = 16; // fixed: 16 digits hold the 64 bits a hash gives
/// Digits of a derived identifier.
const DERIVED_LEN: usize = 12; // fixed: 12 base-32 digits are 60 bits of the hash
/// The 32 symbols of a derived identifier, without `i`, `l`, `o` and `u` (Crockford).
const ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz"; // fixed: base 32 of 5 bits per digit
/// Separates the prefix from the seed in the hash input, so `("ab", "c")` and `("a", "bc")` differ.
const SEPARATOR: u8 = 0x1f; // fixed: the ASCII unit separator, which no prefix contains

/// A stable identifier such as `ent_9q2x8`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StableId(String);

fn bad_id(text: &str, reason: &str) -> AtlasError {
    AtlasError::coded(Diagnostic::new(
        &BAD_ID,
        &[("id", text.to_owned()), ("reason", reason.to_owned())],
    ))
}

fn valid_prefix(prefix: &str) -> bool {
    (1..=PREFIX_MAX).contains(&prefix.len()) && prefix.bytes().all(|b| b.is_ascii_lowercase())
}

impl StableId {
    /// Reads an identifier.
    ///
    /// # Errors
    /// `ATL-FORMAT-0018` with the reason.
    pub fn parse(text: &str) -> Result<Self> {
        let Some((prefix, body)) = text.split_once('_') else {
            return Err(bad_id(
                text,
                "it has no underscore between the prefix and the rest",
            ));
        };
        if !valid_prefix(prefix) {
            return Err(bad_id(text, "the prefix is 1 to 8 lowercase letters"));
        }
        let body_ok = (BODY_MIN..=BODY_MAX).contains(&body.len())
            && body
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
        if !body_ok {
            return Err(bad_id(
                text,
                "the part after the underscore is 5 to 16 lowercase letters or digits",
            ));
        }
        Ok(Self(text.to_owned()))
    }

    /// The identifier a seed always gives for a prefix: the hash of both, in 12 base-32 digits.
    /// Nothing random, so a tool that regenerates a document keeps its identifiers. Two seeds can
    /// collide (about one in 10^18); [`index_ids`] catches it as a duplicate.
    ///
    /// # Errors
    /// `ATL-FORMAT-0018` if the prefix is not 1 to 8 lowercase letters.
    pub fn derive(prefix: &str, seed: &[u8]) -> Result<Self> {
        if !valid_prefix(prefix) {
            return Err(bad_id(prefix, "the prefix is 1 to 8 lowercase letters"));
        }
        let mut input = prefix.as_bytes().to_vec();
        input.push(SEPARATOR);
        input.extend_from_slice(seed);
        let hash = fnv1a64(&input);
        let mut text = String::from(prefix);
        text.push('_');
        for digit in 0..DERIVED_LEN {
            let index = usize::try_from((hash >> (5 * digit)) & 31).unwrap_or(0);
            text.push(char::from(ALPHABET[index]));
        }
        Ok(Self(text))
    }

    /// The text of the identifier.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The part before the underscore.
    #[must_use]
    pub fn prefix(&self) -> &str {
        self.0.split_once('_').map_or("", |(prefix, _)| prefix)
    }
}

/// The identifiers of a document and where each one is (the path of the struct that has it).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IdIndex(pub BTreeMap<StableId, String>);

/// What a reference points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// An element of the document.
    Id(StableId),
    /// A file of the project, as written.
    File(String),
}

/// One reference and where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    /// The path of the reference struct.
    pub path: String,
    /// What it points at.
    pub target: Target,
}

/// The text of the one field of a reference struct, if `value` is one.
fn ref_text(value: &Value) -> Option<&str> {
    match value {
        Value::Struct(fields) => match fields.as_slice() {
            [(name, Value::Str(text))] if name == "ref" => Some(text),
            _ => None,
        },
        _ => None,
    }
}

fn is_file_ref(text: &str) -> bool {
    text.contains(['/', '.'])
}

/// `parent.field` or `parent[index]`.
fn child_path(parent: &str, step: &str) -> String {
    if step.starts_with('[') || parent.is_empty() {
        format!("{parent}{step}")
    } else {
        format!("{parent}.{step}")
    }
}

/// Calls `visit(path, value)` for every struct and list under `root` (the root included) in
/// document order, without recursion (a value built by hand can be deeper than the parser allows).
pub(crate) fn walk(root: &Value, mut visit: impl FnMut(&str, &Value) -> Result<()>) -> Result<()> {
    let mut stack: Vec<(String, &Value)> = vec![(String::new(), root)];
    while let Some((path, value)) = stack.pop() {
        visit(&path, value)?;
        match value {
            Value::Struct(fields) => {
                for (name, child) in fields.iter().rev() {
                    if matches!(child, Value::Struct(_) | Value::List(_)) {
                        stack.push((child_path(&path, name), child));
                    }
                }
            }
            Value::List(items) => {
                for (at, child) in items.iter().enumerate().rev() {
                    if matches!(child, Value::Struct(_) | Value::List(_)) {
                        stack.push((child_path(&path, &format!("[{at}]")), child));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

pub(crate) fn shown(path: &str) -> String {
    if path.is_empty() {
        "(the document)".to_owned()
    } else {
        path.to_owned()
    }
}

/// Finds the identifiers of a document.
///
/// # Errors
/// `ATL-FORMAT-0019` naming both places if an identifier is used twice.
pub fn index_ids(file: &str, value: &Value) -> Result<IdIndex> {
    let mut index = IdIndex::default();
    walk(value, |path, node| {
        let Some(Value::Str(text)) = node.field("id") else {
            return Ok(());
        };
        let Ok(id) = StableId::parse(text) else {
            return Ok(());
        };
        if let Some(first) = index.0.get(&id) {
            return Err(AtlasError::coded(Diagnostic::new(
                &DUPLICATE_ID,
                &[
                    ("id", id.0),
                    ("file", file.to_owned()),
                    ("first", first.clone()),
                    ("second", shown(path)),
                ],
            )));
        }
        index.0.insert(id, shown(path));
        Ok(())
    })?;
    Ok(index)
}

/// Lists the references of a document in order, without the ones that name nothing
/// (`{ ref: "" }`).
///
/// # Errors
/// `ATL-FORMAT-0018` for a reference that is not a file and not an identifier, `ATL-FORMAT-0011`
/// for a file path that is absolute or leaves the project.
pub fn references(value: &Value) -> Result<Vec<Reference>> {
    let mut found = Vec::new();
    walk(value, |path, node| {
        let Some(text) = ref_text(node).filter(|text| !text.is_empty()) else {
            return Ok(());
        };
        let target = if is_file_ref(text) {
            join_path("", text)?;
            Target::File(text.to_owned())
        } else {
            Target::Id(StableId::parse(text)?)
        };
        found.push(Reference {
            path: shown(path),
            target,
        });
        Ok(())
    })?;
    Ok(found)
}

/// Checks that every reference to an element names an identifier of the document, and returns
/// the identifiers. Files are not looked up here (the project knows which files exist).
///
/// # Errors
/// Those of [`index_ids`] and [`references`], and `ATL-FORMAT-0020` for the first reference whose
/// identifier nothing has.
pub fn check_references(file: &str, value: &Value) -> Result<IdIndex> {
    let index = index_ids(file, value)?;
    for reference in references(value)? {
        if let Target::Id(id) = &reference.target {
            if !index.0.contains_key(id) {
                return Err(AtlasError::coded(Diagnostic::new(
                    &UNRESOLVED_REF,
                    &[
                        ("path", reference.path.clone()),
                        ("file", file.to_owned()),
                        ("id", id.0.clone()),
                    ],
                )));
            }
        }
    }
    Ok(index)
}

/// Points every reference to the file `from` at `to` (a file moved or renamed) and returns how
/// many were changed. Identifiers are never touched, and neither is plain text that merely
/// looks like the path.
pub fn rename_file_refs(value: &mut Value, from: &str, to: &str) -> usize {
    let mut changed = 0;
    let mut stack: Vec<&mut Value> = vec![value];
    while let Some(node) = stack.pop() {
        if ref_text(node) == Some(from) {
            if let Value::Struct(fields) = node {
                fields[0].1 = Value::Str(to.to_owned());
                changed += 1;
            }
            continue;
        }
        match node {
            Value::Struct(fields) => stack.extend(fields.iter_mut().map(|(_, child)| child)),
            Value::List(items) => stack.extend(items.iter_mut()),
            _ => {}
        }
    }
    changed
}
