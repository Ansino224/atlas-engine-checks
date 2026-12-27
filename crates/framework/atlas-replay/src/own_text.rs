//! The text of a document the engine writes and later reads itself: a recording and the sections
//! of a save. What [`own_text`] writes, [`read_own_text`] reads, whatever its size.

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_format::errors::UNWRITABLE;
use atlas_format::{parse, to_text, Document, Limits};
use atlas_reflect::Value;

/// Whether `value` nests lists and structs more than `levels` deep.
fn deeper_than(value: &Value, levels: usize) -> bool {
    match value {
        Value::List(items) => levels == 0 || items.iter().any(|v| deeper_than(v, levels - 1)),
        Value::Struct(fields) => {
            levels == 0 || fields.iter().any(|(_, v)| deeper_than(v, levels - 1))
        }
        _ => false,
    }
}

/// The text of `document`, which [`read_own_text`] reads back.
///
/// # Errors
/// `ATL-FORMAT-0008` for values nested deeper than a text is read, or a name that cannot be written.
pub fn own_text(document: &Document) -> Result<String> {
    let depth = Limits::default().max_depth;
    if deeper_than(&document.value, depth) {
        let reason = format!("its values are nested deeper than {depth} levels");
        let diagnostic = Diagnostic::new(&UNWRITABLE, &[("reason", reason)]);
        return Err(AtlasError::coded(diagnostic));
    }
    to_text(document)
}

/// Reads a text of [`own_text`]; `file` names it in errors. The text itself is the bound of what
/// it holds, as in the world section of a save: a damaged or hostile one costs in proportion to
/// its bytes, which the caller has bounded and read.
///
/// # Errors
/// The errors of [`atlas_format::parse`].
pub fn read_own_text(file: &str, text: &str) -> Result<Document> {
    let limits = Limits {
        max_bytes: text.len(),
        max_items: text.len(),
        max_string: text.len(),
        ..Limits::default()
    };
    parse(file, text, &limits)
}
