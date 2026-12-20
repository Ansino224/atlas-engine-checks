//! What a project's settings document changes in how its documents are read: today the most
//! values a document may hold (`format.max_values`), so a large scene can raise the limit for
//! that project only and never for the engine or another project; and the profile budget
//! table (`profile.budgets`), the milliseconds the project allows each profiler zone in one
//! frame, which `atlas-studio --profile` and `atlas run --stats` report against.
//!
//! ```text
//! //! atlas settings 1
//! { format: { max_values: 2000000 }, profile: { budgets: { ui: { layout: 2 }, physics: 1.5 } } }
//! ```

use std::path::Path;

use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, Document, Limits};
use atlas_reflect::Value;

use crate::errors::{BAD_BUDGET, BAD_SETTING, PROJECT_IO};
use crate::manifest::Manifest;

/// The version of the project settings document this build reads (`//! atlas settings 1`); every
/// reader of the settings refuses a newer file.
pub const SETTINGS_VERSION: u32 = 1; // fixed: the settings schema; a change is a format upgrade

/// The section of the settings that holds the format limits.
const SECTION: &str = "format"; // fixed: the settings key prefix of the document limits
/// The key of the most values a document may hold, under [`SECTION`].
const MAX_VALUES: &str = "max_values"; // fixed: the settings key of `Limits::max_items`
/// The section of the settings that holds the profiler settings.
const PROFILE: &str = "profile"; // fixed: the settings key prefix of the profiler
/// The key of the budget table, under [`PROFILE`].
const BUDGETS: &str = "budgets"; // fixed: the settings key of the budget table

fn bad(file: &str, reason: &str) -> AtlasError {
    err!(
        BAD_SETTING,
        key = format!("{SECTION}.{MAX_VALUES}"),
        file = file,
        reason = reason
    )
}

/// Reads the settings text `text` (read from `file`) with the strict [`Limits::default`] and
/// refuses a version newer than [`SETTINGS_VERSION`]; every reader of the settings starts here.
pub(crate) fn parse_settings(file: &str, text: &str) -> Result<Document> {
    let document = parse(file, text, &Limits::default())?;
    document.expect_version(file, SETTINGS_VERSION)?;
    Ok(document)
}

/// The document limits of the settings text `text` (read from `file`): the project limits
/// ([`Limits::project`], sized for one million entities) with `format.max_values` as the most
/// values in one document when it is set. The settings text itself is read with the strict
/// [`Limits::default`].
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0022` when `format` is not a struct
/// or `format.max_values` is not a whole number of at least 1.
pub fn format_limits_of(file: &str, text: &str) -> Result<Limits> {
    let mut limits = Limits::project();
    let document = parse_settings(file, text)?;
    let Some(section) = document.value.field(SECTION) else {
        return Ok(limits);
    };
    if !matches!(section, Value::Struct(_)) {
        return Err(bad(file, "`format` must be a struct of settings"));
    }
    let max = match section.field(MAX_VALUES) {
        None => return Ok(limits),
        Some(Value::UInt(n)) => usize::try_from(*n).ok(),
        Some(Value::Int(n)) => usize::try_from(*n).ok(),
        Some(_) => None,
    };
    match max {
        Some(n) if n >= 1 => {
            limits.max_items = n;
            Ok(limits)
        }
        _ => Err(bad(file, "it must be a whole number of at least 1")),
    }
}

/// The document limits of the project in `dir`: [`format_limits_of`] over its settings
/// document, or [`Limits::project`] when the project has no settings file.
///
/// # Errors
/// `ATL-PROJECT-0005` when the settings file exists but cannot be read; the errors of
/// [`format_limits_of`].
pub fn format_limits(dir: &Path, manifest: &Manifest) -> Result<Limits> {
    match read_settings(dir, manifest)? {
        Some(text) => format_limits_of(&manifest.settings, &text),
        None => Ok(Limits::project()),
    }
}

/// The settings text of the project in `dir`, or `None` when it has no settings file.
pub(crate) fn read_settings(dir: &Path, manifest: &Manifest) -> Result<Option<String>> {
    let path = dir.join(&manifest.settings);
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(err!(
            PROJECT_IO,
            action = "read",
            path = path.display(),
            reason = e
        )),
    }
}

/// The profile budget table of the settings text `text` (read from `file`): each number under
/// `profile.budgets` is the milliseconds a zone may take in one frame, named by its path with
/// dots (`{ ui: { layout: 2 } }` is the zone `ui.layout`), in the order of the document. No
/// table is an empty list.
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0023` naming the key when `profile`
/// or `profile.budgets` is not a struct or a budget is not a number above 0.
pub fn profile_budgets_of(file: &str, text: &str) -> Result<Vec<(String, f64)>> {
    let document = parse_settings(file, text)?;
    let bad = |key: &str, reason: &str| err!(BAD_BUDGET, key = key, file = file, reason = reason);
    let Some(section) = document.value.field(PROFILE) else {
        return Ok(Vec::new());
    };
    if !matches!(section, Value::Struct(_)) {
        return Err(bad(PROFILE, "it must be a struct of settings"));
    }
    let Some(table) = section.field(BUDGETS) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    let mut pending = vec![(format!("{PROFILE}.{BUDGETS}"), String::new(), table)];
    while let Some((key, zone, value)) = pending.pop() {
        let ms = match value {
            Value::Struct(fields) => {
                for (name, inner) in fields.iter().rev() {
                    let zone = if zone.is_empty() {
                        name.clone()
                    } else {
                        format!("{zone}.{name}")
                    };
                    pending.push((format!("{key}.{name}"), zone, inner));
                }
                continue;
            }
            _ if zone.is_empty() => {
                return Err(bad(&key, "it must be a struct of zone budgets"));
            }
            Value::Float(ms) => *ms,
            Value::UInt(ms) => *ms as f64,
            // A negative whole number is an `Int`: it falls here, like text.
            _ => return Err(bad(&key, "it must be a number of milliseconds above 0")),
        };
        if !(ms.is_finite() && ms > 0.0) {
            return Err(bad(&key, "it must be a number of milliseconds above 0"));
        }
        out.push((zone, ms));
    }
    Ok(out)
}

/// The profile budget table of the project in `dir`: [`profile_budgets_of`] over its settings
/// document, or an empty list when the project has no settings file.
///
/// # Errors
/// `ATL-PROJECT-0005` when the settings file exists but cannot be read; the errors of
/// [`profile_budgets_of`].
pub fn profile_budgets(dir: &Path, manifest: &Manifest) -> Result<Vec<(String, f64)>> {
    match read_settings(dir, manifest)? {
        Some(text) => profile_budgets_of(&manifest.settings, &text),
        None => Ok(Vec::new()),
    }
}
