//! The check at load (ADR 0047, amendment of 2026-11-28, decision 3): a script that names a
//! facility the sandbox does not have, or uses the `^` operator (it calls the platform's `pow`),
//! is refused before it runs, and so is precompiled bytecode. The scan reads the text the way
//! the Lua lexer does (comments, short and long strings, numbers, names), so a name inside a
//! string or a comment, after `.` or `:` (a field such as `t.os`), or before `=` (a variable or
//! a table key of that name), is not a use.

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_script::errors::refused as call_refused;
use atlas_script::{Call, Permissions};

use crate::errors::{BYTECODE, REFUSED};

/// The globals the sandbox removes: the ones that reach outside the script (files, the clock,
/// the process, other modules), print, or run outside the instruction budget.
pub const REFUSED_GLOBALS: [&str; 13] = [
    "collectgarbage",
    "coroutine",
    "debug",
    "dofile",
    "io",
    "loadfile",
    "os",
    "package",
    "pcall",
    "print",
    "require",
    "warn",
    "xpcall",
]; // fixed: the sandbox of ADR 0047's Lua amendment; a change is a reviewed sandbox change

/// The first bytes of a precompiled Lua chunk.
const SIGNATURE: &[u8] = b"\x1bLua"; // fixed: the signature of Lua's binary chunks

/// What the scanner saw last, for deciding whether a name is a global.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Last {
    /// A single `.` or `:`: the next name is a field or a method.
    Access,
    /// The name `string`, not itself a field.
    StringLib,
    /// `string.`: the next name is a field of the string library.
    StringAccess,
    /// Anything else.
    Other,
}

pub(crate) fn refused(file: &str, name: &str, line: usize) -> AtlasError {
    AtlasError::coded(Diagnostic::new(
        &REFUSED,
        &[
            ("script", file.to_owned()),
            ("name", format!("`{name}` at line {line}")),
        ],
    ))
}

/// The length of the long bracket opening at `at` (`[[`, `[=[`, ...), with its level.
pub(crate) fn long_open(bytes: &[u8], at: usize) -> Option<(usize, usize)> {
    if bytes.get(at) != Some(&b'[') {
        return None;
    }
    let level = bytes[at + 1..].iter().take_while(|b| **b == b'=').count();
    (bytes.get(at + 1 + level) == Some(&b'[')).then_some((level + 2, level))
}

/// The index just after the long bracket of `level` closing at or after `from` (the end of the
/// text when it never closes).
pub(crate) fn long_close(bytes: &[u8], from: usize, level: usize) -> usize {
    let mut i = from;
    while i < bytes.len() {
        if bytes[i] == b']' {
            let equals = bytes[i + 1..].iter().take_while(|b| **b == b'=').count();
            if equals == level && bytes.get(i + 1 + level) == Some(&b']') {
                return i + level + 2;
            }
        }
        i += 1;
    }
    bytes.len()
}

/// Whether Lua reads `b` as space.
pub(crate) fn blank(b: u8) -> bool {
    b.is_ascii_whitespace() || b == 0x0b
}

/// The index of the end of the line that `from` is in. For Lua a `\r` ends a line too.
pub(crate) fn line_end(bytes: &[u8], from: usize) -> usize {
    let rest = bytes.get(from..).unwrap_or_default();
    let end = rest.iter().position(|b| matches!(b, b'\n' | b'\r'));
    end.map_or(bytes.len(), |n| from + n)
}

