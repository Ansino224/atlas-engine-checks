//! The values of a cooked scene as bytes: one tag byte, then the value, little endian; names and
//! texts are numbers into one table of the file.
//!
//! ```text
//! 0 null | 1 false | 2 true | 3 int i64 | 4 uint u64 | 5 float f64 | 6 text u32
//! 7 list: count u32, the values | 8 struct: count u32, then per field its name u32 and value
//! 9 a longer text: size u32 and its bytes
//! ```
//!
//! The reader treats the bytes as untrusted: a count reserves nothing (each item takes at least a
//! byte that must be there), the depth is bounded, and so is the size of a text in the table, which
//! many values may name: the memory a file takes grows with its size and no faster.

use std::collections::BTreeMap;

use atlas_core::{err, AtlasError, Result};
use atlas_reflect::Value;

use crate::errors::COOKED_SCENE_DAMAGED;

/// Nesting of lists and structs a cooked value may have.
const MAX_DEPTH: usize = 64; // fixed: the depth of atlas_format::Limits::default
/// Nothing, false and true.
const NULL: u8 = 0; // fixed: the layout above
const FALSE: u8 = 1; // fixed: the layout above
const TRUE: u8 = 2; // fixed: the layout above
const INT: u8 = 3; // fixed: the layout above
const UINT: u8 = 4; // fixed: the layout above
const FLOAT: u8 = 5; // fixed: the layout above
const TEXT: u8 = 6; // fixed: the layout above
const LIST: u8 = 7; // fixed: the layout above
const STRUCT: u8 = 8; // fixed: the layout above
const LONG_TEXT: u8 = 9; // fixed: the layout above
/// Bytes of the longest value text the writer puts in the table; a longer one is written in place.
const SHARED_TEXT: usize = 64; // fixed: paths and words are shared, prose is not
/// Bytes of the longest text the table may hold.
const MAX_SHARED: usize = 512; // fixed: the longest name of atlas_format::Limits, 4 bytes a character

/// `count` as the `u32` the file stores.
///
/// # Errors
/// An internal error over four thousand million (no scene within the flatten limit has them).
pub(crate) fn small(count: usize) -> Result<u32> {
    u32::try_from(count)
        .map_err(|_| AtlasError::Internal("a cooked scene counts in 32 bits".to_owned()))
}

/// The table of texts being written, each once.
#[derive(Default)]
pub(crate) struct Texts<'v> {
    index: BTreeMap<&'v str, u32>,
    order: Vec<&'v str>,
}

impl<'v> Texts<'v> {
    /// The number of `text`.
    pub(crate) fn of(&mut self, text: &'v str) -> Result<u32> {
        if let Some(at) = self.index.get(text) {
            return Ok(*at);
        }
        let at = small(self.order.len())?;
        self.index.insert(text, at);
        self.order.push(text);
        Ok(at)
    }

    /// The bytes of the table: the count, then each text with its size.
    pub(crate) fn bytes(&self) -> Result<Vec<u8>> {
        let mut out = small(self.order.len())?.to_le_bytes().to_vec();
        for text in &self.order {
            out.extend_from_slice(&small(text.len())?.to_le_bytes());
            out.extend_from_slice(text.as_bytes());
        }
        Ok(out)
    }

    /// Writes the fields of a struct to `out`.
    pub(crate) fn put_fields(
        &mut self,
        fields: &'v [(String, Value)],
        out: &mut Vec<u8>,
    ) -> Result<()> {
        out.push(STRUCT);
        out.extend_from_slice(&small(fields.len())?.to_le_bytes());
        for (name, value) in fields {
            out.extend_from_slice(&self.of(name)?.to_le_bytes());
            self.put(value, out)?;
        }
        Ok(())
    }

    /// Writes `value` to `out`.
    pub(crate) fn put(&mut self, value: &'v Value, out: &mut Vec<u8>) -> Result<()> {
        match value {
            Value::Null => out.push(NULL),
            Value::Bool(false) => out.push(FALSE),
            Value::Bool(true) => out.push(TRUE),
            Value::Int(v) => {
                out.push(INT);
                out.extend_from_slice(&v.to_le_bytes());
            }
            Value::UInt(v) => {
                out.push(UINT);
                out.extend_from_slice(&v.to_le_bytes());
            }
            Value::Float(v) => {
                out.push(FLOAT);
                out.extend_from_slice(&v.to_le_bytes());
            }
            Value::Str(text) if text.len() > SHARED_TEXT => {
                out.push(LONG_TEXT);
                out.extend_from_slice(&small(text.len())?.to_le_bytes());
                out.extend_from_slice(text.as_bytes());
            }
            Value::Str(text) => {
                out.push(TEXT);
                out.extend_from_slice(&self.of(text)?.to_le_bytes());
            }
            Value::List(items) => {
                out.push(LIST);
                out.extend_from_slice(&small(items.len())?.to_le_bytes());
                for item in items {
                    self.put(item, out)?;
                }
            }
            Value::Struct(fields) => self.put_fields(fields, out)?,
        }
        Ok(())
    }
}

