//! The container and the data a model refers to: the chunks of a `.glb`, `data:` URIs and the
//! files an importer may read through its context. A reference never leaves the folder of the
//! model: no scheme, no absolute path, no `..`.

use std::borrow::Cow;
use std::collections::BTreeSet;

use atlas_core::{err, Result};

use super::doc::GltfDoc;
use super::{bounds, damaged, limit};
use crate::context::ImportContext;
use crate::errors::UNSAFE_REFERENCE;

const MAGIC: &[u8; 4] = b"glTF"; // fixed: the start of a binary container
const HEADER: usize = 12; // fixed: magic, version and length
const CHUNK_HEADER: usize = 8; // fixed: length and type
const JSON_CHUNK: u32 = 0x4E4F_534A; // fixed: "JSON" in a binary container
const BIN_CHUNK: u32 = 0x004E_4942; // fixed: "BIN\0" in a binary container

/// The parts of a file: the JSON text and the binary chunk of a `.glb`.
pub(super) struct Container<'a> {
    pub(super) json: &'a [u8],
    pub(super) bin: Option<&'a [u8]>,
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let part = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([part[0], part[1], part[2], part[3]]))
}

/// Splits a `.glb`; any other file is taken to be the JSON text of a `.gltf`.
///
/// # Errors
/// `ATL-IMPORT-0007` for a container whose header or chunks do not add up.
pub(super) fn split(bytes: &[u8]) -> Result<Container<'_>> {
    if !bytes.starts_with(MAGIC) {
        return Ok(Container {
            json: bytes,
            bin: None,
        });
    }
    let version = word(bytes, 4).ok_or_else(|| damaged("the binary container is cut short"))?;
    let total = word(bytes, 8).ok_or_else(|| damaged("the binary container is cut short"))?;
    if version != 2 {
        return Err(damaged(format!(
            "the binary container has version {version}, not 2"
        )));
    }
    if total as usize != bytes.len() {
        return Err(damaged(format!(
            "the binary container says it is {total} bytes, but the file has {}",
            bytes.len()
        )));
    }
    let (mut json, mut bin) = (None, None);
    let mut at = HEADER;
    while at < bytes.len() {
        let (Some(length), Some(kind)) = (word(bytes, at), word(bytes, at + 4)) else {
            return Err(damaged(
                "a chunk header of the binary container is cut short",
            ));
        };
        let start = at + CHUNK_HEADER;
        let end = start
            .checked_add(length as usize)
            .filter(|end| *end <= bytes.len())
            .ok_or_else(|| damaged("a chunk of the binary container reaches past the file"))?;
        if at == HEADER && kind != JSON_CHUNK {
            return Err(damaged(
                "the first chunk of the binary container is not JSON",
            ));
        }
        match kind {
            JSON_CHUNK if json.is_none() => json = Some(&bytes[start..end]),
            BIN_CHUNK if bin.is_none() => bin = Some(&bytes[start..end]),
            _ => {}
        }
        at = end;
    }
    let json = json.ok_or_else(|| damaged("the binary container has no JSON chunk"))?;
    Ok(Container { json, bin })
}

/// Standard base64 with padding.
fn base64(text: &str) -> std::result::Result<Vec<u8>, &'static str> {
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return Err("its length is not a multiple of four");
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for (at, group) in bytes.chunks(4).enumerate() {
        let last = (at + 1) * 4 == bytes.len();
        let pad = group.iter().rev().take_while(|b| **b == b'=').count();
        if pad > 2 || (pad > 0 && !last) {
            return Err("it has padding in the middle");
        }
        let mut word = 0_u32;
        for byte in &group[..4 - pad] {
            let value = match byte {
                b'A'..=b'Z' => byte - b'A',
                b'a'..=b'z' => byte - b'a' + 26,
                b'0'..=b'9' => byte - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => return Err("it has a character that is not base64"),
            };
            word = word << 6 | u32::from(value);
        }
        word <<= 6 * pad;
        let triple = word.to_be_bytes();
        out.extend_from_slice(&triple[1..4 - pad]);
    }
    Ok(out)
}

fn unsafe_reference(reason: &str) -> atlas_core::AtlasError {
    err!(UNSAFE_REFERENCE, reason = reason)
}

fn percent_decode(text: &str) -> Result<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let digits = bytes
                .get(at + 1..at + 3)
                .and_then(|pair| std::str::from_utf8(pair).ok())
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                .ok_or_else(|| {
                    damaged("a reference has a `%` that is not followed by two hex digits")
                })?;
            out.push(digits);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).map_err(|_| damaged("a reference is not valid UTF-8 after decoding"))
}

