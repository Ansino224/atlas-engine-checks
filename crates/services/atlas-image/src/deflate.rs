//! Deflate (RFC 1951), the writer beside [`crate::inflate`]: our own, with no clock, no random
//! number and no floating point, so the same bytes in give the same bytes out on every machine.
//!
//! The data is cut in pieces of [`CHUNK`] bytes. A piece is compressed by itself, with the last
//! [`WINDOW`] bytes before it to point back into, and ends on a whole byte, so a caller may
//! compress the pieces of a large file on any number of threads ([`deflate_chunk`]) and write them
//! one after another: the result is the stream [`deflate`] gives.
//!
//! ```
//! use atlas_image::{deflate::deflate, inflate::inflate};
//!
//! let text = b"to be, or not to be, to be, or not to be".repeat(20);
//! let small = deflate(&text);
//! assert!(small.len() < text.len() / 10);
//! assert_eq!(inflate(&small, text.len()).unwrap(), text);
//! ```

/// The bytes of one piece.
pub const CHUNK: usize = 1 << 20; // fixed: part of the output; the last piece holds the rest
/// How far back a piece can point.
pub const WINDOW: usize = 1 << 15; // fixed: RFC 1951, the farthest distance

/// The deflate stream of `data`.
#[must_use]
pub fn deflate(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for start in (0..data.len().max(1)).step_by(CHUNK) {
        let end = data.len().min(start + CHUNK);
        let from = start.saturating_sub(WINDOW);
        let piece = deflate_chunk(&data[from..end], start - from, end == data.len());
        out.extend_from_slice(&piece);
    }
    out
}

/// One piece of a deflate stream: `bytes[start..]`, which may point back into `bytes[..start]`
/// (the data right before the piece, at most [`WINDOW`] bytes of it are used). The piece ends on a
/// whole byte; `last` ends the stream with it.
#[must_use]
pub fn deflate_chunk(bytes: &[u8], start: usize, last: bool) -> Vec<u8> {
    let data = &bytes[start..];
    let mut out = Vec::new();
    let count = data.len().div_ceil(65_535).max(1);
    for index in 0..count {
        let piece = &data[index * 65_535..data.len().min((index + 1) * 65_535)];
        out.push(u8::from(last && index + 1 == count));
        out.extend_from_slice(&(piece.len() as u16).to_le_bytes());
        out.extend_from_slice(&(!(piece.len() as u16)).to_le_bytes());
        out.extend_from_slice(piece);
    }
    out
}

#[cfg(test)]
#[path = "deflate_tests.rs"]
mod tests;
