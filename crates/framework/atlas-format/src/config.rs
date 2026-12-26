//! Parameter files: `.atl` documents of type `config` read into the layers of an
//! `atlas-config` [`Config`].
//!
//! ```text
//! //! atlas config 1
//! {
//!   engine: { threads: 6 },
//!   gfx: { quality: "low", vsync: false },
//! }
//! ```
//! Nested structs are the dots of the parameter keys: the file above sets `engine.threads`,
//! `gfx.quality` and `gfx.vsync`, so every segment of a key must be an identifier to be written
//! in a file. Values are single booleans, integers, floats or texts; the file is applied
//! entirely or not at all (the rule of `Config::load_entries`).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use atlas_config::{Config, Layer, Value as Param};
use atlas_core::{err, AtlasError, Diagnostic, Result};
use atlas_reflect::Value;

use crate::errors::{NOT_A_CONFIG, WRITE_FAILED};
use crate::{parse, to_text, update_text, Document, Limits};

fn refuse(file: &str, reason: &str) -> AtlasError {
    AtlasError::coded(Diagnostic::new(
        &NOT_A_CONFIG,
        &[("file", file.to_owned()), ("reason", reason.to_owned())],
    ))
}

fn flatten(
    file: &str,
    prefix: &str,
    value: &Value,
    out: &mut BTreeMap<String, Param>,
) -> Result<()> {
    let leaf = |param: Param, out: &mut BTreeMap<String, Param>| {
        out.insert(prefix.to_owned(), param);
        Ok(())
    };
    match value {
        Value::Struct(fields) => {
            if fields.is_empty() && !prefix.is_empty() {
                return Err(refuse(file, &format!("`{prefix}` is an empty struct")));
            }
            for (name, field) in fields {
                let key = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}.{name}")
                };
                flatten(file, &key, field, out)?;
            }
            Ok(())
        }
        Value::Bool(b) => leaf(Param::Bool(*b), out),
        Value::Int(i) => leaf(Param::Int(*i), out),
        Value::UInt(u) => match i64::try_from(*u) {
            Ok(i) => leaf(Param::Int(i), out),
            Err(_) => Err(refuse(
                file,
                &format!("`{prefix}` is above the largest integer parameter"),
            )),
        },
        Value::Float(f) => leaf(Param::Float(*f), out),
        Value::Str(s) => leaf(Param::Text(s.clone()), out),
        Value::Null => Err(refuse(file, &format!("`{prefix}` is null"))),
        Value::List(_) => Err(refuse(
            file,
            &format!("`{prefix}` is a list; a parameter holds one value"),
        )),
    }
}

/// Reads the parameters of a `config` document: nested structs flatten into dotted keys.
///
/// # Errors
/// `ATL-FORMAT-0009` if the document is of another type, is not a struct, or holds a list, a
/// null, an empty struct or an integer above `i64::MAX`.
pub fn config_entries(document: &Document, file: &str) -> Result<BTreeMap<String, Param>> {
    if document.header.doc_type != "config" {
        return Err(refuse(
            file,
            &format!("the document is a `{}`", document.header.doc_type),
        ));
    }
    if !matches!(document.value, Value::Struct(_)) {
        return Err(refuse(file, "the content is not a struct"));
    }
    let mut out = BTreeMap::new();
    flatten(file, "", &document.value, &mut out)?;
    Ok(out)
}

/// Reads a parameter file into `layer` of `config`, all or nothing.
///
/// # Errors
/// The errors of [`parse`] and [`config_entries`], then those of `Config::load_entries` (an
/// unknown key, a value outside its range, a layer that is forbidden for the key).
pub fn load_config(
    config: &mut Config,
    layer: Layer,
    file: &str,
    text: &str,
    limits: &Limits,
) -> Result<()> {
    let document = parse(file, text, limits)?;
    config.load_entries(layer, config_entries(&document, file)?)
}

/// Builds the `config` document of some entries (dotted keys become nested structs).
///
/// # Errors
/// `ATL-FORMAT-0009` if a key is empty or has an empty segment, or one key is a prefix of
/// another (`a` and `a.b`), which no struct can hold.
pub fn config_document(entries: &BTreeMap<String, Param>, file: &str) -> Result<Document> {
    let mut root: Vec<(String, Value)> = Vec::new();
    for (key, param) in entries {
        let value = match param {
            Param::Bool(b) => Value::Bool(*b),
            Param::Int(i) if *i >= 0 => Value::UInt(u64::try_from(*i).unwrap_or(0)),
            Param::Int(i) => Value::Int(*i),
            Param::Float(f) => Value::Float(*f),
            Param::Text(s) => Value::Str(s.clone()),
        };
        insert(
            &mut root,
            key,
            &key.split('.').collect::<Vec<_>>(),
            value,
            file,
        )?;
    }
    Ok(Document::new("config", 1, Value::Struct(root)))
}

fn insert(
    level: &mut Vec<(String, Value)>,
    key: &str,
    segments: &[&str],
    value: Value,
    file: &str,
) -> Result<()> {
    let Some((first, rest)) = segments.split_first() else {
        return Err(refuse(file, "a key is empty"));
    };
    if first.is_empty() {
        return Err(refuse(file, &format!("`{key}` has an empty segment")));
    }
    let existing = level.iter().position(|(name, _)| name == first);
    if rest.is_empty() {
        if existing.is_some() {
            return Err(refuse(
                file,
                &format!("`{key}` is also the prefix of another key"),
            ));
        }
        level.push(((*first).to_owned(), value));
        return Ok(());
    }
    let at = if let Some(at) = existing {
        at
    } else {
        level.push(((*first).to_owned(), Value::Struct(Vec::new())));
        level.len() - 1
    };
    match &mut level[at].1 {
        Value::Struct(inner) => insert(inner, key, rest, value, file),
        _ => Err(refuse(
            file,
            &format!("`{key}` goes below a key that holds a value"),
        )),
    }
}

/// The text of a parameter file for some entries.
///
/// # Errors
/// The errors of [`config_document`] and [`to_text`].
pub fn config_text(entries: &BTreeMap<String, Param>, file: &str) -> Result<String> {
    to_text(&config_document(entries, file)?)
}

/// Writes what `layer` holds that differs from the declared defaults to the parameter file
/// `path`, as edits of the text the file holds ([`update_text`]: the comments, blank lines and
/// order a person wrote stay, only the changed values differ), atomically: the text goes to a temporary file in the same folder, is flushed to disk
/// and replaces the old file in one step, so a crash leaves either the old file or the new one.
/// Nothing is written when the file already says exactly this (and no file is created when there
/// is nothing to say). Returns whether the file was written.
///
/// # Errors
/// The errors of [`config_document`] and [`update_text`], and `ATL-FORMAT-0017` if the file
/// cannot be written.
pub fn save_config(config: &Config, layer: Layer, path: &Path) -> Result<bool> {
    let file = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("config");
    let changes = config.layer_changes(layer);
    let existing = fs::read_to_string(path).ok();
    if changes.is_empty() && existing.is_none() {
        return Ok(false);
    }
    let document = config_document(&changes, file)?;
    let text = update_text(file, existing.as_deref(), &document, &Limits::default())?;
    if existing.as_deref() == Some(text.as_str()) {
        return Ok(false);
    }
    write_atomically(path, text.as_bytes())?;
    Ok(true)
}

fn write_atomically(path: &Path, bytes: &[u8]) -> Result<()> {
    atlas_core::fs::write_atomically(path, bytes).map_err(|e| {
        err!(
            WRITE_FAILED,
            path = path.display().to_string(),
            reason = e.to_string()
        )
    })
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
