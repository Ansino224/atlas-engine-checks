// fixed-constants: canonical text layout
//! The canonical writer: [`Document`] to text. One value has exactly one text, so files diff
//! cleanly and `write(parse(write(x))) == write(x)`.
//!
//! Layout: two spaces per level, one field or element per line with a trailing comma, except a
//! list of scalars that fits in 72 characters, which stays on one line. Floats use the shortest
//! text that reads back to the same bits; `-0.0` keeps its sign, `NaN` is one word.

use std::fmt::Write as _;

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_reflect::Value;

use crate::errors::UNWRITABLE;
use crate::{Document, Header};

/// Longest inline list of scalars, in characters.
const INLINE_LIMIT: usize = 72;

/// Writes the canonical text of a document.
///
/// # Errors
/// `ATL-FORMAT-0008` if the type is not a valid name or a field name is not an identifier.
pub fn to_text(document: &Document) -> Result<String> {
    let mut out = header_line(&document.header)?;
    value(&mut out, &document.value, 0)?;
    out.push('\n');
    Ok(out)
}

/// The header line, with its line break.
pub(crate) fn header_line(header: &Header) -> Result<String> {
    let valid_type = !header.doc_type.is_empty()
        && header.doc_type.len() <= 32
        && header
            .doc_type
            .starts_with(|c: char| c.is_ascii_lowercase())
        && header
            .doc_type
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if !valid_type || header.version == 0 {
        return Err(unwritable(&format!(
            "`{}` version {} is not a valid type and version",
            header.doc_type, header.version
        )));
    }
    let mut out = format!("//! atlas {} {}", header.doc_type, header.version);
    if let Some(schema) = header.schema {
        let _ = write!(out, " schema={schema:016x}");
    }
    out.push('\n');
    Ok(out)
}

fn unwritable(reason: &str) -> AtlasError {
    AtlasError::coded(Diagnostic::new(
        &UNWRITABLE,
        &[("reason", reason.to_owned())],
    ))
}

/// A path segment of a layer: a field name, optionally followed by the identifier of a list
/// element in brackets (`props[rock1]`; letters, digits, `_` and `-`).
pub(crate) fn is_segment(segment: &str) -> bool {
    match segment.split_once('[') {
        None => is_identifier(segment),
        Some((name, rest)) => is_identifier(name) && rest.strip_suffix(']').is_some_and(is_key),
    }
}

/// A list identifier: letters, digits, `_` and `-`, at most 128 characters.
pub(crate) fn is_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 128
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

pub(crate) fn is_identifier(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_scalar(value: &Value) -> bool {
    !matches!(value, Value::List(_) | Value::Struct(_))
}

/// The text of a scalar.
fn scalar(out: &mut String, value: &Value) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(i) => {
            let _ = write!(out, "{i}");
        }
        Value::UInt(u) => {
            let _ = write!(out, "{u}");
        }
        Value::Float(f) => float(out, *f),
        Value::Str(s) => string(out, s),
        Value::List(_) | Value::Struct(_) => {}
    }
}

fn float(out: &mut String, f: f64) {
    if f.is_nan() {
        out.push_str("nan");
    } else if f.is_infinite() {
        out.push_str(if f > 0.0 { "inf" } else { "-inf" });
    } else {
        // `{:?}` is the shortest text that reads back exactly, and always has a point or an
        // exponent, so a float never reads back as an integer.
        let _ = write!(out, "{f:?}");
    }
}

pub(crate) fn string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 || u32::from(c) == 0x7f => {
                let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn indent(out: &mut String, level: usize) {
    for _ in 0..level {
        out.push_str("  ");
    }
}

pub(crate) fn value(out: &mut String, v: &Value, level: usize) -> Result<()> {
    match v {
        Value::List(items) if items.is_empty() => out.push_str("[]"),
        Value::Struct(fields) if fields.is_empty() => out.push_str("{}"),
        Value::List(items) => {
            if items.iter().all(is_scalar) {
                let mut inline = String::from("[");
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        inline.push_str(", ");
                    }
                    scalar(&mut inline, item);
                }
                inline.push(']');
                if inline.chars().count() <= INLINE_LIMIT {
                    out.push_str(&inline);
                    return Ok(());
                }
            }
            out.push_str("[\n");
            for item in items {
                indent(out, level + 1);
                value(out, item, level + 1)?;
                out.push_str(",\n");
            }
            indent(out, level);
            out.push(']');
        }
        Value::Struct(fields) => {
            out.push_str("{\n");
            for (name, field) in fields {
                if !is_identifier(name) {
                    return Err(unwritable(&format!("`{name}` is not an identifier")));
                }
                indent(out, level + 1);
                let _ = write!(out, "{name}: ");
                value(out, field, level + 1)?;
                out.push_str(",\n");
            }
            indent(out, level);
            out.push('}');
        }
        scalar_value => scalar(out, scalar_value),
    }
    Ok(())
}
