// fixed-constants: value tags and canonical NaN of the wire format
//! Canonical binary codec for dynamic values.
//!
//! Format: a one-byte tag and its content. Integers are varints (7 bits per byte, the shortest
//! possible; signed integers use *zigzag*), reals take 8 bytes (`NaN` always with the same
//! pattern) and strings and lists carry their length first.
//!
//! **Canonical**: a value has a single encoding and anything other than the shortest form is
//! rejected on read, so `encode(decode(b)) == b` for any valid `b`. This is what enables
//! hashes, deduplication and byte-wise comparisons.

// Conversions between integers of different sizes are part of the format (zigzag, varint) and
// are bounded by construction.
#![expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "Conversions between integers of different sizes are part of the format (zigzag, varint) and are bounded by construction"
)]

use atlas_core::{err, Result};
use atlas_reflect::Value;

use crate::errors::{
    BAD_TAG, INVALID_UTF8, LIMIT_EXCEEDED, NON_CANONICAL, TRAILING_BYTES, TRUNCATED,
};

const NULL: u8 = 0;
const FALSE: u8 = 1;
const TRUE: u8 = 2;
const INT: u8 = 3;
const UINT: u8 = 4;
const FLOAT: u8 = 5;
const STR: u8 = 6;
const LIST: u8 = 7;
const STRUCT: u8 = 8;

/// Unique pattern used to write any `NaN`.
const CANONICAL_NAN: u64 = 0x7ff8_0000_0000_0000;

/// Limits for reading untrusted data.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Maximum nesting of lists and structs.
    pub max_depth: usize,
    /// Maximum number of elements (of lists and fields) in the whole value.
    pub max_items: usize,
    /// Maximum length of a string or a field name, in bytes.
    pub max_str: usize,
    /// Maximum message size, in bytes.
    pub max_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_depth: 64,
            max_items: 1 << 20,
            max_str: 1 << 20,
            max_bytes: 64 << 20,
        }
    }
}

fn limit(what: &str, limit: usize) -> atlas_core::AtlasError {
    err!(LIMIT_EXCEEDED, what = what, limit = limit)
}

/// Encodes a value with the default limits.
///
/// # Errors
/// `ATL-WIRE-0005` if the value is nested too deeply.
pub fn encode(value: &Value) -> Result<Vec<u8>> {
    encode_with(value, &Limits::default())
}

/// Encodes a value respecting `limits` (depth and size).
///
/// # Errors
/// `ATL-WIRE-0005` if the depth or the size is exceeded.
pub fn encode_with(value: &Value, limits: &Limits) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    write_value(value, &mut out, 0, limits)?;
    check_size(out.len(), limits)?;
    Ok(out)
}

