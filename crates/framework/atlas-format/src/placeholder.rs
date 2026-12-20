//! Placeholders for unknown types.
//!
//! An element whose `type` field names a type nobody registered (a module that is not loaded, a
//! component of a newer version) is a **placeholder**. The document layer never interprets
//! types, so the element's data is already kept exactly as written: it round trips, layers can
//! still edit its fields, and saving the document does not lose it. What this module adds is
//! finding the placeholders and saying so as warnings, so a tool can show them and refuse to
//! drop them silently.

use atlas_core::Diagnostic;
use atlas_reflect::Value;

use crate::errors::UNKNOWN_TYPE;
use crate::ids::{shown, walk};

/// An element with a type the caller does not know.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placeholder {
    /// Where the element is (`parts[0].nested`).
    pub path: String,
    /// The type it names.
    pub type_name: String,
}

/// Finds the structs whose `type` field is a text that is not in `known`, in document order. A
/// struct with no `type`, or one that is not a text, is not typed and is left alone. Placeholders
/// inside a placeholder are listed too.
#[must_use]
pub fn find_placeholders(value: &Value, known: &[&str]) -> Vec<Placeholder> {
    let mut found = Vec::new();
    let _ = walk(value, |path, node| {
        if let Some(Value::Str(type_name)) = node.field("type") {
            if !known.contains(&type_name.as_str()) {
                found.push(Placeholder {
                    path: shown(path),
                    type_name: type_name.clone(),
                });
            }
        }
        Ok(())
    });
    found
}

/// One warning (`ATL-FORMAT-0022`) per placeholder.
#[must_use]
pub fn placeholder_diagnostics(file: &str, found: &[Placeholder]) -> Vec<Diagnostic> {
    found
        .iter()
        .map(|placeholder| {
            Diagnostic::new(
                &UNKNOWN_TYPE,
                &[
                    ("path", placeholder.path.clone()),
                    ("file", file.to_owned()),
                    ("type_name", placeholder.type_name.clone()),
                ],
            )
        })
        .collect()
}