/// A file name relative to the folder of the model, from a `uri` as written.
fn relative(uri: &str) -> Result<String> {
    let first = uri.split('/').next().unwrap_or("");
    if first.contains(':') {
        return Err(unsafe_reference(
            "it has a scheme or a drive, so it is not a file of the project",
        ));
    }
    if uri.starts_with(['/', '\\']) {
        return Err(unsafe_reference("it is an absolute path"));
    }
    let decoded = percent_decode(uri)?;
    if decoded.contains(['\\', ':']) || decoded.chars().any(char::is_control) {
        return Err(unsafe_reference(
            "it has a backslash, a colon or a control character",
        ));
    }
    let mut parts = Vec::new();
    for part in decoded.split('/') {
        match part {
            "." => {}
            ".." => {
                return Err(unsafe_reference(
                    "it goes up with `..`, out of the folder of the model",
                ))
            }
            "" => return Err(unsafe_reference("it has an empty segment or is empty")),
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        return Err(unsafe_reference("it names no file"));
    }
    Ok(parts.join("/"))
}

/// What a reference gave: the bytes, and the file they came from (none for a `data:` URI).
pub(super) struct Fetched {
    pub(super) bytes: Vec<u8>,
    pub(super) file: Option<String>,
}

/// Reads what `uri` refers to: a `data:` URI is decoded (at most `max_bytes`), a relative path
/// is read through the context and recorded in `reads`.
///
/// # Errors
/// `ATL-IMPORT-0013` for a reference that leaves the project, `0007` for a bad `data:` URI,
/// `0008` for one that is too long, and the context's error for a file that is not there.
pub(super) fn fetch(
    uri: &str,
    cx: &mut dyn ImportContext,
    reads: &mut BTreeSet<String>,
    max_bytes: usize,
    what: &str,
) -> Result<Fetched> {
    if uri.len() >= 5 && uri[..5].eq_ignore_ascii_case("data:") {
        let (head, payload) = uri
            .split_once(',')
            .ok_or_else(|| damaged(format!("the data URI of {what} has no comma")))?;
        if !head.to_ascii_lowercase().ends_with(";base64") {
            return Err(damaged(format!("the data URI of {what} is not base64")));
        }
        let padding = payload
            .bytes()
            .rev()
            .take_while(|b| *b == b'=')
            .count()
            .min(2);
        let size = (payload.len() / 4 * 3).saturating_sub(padding);
        if size > max_bytes {
            return Err(limit("buffer_bytes", size, max_bytes));
        }
        let bytes = base64(payload)
            .map_err(|reason| damaged(format!("the data URI of {what} is not valid: {reason}")))?;
        return Ok(Fetched { bytes, file: None });
    }
    let file = relative(uri)?;
    let bytes = cx.read(&file)?;
    reads.insert(file.clone());
    Ok(Fetched {
        bytes,
        file: Some(file),
    })
}

/// The data of every buffer, each at least as long as it says.
///
/// # Errors
/// The errors of [`fetch`], `ATL-IMPORT-0007` for a buffer with no data to read and
/// `ATL-IMPORT-0009` for data shorter than the declared length.
pub(super) fn load<'a>(
    doc: &GltfDoc,
    bin: Option<&'a [u8]>,
    cx: &mut dyn ImportContext,
    reads: &mut BTreeSet<String>,
    max_bytes: usize,
) -> Result<Vec<Cow<'a, [u8]>>> {
    let mut buffers = Vec::with_capacity(doc.buffers.len());
    for (at, def) in doc.buffers.iter().enumerate() {
        let mut data: Cow<'a, [u8]> = match (&def.uri, bin) {
            (Some(uri), _) => {
                Cow::Owned(fetch(uri, cx, reads, max_bytes, &format!("buffer {at}"))?.bytes)
            }
            (None, Some(chunk)) if at == 0 => Cow::Borrowed(chunk),
            (None, _) => {
                return Err(damaged(format!(
                    "buffer {at} has no `uri` and is not the binary chunk of a .glb"
                )))
            }
        };
        if data.len() < def.length {
            return Err(bounds(format!(
                "buffer {at} has {} bytes, but it says it has {}",
                data.len(),
                def.length
            )));
        }
        match &mut data {
            Cow::Borrowed(slice) => *slice = &slice[..def.length],
            Cow::Owned(vec) => vec.truncate(def.length),
        }
        buffers.push(data);
    }
    Ok(buffers)
}
