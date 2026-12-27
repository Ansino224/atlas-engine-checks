//! A whole document written over the text a person wrote, as the smallest edits of that text
//! (L-format-07): the save path of every file a person may edit by hand.
//!
//! [`Editor::update`] compares the value the text holds with the new one and edits only what
//! differs: a changed scalar is set, a field the new value lacks is removed with its own
//! comments, a new field is added at the end of its struct, a list keeps its common elements and
//! grows or shrinks at its end, and a value of another kind is replaced whole. Everything else
//! (comments, blank lines, the order of fields, the line ending) stays byte for byte, and the
//! same value leaves the text unchanged. The order of the text wins over the order of the new
//! value: readers find fields by name.

use atlas_core::Result;
use atlas_reflect::Value;

use super::{Editor, Position, Step};
use crate::{parse, to_text, Document, Limits};

impl Editor<'_> {
    /// Makes `text` hold `value` with the fewest edits (see the module page).
    ///
    /// # Errors
    /// The parser's error if `text` does not read; the errors of the edits it makes.
    pub fn update(&self, text: &str, value: &Value) -> Result<String> {
        let old = parse(self.file, text, &self.limits)?.value;
        self.sync(text.to_owned(), &mut Vec::new(), &old, value)
    }

    fn sync(&self, text: String, path: &mut Vec<Step>, old: &Value, new: &Value) -> Result<String> {
        if old == new {
            return Ok(text);
        }
        match (old, new) {
            (Value::Struct(was), Value::Struct(now)) => {
                let mut text = text;
                for (name, _) in was.iter().filter(|(n, _)| !has(now, n)) {
                    path.push(Step::Field(name.clone()));
                    text = self.remove_field(&text, path)?;
                    path.pop();
                }
                for (name, value) in now {
                    if let Some((_, before)) = was.iter().find(|(n, _)| n == name) {
                        path.push(Step::Field(name.clone()));
                        text = self.sync(text, path, before, value)?;
                        path.pop();
                    } else {
                        text = self.insert_field(&text, path, name, value)?;
                    }
                }
                Ok(text)
            }
            (Value::List(was), Value::List(now)) => {
                let mut text = text;
                for (i, (before, value)) in was.iter().zip(now).enumerate() {
                    path.push(Step::Index(i));
                    text = self.sync(text, path, before, value)?;
                    path.pop();
                }
                for i in (now.len()..was.len()).rev() {
                    path.push(Step::Index(i));
                    text = self.remove_element(&text, path)?;
                    path.pop();
                }
                for (i, value) in now.iter().enumerate().skip(was.len()) {
                    text = self.insert_element(&text, path, &Position::Index(i), value)?;
                }
                Ok(text)
            }
            _ => self.set(&text, path, new),
        }
    }
}

fn has(fields: &[(String, Value)], name: &str) -> bool {
    fields.iter().any(|(n, _)| n == name)
}

/// The text of `document` to write over `old`, the text the file holds now: `old` edited in
/// place by [`Editor::update`] when it reads under `limits` with the same header (type, version
/// and schema), so what a person wrote there survives the save; the canonical text otherwise (no
/// file yet, a file that does not read, or another header: nothing of it can be kept).
///
/// # Errors
/// `ATL-FORMAT-0008` if `document` cannot be written; the errors of [`Editor::update`].
pub fn update_text(
    file: &str,
    old: Option<&str>,
    document: &Document,
    limits: &Limits,
) -> Result<String> {
    let kept = old
        .filter(|text| parse(file, text, limits).is_ok_and(|read| read.header == document.header));
    match kept {
        Some(text) => Editor::new(file)
            .with_limits(*limits)
            .update(text, &document.value),
        None => to_text(document),
    }
}
