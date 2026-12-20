//! Small helpers to build and read JSON values.

use crate::Json;

/// Builds an object from pairs, keeping the order given.
#[must_use]
pub fn obj(fields: Vec<(&str, Json)>) -> Json {
    Json::Object(fields.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

/// A string value.
#[must_use]
pub fn text(value: impl Into<String>) -> Json {
    Json::Str(value.into())
}

/// A count as a JSON integer (saturating at `i64::MAX`).
#[must_use]
pub fn count(value: usize) -> Json {
    Json::Int(i64::try_from(value).unwrap_or(i64::MAX))
}
