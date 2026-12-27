//! Offline validation with `naga`: parse and validate the composed WGSL without a GPU, and map
//! the first error back to the module's file and line.

use std::error::Error;
use std::fmt::Write as _;

use atlas_core::{AtlasError, Diagnostic, Location, Result};
use naga::valid::{Capabilities, ModuleInfo, ValidationFlags, Validator};
use naga::{Module, SourceLocation};

use crate::compose::{is_whole, Composed, Library, Options};
use crate::errors;

/// Validates a composed shader: the WGSL front end of `naga`, then its full validator, with
/// the capabilities every `wgpu` device has (no optional feature).
///
/// # Errors
/// `ATL-SHADER-0002` at the original file and line when `naga` refuses the text.
pub fn validate(composed: &Composed) -> Result<()> {
    checked(composed).map(|_| ())
}

/// [`validate`], with the module and what its analysis found.
pub(crate) fn checked(composed: &Composed) -> Result<(Module, ModuleInfo)> {
    let text = composed.text();
    let module = naga::front::wgsl::parse_str(text).map_err(|e| {
        let mut reason = e.message().to_owned();
        for (_, label) in e.labels() {
            if !label.is_empty() {
                let _ = write!(reason, " ({label})");
            }
        }
        let at = e.location(text);
        at.and_then(|at| cut_short(composed, at))
            .unwrap_or_else(|| invalid(composed, at, reason))
    })?;
    let info = Validator::new(ValidationFlags::all(), Capabilities::default())
        .validate(&module)
        .map_err(|e| {
            let mut reason = e.as_inner().to_string();
            let mut source = e.as_inner().source();
            while let Some(cause) = source {
                let _ = write!(reason, ": {cause}");
                source = cause.source();
            }
            invalid(composed, e.location(text), reason)
        })?;
    Ok((module, info))
}

/// Composes one module with no imports and no options on, then validates it.
///
/// # Errors
/// `ATL-SHADER-0001` if it does not compose, `ATL-SHADER-0002` if it does not validate.
pub fn validate_wgsl(file: &str, text: &str) -> Result<()> {
    let mut library = Library::new();
    library.add(file, file, text);
    validate(&library.compose(file, &Options::new())?)
}

/// `ATL-SHADER-0002` at the module line of `at` (the last module's file when naga gave no
/// place).
fn invalid(composed: &Composed, at: Option<SourceLocation>, reason: String) -> AtlasError {
    let map = composed.source_map();
    let last = u32::try_from(map.len()).unwrap_or(u32::MAX);
    let (file, line, column) = match at.and_then(|at| Some((map.origin(at.line_number)?, at))) {
        Some((origin, at)) => (origin.file, origin.line, at.line_position),
        None => (map.origin(last).map(|o| o.file).unwrap_or_default(), 0, 0),
    };
    invalid_at(&file, line, column, reason)
}

/// The error at the end of a module that stops inside a declaration: the parser only notices it
/// at `at`, in a module after it. `None` when every module before that one is whole.
fn cut_short(composed: &Composed, at: SourceLocation) -> Option<AtlasError> {
    let map = composed.source_map();
    let noticed = map.origin(at.line_number)?.file;
    let (mut module, mut text, mut end) = (String::new(), String::new(), (0, 0));
    for (number, line) in (1..).zip(composed.text().split_inclusive('\n')) {
        let origin = map.origin(number)?;
        if origin.file != module {
            if !is_whole(&text) {
                let reason = "the file ends inside a declaration".to_owned();
                return Some(invalid_at(&module, end.0, end.1, reason));
            }
            text.clear();
            module = origin.file;
        }
        if module == noticed {
            return None;
        }
        text.push_str(line);
        let width = line.trim_end().chars().count();
        if width > 0 {
            end = (origin.line, u32::try_from(width).unwrap_or(u32::MAX));
        }
    }
    None
}

fn invalid_at(file: &str, line: u32, column: u32, reason: String) -> AtlasError {
    AtlasError::coded(
        Diagnostic::new(
            &errors::INVALID,
            &[
                ("file", file.to_owned()),
                ("line", line.to_string()),
                ("column", column.to_string()),
                ("reason", reason),
            ],
        )
        .at(Location::new(file, line, column)),
    )
}