fn write_varint(mut n: u64, out: &mut Vec<u8>) {
    while n >= 0x80 {
        out.push((n & 0x7f) as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn write_len(len: usize, out: &mut Vec<u8>) {
    write_varint(len as u64, out);
}

// The direct writer (TG-4, TG-12): the pieces `write_value` is made of, so the delta and the
// snapshot write their canonical bytes without building a `Value` tree first. A container at
// `depth` is refused exactly where `write_value` refuses it, and the message size is checked
// once at the end ([`check_size`]), so both paths give the same bytes and the same errors.

pub(crate) fn put_bool(b: bool, out: &mut Vec<u8>) {
    out.push(if b { TRUE } else { FALSE });
}

pub(crate) fn put_int(i: i64, out: &mut Vec<u8>) {
    out.push(INT);
    write_varint(((i << 1) ^ (i >> 63)) as u64, out);
}

pub(crate) fn put_uint(u: u64, out: &mut Vec<u8>) {
    out.push(UINT);
    write_varint(u, out);
}

pub(crate) fn put_float(f: f64, out: &mut Vec<u8>) {
    out.push(FLOAT);
    let bits = if f.is_nan() {
        CANONICAL_NAN
    } else {
        f.to_bits()
    };
    out.extend_from_slice(&bits.to_le_bytes());
}

pub(crate) fn put_str(s: &str, out: &mut Vec<u8>) {
    out.push(STR);
    write_len(s.len(), out);
    out.extend_from_slice(s.as_bytes());
}

/// The name of the next field of a struct.
pub(crate) fn put_name(name: &str, out: &mut Vec<u8>) {
    write_len(name.len(), out);
    out.extend_from_slice(name.as_bytes());
}

/// The head of a list of `len` items at `depth`.
pub(crate) fn begin_list(
    len: usize,
    out: &mut Vec<u8>,
    depth: usize,
    limits: &Limits,
) -> Result<()> {
    if depth >= limits.max_depth {
        return Err(limit("nesting depth", limits.max_depth));
    }
    out.push(LIST);
    write_len(len, out);
    Ok(())
}

/// The head of a struct of `len` fields at `depth`.
pub(crate) fn begin_struct(
    len: usize,
    out: &mut Vec<u8>,
    depth: usize,
    limits: &Limits,
) -> Result<()> {
    if depth >= limits.max_depth {
        return Err(limit("nesting depth", limits.max_depth));
    }
    out.push(STRUCT);
    write_len(len, out);
    Ok(())
}

/// Bytes to reserve for `count` items of about `each` bytes: an eighth more than that, so a buffer
/// grows once instead of doubling (each doubling copies it and faults its pages in again).
pub(crate) fn room(count: usize, each: usize) -> usize {
    let exact = count.saturating_mul(each);
    exact.saturating_add(exact / 8)
}

/// The size check `encode_with` makes on a finished message.
pub(crate) fn check_size(len: usize, limits: &Limits) -> Result<()> {
    if len > limits.max_bytes {
        return Err(limit("message size", limits.max_bytes));
    }
    Ok(())
}

pub(crate) fn write_value(
    value: &Value,
    out: &mut Vec<u8>,
    depth: usize,
    limits: &Limits,
) -> Result<()> {
    match value {
        Value::Null => out.push(NULL),
        Value::Bool(b) => put_bool(*b, out),
        Value::Int(i) => put_int(*i, out),
        Value::UInt(u) => put_uint(*u, out),
        Value::Float(f) => put_float(*f, out),
        Value::Str(s) => put_str(s, out),
        Value::List(items) => {
            begin_list(items.len(), out, depth, limits)?;
            for item in items {
                write_value(item, out, depth + 1, limits)?;
            }
        }
        Value::Struct(fields) => {
            begin_struct(fields.len(), out, depth, limits)?;
            for (name, field) in fields {
                put_name(name, out);
                write_value(field, out, depth + 1, limits)?;
            }
        }
    }
    Ok(())
}

/// Writes a reflected value through [`atlas_reflect::Reflect::visit`]: the bytes `write_value`
/// gives for its `to_value`, without the tree. One writer is reused for many values, so its
/// stack of open containers allocates once.
pub(crate) struct SinkWriter<'a> {
    out: &'a mut Vec<u8>,
    limits: &'a Limits,
    base: usize,
    /// Items still to come in each open container, innermost last.
    open: Vec<usize>,
    failed: Option<atlas_core::AtlasError>,
}

impl<'a> SinkWriter<'a> {
    pub(crate) fn new(out: &'a mut Vec<u8>, limits: &'a Limits) -> Self {
        Self {
            out,
            limits,
            base: 0,
            open: Vec::new(),
            failed: None,
        }
    }

    /// The buffer being written.
    pub(crate) fn out(&mut self) -> &mut Vec<u8> {
        self.out
    }

    /// Writes `value` as a value at `depth`.
    pub(crate) fn write(&mut self, value: &dyn atlas_reflect::Reflect, depth: usize) -> Result<()> {
        self.base = depth;
        self.open.clear();
        value.visit(self);
        self.failed.take().map_or(Ok(()), Err)
    }

    /// A value is complete: count it in its container, and close every container it fills.
    fn done(&mut self) {
        while let Some(left) = self.open.last_mut() {
            *left -= 1;
            if *left > 0 {
                return;
            }
            self.open.pop();
        }
    }

    fn begin(&mut self, len: usize, list: bool) {
        if self.failed.is_some() {
            return;
        }
        let depth = self.base + self.open.len();
        let head = if list {
            begin_list(len, self.out, depth, self.limits)
        } else {
            begin_struct(len, self.out, depth, self.limits)
        };
        match head {
            Err(e) => self.failed = Some(e),
            Ok(()) if len == 0 => self.done(),
            Ok(()) => self.open.push(len),
        }
    }

    fn primitive(&mut self, write: impl FnOnce(&mut Vec<u8>)) {
        if self.failed.is_none() {
            write(self.out);
            self.done();
        }
    }
}

impl atlas_reflect::ValueSink for SinkWriter<'_> {
    fn null(&mut self) {
        self.primitive(|out| out.push(NULL));
    }
    fn bool(&mut self, value: bool) {
        self.primitive(|out| put_bool(value, out));
    }
    fn int(&mut self, value: i64) {
        self.primitive(|out| put_int(value, out));
    }
    fn uint(&mut self, value: u64) {
        self.primitive(|out| put_uint(value, out));
    }
    fn float(&mut self, value: f64) {
        self.primitive(|out| put_float(value, out));
    }
    fn str(&mut self, value: &str) {
        self.primitive(|out| put_str(value, out));
    }
    fn begin_list(&mut self, len: usize) {
        self.begin(len, true);
    }
    fn begin_struct(&mut self, len: usize) {
        self.begin(len, false);
    }
    fn field_name(&mut self, name: &str) {
        if self.failed.is_none() {
            put_name(name, self.out);
        }
    }
}

/// Decodes a message that is exactly one value, with the default limits.
///
/// # Errors
/// Truncated message, unknown tag, non-canonical form, invalid text, trailing bytes or
/// exceeded limits (`ATL-WIRE-0001` to `0006`).
pub fn decode(bytes: &[u8]) -> Result<Value> {
    decode_with(bytes, &Limits::default())
}

/// Like [`decode`], with custom limits.
///
/// # Errors
/// The same as [`decode`].
pub fn decode_with(bytes: &[u8], limits: &Limits) -> Result<Value> {
    let (value, used) = decode_prefix_with(bytes, limits)?;
    if used != bytes.len() {
        return Err(err!(TRAILING_BYTES, count = bytes.len() - used));
    }
    Ok(value)
}

/// Decodes a value from the start of `bytes` and reports how many bytes it took.
///
/// # Errors
/// The same as [`decode`], except for trailing bytes.
pub fn decode_prefix(bytes: &[u8]) -> Result<(Value, usize)> {
    decode_prefix_with(bytes, &Limits::default())
}

fn decode_prefix_with(bytes: &[u8], limits: &Limits) -> Result<(Value, usize)> {
    if bytes.len() > limits.max_bytes {
        return Err(limit("message size", limits.max_bytes));
    }
    let mut reader = Reader {
        bytes,
        at: 0,
        items_left: limits.max_items,
        limits,
    };
    let value = reader.value(0)?;
    Ok((value, reader.at))
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    items_left: usize,
    limits: &'a Limits,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8]> {
        let remaining = self.bytes.len() - self.at;
        if n > remaining {
            return Err(err!(TRUNCATED, needed = n - remaining));
        }
        let slice = &self.bytes[self.at..self.at + n];
        self.at += n;
        Ok(slice)
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    fn varint(&mut self) -> Result<u64> {
        let start = self.at;
        let mut value = 0_u64;
        for i in 0..10 {
            let b = self.byte()?;
            let low = u64::from(b & 0x7f);
            if i == 9 && low > 1 {
                return Err(err!(
                    NON_CANONICAL,
                    at = start,
                    what = "integer overflows 64 bits"
                ));
            }
            value |= low << (7 * i);
            if b & 0x80 == 0 {
                if i > 0 && b == 0 {
                    return Err(err!(
                        NON_CANONICAL,
                        at = start,
                        what = "integer is not in its shortest form"
                    ));
                }
                return Ok(value);
            }
        }
        Err(err!(
            NON_CANONICAL,
            at = start,
            what = "integer is longer than 10 bytes"
        ))
    }

    /// Reads a text length: checked against the limit and against what remains of the message.
    fn text(&mut self) -> Result<String> {
        let len = self.varint()?;
        let len = usize::try_from(len)
            .ok()
            .filter(|l| *l <= self.limits.max_str)
            .ok_or_else(|| limit("text length", self.limits.max_str))?;
        let start = self.at;
        let raw = self.take(len)?;
        std::str::from_utf8(raw)
            .map(str::to_owned)
            .map_err(|_| err!(INVALID_UTF8, at = start))
    }

    /// Reads the number of elements of a list or struct: bounded by the global limit and by the
    /// remaining bytes (each element takes at least one), so memory is never reserved for a
    /// declared number with no backing.
    fn count(&mut self) -> Result<usize> {
        let declared = self.varint()?;
        let count = usize::try_from(declared)
            .ok()
            .filter(|c| *c <= self.items_left)
            .ok_or_else(|| limit("item count", self.limits.max_items))?;
        let remaining = self.bytes.len() - self.at;
        if count > remaining {
            return Err(err!(TRUNCATED, needed = count - remaining));
        }
        self.items_left -= count;
        Ok(count)
    }

    fn value(&mut self, depth: usize) -> Result<Value> {
        let at = self.at;
        let tag = self.byte()?;
        Ok(match tag {
            NULL => Value::Null,
            FALSE => Value::Bool(false),
            TRUE => Value::Bool(true),
            INT => {
                let z = self.varint()?;
                Value::Int(((z >> 1) as i64) ^ -((z & 1) as i64))
            }
            UINT => Value::UInt(self.varint()?),
            FLOAT => {
                let mut raw = [0; 8];
                raw.copy_from_slice(self.take(8)?);
                let bits = u64::from_le_bytes(raw);
                if f64::from_bits(bits).is_nan() && bits != CANONICAL_NAN {
                    return Err(err!(NON_CANONICAL, at = at, what = "NaN with a payload"));
                }
                Value::Float(f64::from_bits(bits))
            }
            STR => Value::Str(self.text()?),
            LIST => {
                self.enter(depth)?;
                let count = self.count()?;
                let mut items = Vec::with_capacity(count);
                for _ in 0..count {
                    items.push(self.value(depth + 1)?);
                }
                Value::List(items)
            }
            STRUCT => {
                self.enter(depth)?;
                let count = self.count()?;
                let mut fields = Vec::with_capacity(count);
                for _ in 0..count {
                    let name = self.text()?;
                    fields.push((name, self.value(depth + 1)?));
                }
                Value::Struct(fields)
            }
            other => return Err(err!(BAD_TAG, tag = other, at = at)),
        })
    }

    fn enter(&self, depth: usize) -> Result<()> {
        if depth >= self.limits.max_depth {
            return Err(limit("nesting depth", self.limits.max_depth));
        }
        Ok(())
    }
}
