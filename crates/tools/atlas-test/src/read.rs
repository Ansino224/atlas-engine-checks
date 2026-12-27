//! Reading the struct values of the test documents: known keys only, each value of its type,
//! every refusal a coded `ATL-TEST-0001` that names the place and the key.

use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, Document, Limits};
use atlas_reflect::Value;

use crate::errors::SCENARIO_INVALID;

/// The refusal of a test document.
pub(crate) fn invalid(file: &str, reason: impl std::fmt::Display) -> AtlasError {
    err!(SCENARIO_INVALID, file = file, reason = reason.to_string())
}

/// Parses `text` as a document of type `doc_type` no newer than `version`.
pub(crate) fn document(file: &str, text: &str, doc_type: &str, version: u32) -> Result<Document> {
    let document = parse(file, text, &Limits::default())?;
    if document.header.doc_type != doc_type {
        return Err(invalid(
            file,
            format!(
                "the document is a `{}`, not a {doc_type}",
                document.header.doc_type
            ),
        ));
    }
    document.expect_version(file, version)?;
    Ok(document)
}

/// A whole number that is not negative.
pub(crate) fn whole(value: &Value) -> Option<u64> {
    match value {
        Value::UInt(n) => Some(*n),
        Value::Int(n) => u64::try_from(*n).ok(),
        _ => None,
    }
}

/// The fields of one struct of a document, read by name.
pub(crate) struct Fields<'a> {
    file: &'a str,
    /// Where the struct is, for messages (`the scenario`, "step `walk`").
    place: String,
    pairs: &'a [(String, Value)],
}

impl<'a> Fields<'a> {
    /// The fields of `value`, which must be a struct with only the `known` keys.
    pub(crate) fn of(
        file: &'a str,
        place: impl Into<String>,
        value: &'a Value,
        known: &[&str],
    ) -> Result<Self> {
        let place = place.into();
        let Value::Struct(fields) = value else {
            return Err(invalid(file, format!("{place} must be a struct")));
        };
        if let Some((key, _)) = fields.iter().find(|(k, _)| !known.contains(&k.as_str())) {
            return Err(invalid(
                file,
                format!(
                    "`{key}` is not a key of {place}; the keys are: {}",
                    known.join(", ")
                ),
            ));
        }
        Ok(Self {
            file,
            place,
            pairs: fields,
        })
    }

    /// The value of `key`, if given.
    pub(crate) fn get(&self, key: &str) -> Option<&'a Value> {
        self.pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// The refusal of `key`: it must be `what`.
    pub(crate) fn bad(&self, key: &str, what: &str) -> AtlasError {
        invalid(
            self.file,
            format!("`{key}` of {} must be {what}", self.place),
        )
    }

    /// A required value.
    pub(crate) fn required(&self, key: &str, what: &str) -> Result<&'a Value> {
        self.get(key).ok_or_else(|| self.bad(key, what))
    }

    /// Optional text.
    pub(crate) fn opt_text(&self, key: &str) -> Result<Option<String>> {
        match self.get(key) {
            None => Ok(None),
            Some(Value::Str(s)) => Ok(Some(s.clone())),
            Some(_) => Err(self.bad(key, "text")),
        }
    }

    /// Required text.
    pub(crate) fn text(&self, key: &str) -> Result<String> {
        self.opt_text(key)?.ok_or_else(|| self.bad(key, "text"))
    }

    /// An optional whole number of at least `min`.
    pub(crate) fn opt_whole(&self, key: &str, min: u64) -> Result<Option<u64>> {
        match self.get(key) {
            None => Ok(None),
            Some(value) => match whole(value) {
                Some(n) if n >= min => Ok(Some(n)),
                _ => Err(self.bad(key, &format!("a whole number of at least {min}"))),
            },
        }
    }

    /// A required whole number of at least `min`.
    pub(crate) fn whole(&self, key: &str, min: u64) -> Result<u64> {
        self.opt_whole(key, min)?
            .ok_or_else(|| self.bad(key, &format!("a whole number of at least {min}")))
    }

    /// A required list.
    pub(crate) fn list(&self, key: &str) -> Result<&'a [Value]> {
        match self.get(key) {
            Some(Value::List(items)) => Ok(items),
            _ => Err(self.bad(key, "a list")),
        }
    }

    /// The file named in messages.
    pub(crate) fn file(&self) -> &'a str {
        self.file
    }

    /// The place named in messages.
    pub(crate) fn place(&self) -> &str {
        &self.place
    }
}