/// The bytes still to read of the cooked scene `file`.
#[derive(Clone, Copy)]
pub(crate) struct Reader<'a> {
    pub(crate) file: &'a str,
    pub(crate) bytes: &'a [u8],
}

impl<'a> Reader<'a> {
    /// The refusal of a damaged file.
    pub(crate) fn damaged(&self, reason: impl std::fmt::Display) -> AtlasError {
        err!(COOKED_SCENE_DAMAGED, file = self.file, reason = reason)
    }

    /// The next `count` bytes.
    pub(crate) fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let Some((head, rest)) = self.bytes.split_at_checked(count) else {
            return Err(self.damaged("it ends early"));
        };
        self.bytes = rest;
        Ok(head)
    }

    /// The next `N` bytes as an array.
    pub(crate) fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let Some((head, rest)) = self.bytes.split_first_chunk::<N>() else {
            return Err(self.damaged("it ends early"));
        };
        self.bytes = rest;
        Ok(*head)
    }

    /// The next count.
    pub(crate) fn count(&mut self) -> Result<usize> {
        let count = self.array().map(u32::from_le_bytes)?;
        usize::try_from(count).map_err(|_| self.damaged("it is too large for this machine"))
    }

    /// The next section: its size in 8 bytes, then its bytes.
    pub(crate) fn section(&mut self) -> Result<Self> {
        let size = self.array().map(u64::from_le_bytes)?;
        let size = usize::try_from(size).map_err(|_| self.damaged("it ends early"))?;
        let bytes = self.take(size)?;
        Ok(Self { bytes, ..*self })
    }

    /// Checks that nothing is left of `what`.
    pub(crate) fn end(&self, what: &str) -> Result<()> {
        if self.bytes.is_empty() {
            Ok(())
        } else {
            Err(self.damaged(format!("{what} has bytes after its end")))
        }
    }

    /// The next text: its size, then its bytes.
    fn sized_text(&mut self) -> Result<&'a str> {
        let size = self.count()?;
        std::str::from_utf8(self.take(size)?).map_err(|_| self.damaged("a text is not UTF-8"))
    }

    /// The table of texts, which is all that is left.
    pub(crate) fn texts(mut self) -> Result<Vec<&'a str>> {
        let count = self.count()?;
        let mut texts = Vec::new();
        for _ in 0..count {
            let text = self.sized_text()?;
            if text.len() > MAX_SHARED {
                return Err(self.damaged("a name is too long"));
            }
            texts.push(text);
        }
        self.end("the table of texts")?;
        Ok(texts)
    }

    /// The next text, by its number in `texts`.
    pub(crate) fn text(&mut self, texts: &[&'a str]) -> Result<&'a str> {
        let at = self.count()?;
        texts
            .get(at)
            .copied()
            .ok_or_else(|| self.damaged(format!("it has no text {at}")))
    }

    /// The next value.
    pub(crate) fn value(&mut self, texts: &[&'a str]) -> Result<Value> {
        self.nested(texts, 0)
    }

    fn nested(&mut self, texts: &[&'a str], depth: usize) -> Result<Value> {
        if depth > MAX_DEPTH {
            return Err(self.damaged(format!("a value is nested deeper than {MAX_DEPTH}")));
        }
        let [tag] = self.array()?;
        Ok(match tag {
            NULL => Value::Null,
            FALSE => Value::Bool(false),
            TRUE => Value::Bool(true),
            INT => Value::Int(self.array().map(i64::from_le_bytes)?),
            UINT => Value::UInt(self.array().map(u64::from_le_bytes)?),
            FLOAT => Value::Float(self.array().map(f64::from_le_bytes)?),
            TEXT => Value::Str(self.text(texts)?.to_owned()),
            LONG_TEXT => Value::Str(self.sized_text()?.to_owned()),
            LIST => {
                let mut items = Vec::new();
                for _ in 0..self.count()? {
                    items.push(self.nested(texts, depth + 1)?);
                }
                Value::List(items)
            }
            STRUCT => {
                let mut fields = Vec::new();
                for _ in 0..self.count()? {
                    let name = self.text(texts)?.to_owned();
                    fields.push((name, self.nested(texts, depth + 1)?));
                }
                Value::Struct(fields)
            }
            other => return Err(self.damaged(format!("a value has the unknown tag {other}"))),
        })
    }
}
