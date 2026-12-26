//! Reading the fields of the install documents: one coded error (`ATL-INSTALL-0001`) per
//! problem, naming the file and the key.

use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, to_text, Document, Limits};
use atlas_reflect::Value;

use crate::errors::BAD_INSTALL_FILE;

/// The largest install document read (a manifest of a few hundred thousand files).
const MAX_BYTES: usize = 64 * 1024 * 1024; // fixed: far above a release's manifest, below memory trouble

/// An `ATL-INSTALL-0001` for `file`.
pub(crate) fn bad(file: &str, reason: impl std::fmt::Display) -> AtlasError {
    err!(BAD_INSTALL_FILE, file = file, reason = reason)
}

/// The document `name` in `root`, if there is one.
pub(crate) fn read_doc<T>(
    root: &std::path::Path,
    name: &str,
    parse: fn(&str, &str) -> Result<T>,
) -> Result<Option<T>> {
    let path = root.join(name);
    match std::fs::read(&path) {
        Ok(bytes) => {
            let text = String::from_utf8(bytes).map_err(|_| bad(name, "it is not UTF-8 text"))?;
            parse(name, &text).map(Some)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(crate::sentinel::io_error("read", &path, &error)),
    }
}

/// Parses `text` as a document of `doc_type` at `version` whose value is a struct with only
/// `keys`.
pub(crate) fn read<'a>(
    file: &'a str,
    text: &str,
    doc_type: &str,
    version: u32,
    keys: &[&str],
) -> Result<Fields<'a>> {
    let limits = Limits {
        max_bytes: MAX_BYTES,
        max_items: MAX_BYTES / 4,
        ..Limits::default()
    };
    let document = parse(file, text, &limits)?;
    if document.header.doc_type != doc_type {
        return Err(bad(
            file,
            format!(
                "the document type is `{}`, not `{doc_type}`",
                document.header.doc_type
            ),
        ));
    }
    if document.header.version != version {
        return Err(bad(
            file,
            format!(
                "version {} is not the version {version} this build reads",
                document.header.version
            ),
        ));
    }
    Fields::of(file, document.value, keys)
}

/// Writes `value` as a document of `doc_type` at `version`.
pub(crate) fn write(doc_type: &str, version: u32, value: Value) -> Result<String> {
    to_text(&Document::new(doc_type, version, value))
}

/// The fields of one struct value.
pub(crate) struct Fields<'a> {
    file: &'a str,
    fields: Vec<(String, Value)>,
}

impl<'a> Fields<'a> {
    /// The fields of `value`, which must be a struct with only `keys`.
    pub(crate) fn of(file: &'a str, value: Value, keys: &[&str]) -> Result<Self> {
        let Value::Struct(fields) = value else {
            return Err(bad(file, "a value must be a struct here"));
        };
        if let Some((key, _)) = fields.iter().find(|(key, _)| !keys.contains(&key.as_str())) {
            return Err(bad(file, format!("unknown key `{key}`")));
        }
        Ok(Self { file, fields })
    }

    fn take(&mut self, key: &str) -> Result<Value> {
        match self.fields.iter().position(|(k, _)| k == key) {
            Some(index) => Ok(self.fields.swap_remove(index).1),
            None => Err(bad(self.file, format!("missing key `{key}`"))),
        }
    }

    /// The text of `key`.
    pub(crate) fn text(&mut self, key: &str) -> Result<String> {
        match self.take(key)? {
            Value::Str(text) => Ok(text),
            _ => Err(bad(self.file, format!("`{key}` must be text"))),
        }
    }

    /// The unsigned number of `key`.
    pub(crate) fn number(&mut self, key: &str) -> Result<u64> {
        match self.take(key)? {
            Value::UInt(number) => Ok(number),
            _ => Err(bad(
                self.file,
                format!("`{key}` must be a number of 0 or more"),
            )),
        }
    }

    /// The list of `key`.
    pub(crate) fn list(&mut self, key: &str) -> Result<Vec<Value>> {
        match self.take(key)? {
            Value::List(items) => Ok(items),
            _ => Err(bad(self.file, format!("`{key}` must be a list"))),
        }
    }

    /// The texts of the list `key`.
    pub(crate) fn texts(&mut self, key: &str) -> Result<Vec<String>> {
        let file = self.file;
        self.list(key)?
            .into_iter()
            .map(|item| match item {
                Value::Str(text) => Ok(text),
                _ => Err(bad(file, format!("`{key}` must be a list of texts"))),
            })
            .collect()
    }
}

/// A text value.
pub(crate) fn text(value: &str) -> Value {
    Value::Str(value.to_owned())
}

/// A struct value from `(key, value)` pairs.
pub(crate) fn object(fields: Vec<(&str, Value)>) -> Value {
    Value::Struct(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}