/// The index just after the short string opened by the quote at `at`.
pub(crate) fn short_close(bytes: &[u8], at: usize) -> usize {
    let quote = bytes[at];
    let mut i = at + 1;
    while i < bytes.len() {
        match (bytes[i], bytes.get(i + 1)) {
            // `\z` skips the space after it, with its line ends.
            (b'\\', Some(b'z')) => {
                i += 2;
                i += bytes[i..].iter().take_while(|b| blank(**b)).count();
            }
            // An escaped line end may be of two characters.
            (b'\\', Some(a @ (b'\n' | b'\r'))) => {
                let two = matches!(bytes.get(i + 2), Some(b @ (b'\n' | b'\r')) if a != b);
                i += if two { 3 } else { 2 };
            }
            (b'\\', _) => i += 2,
            (b'\n' | b'\r', _) => return i,
            (b, _) if b == quote => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

/// The index just after the number starting at `at`.
pub(crate) fn number_end(bytes: &[u8], at: usize) -> usize {
    let hex = bytes[at] == b'0' && matches!(bytes.get(at + 1), Some(b'x' | b'X'));
    let exponent = if hex { b'p' } else { b'e' };
    let mut i = at;
    while i < bytes.len() {
        let b = bytes[i];
        let signed = matches!(bytes.get(i + 1), Some(b'+' | b'-'));
        if b.to_ascii_lowercase() == exponent && signed {
            i += 2;
        } else if b.is_ascii_alphanumeric() || b == b'_' || b == b'.' {
            i += 1;
        } else {
            break;
        }
    }
    i
}

/// Checks the text `text` of the script `file` before it runs.
///
/// # Errors
/// `ATL-LUA-0003` when the text is precompiled bytecode; `ATL-LUA-0002` naming the first use of
/// a removed global ([`REFUSED_GLOBALS`]), of `string.dump`, or of the `^` operator, with its
/// line.
pub fn check(file: &str, text: &str) -> Result<()> {
    scan(file, text, &|name, line| {
        if REFUSED_GLOBALS.contains(&name) {
            Err(refused(file, name, line()))
        } else {
            Ok(())
        }
    })
}

/// Refuses the first use of an engine call of `calls` that `allowed` does not allow. A call the
/// script reaches without its name (`_G`, `load`) is refused when it is made.
///
/// # Errors
/// `ATL-SCR-0078` or `ATL-SCR-0031` naming the call, with its line in the context.
pub(crate) fn check_calls(
    file: &str,
    text: &str,
    (calls, allowed): (&[Call], Permissions),
) -> Result<()> {
    let lacks = |call: &&Call| !allowed.allow(call);
    if !calls.iter().any(|call| lacks(&call)) {
        return Ok(());
    }
    scan(file, text, &|name, line| {
        let used = calls.iter().filter(lacks).find(|call| call.flat == name);
        let why = used.and_then(|call| call_refused(allowed, file, call));
        why.map_or(Ok(()), |(why, args)| {
            let refusal = Diagnostic::new(why, &args).with_context("line", line().to_string());
            Err(AtlasError::coded(refusal))
        })
    })
}

/// What a scan does with the use of a name; the function counts its line.
type Use<'a> = &'a dyn Fn(&str, &dyn Fn() -> usize) -> Result<()>;

/// Reads `text` and gives `used` every name that is a use of a global.
fn scan(file: &str, text: &str, used: Use<'_>) -> Result<()> {
    let bytes = text.as_bytes();
    if bytes.starts_with(SIGNATURE) {
        return Err(AtlasError::coded(Diagnostic::new(
            &BYTECODE,
            &[("script", file.to_owned())],
        )));
    }
    let line_at = |i: usize| bytes[..i.min(bytes.len())].split(|b| *b == b'\n').count();
    let mut last = Last::Other;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if blank(b) {
            i += 1;
            continue;
        }
        if b == b'-' && bytes.get(i + 1) == Some(&b'-') {
            i = match long_open(bytes, i + 2) {
                Some((open, level)) => long_close(bytes, i + 2 + open, level),
                None => line_end(bytes, i),
            };
            continue;
        }
        let mut next = Last::Other;
        if b == b'"' || b == b'\'' {
            i = short_close(bytes, i);
        } else if let Some((open, level)) = long_open(bytes, i) {
            i = long_close(bytes, i + open, level);
        } else if b.is_ascii_digit() {
            // A number that starts with `.` (`.5`) reads as a single `.` and then the number: the
            // same outcome, since the number resets what the scanner saw last.
            i = number_end(bytes, i);
        } else if b.is_ascii_alphabetic() || b == b'_' {
            let end = bytes[i..]
                .iter()
                .position(|c| !(c.is_ascii_alphanumeric() || *c == b'_'))
                .map_or(bytes.len(), |n| i + n);
            let name = &text[i..end];
            // `name = ...` assigns (a variable or a table key), it does not use the facility.
            let after = bytes[end..].iter().position(|c| !blank(*c));
            let assigned = after
                .is_some_and(|n| bytes[end + n] == b'=' && bytes.get(end + n + 1) != Some(&b'='));
            match last {
                _ if assigned => {}
                Last::Access => {}
                Last::StringAccess if name == "dump" => {
                    return Err(refused(file, "string.dump", line_at(i)));
                }
                _ => {
                    used(name, &|| line_at(i))?;
                    if name == "string" {
                        next = Last::StringLib;
                    }
                }
            }
            i = end;
        } else if b == b'^' {
            return Err(refused(file, "^", line_at(i)));
        } else if b == b'.' || b == b':' {
            let run = bytes[i..].iter().take_while(|c| **c == b).count();
            if run == 1 {
                next = if last == Last::StringLib {
                    Last::StringAccess
                } else {
                    Last::Access
                };
            }
            i += run;
        } else {
            i += 1;
        }
        last = next;
    }
    Ok(())
}
