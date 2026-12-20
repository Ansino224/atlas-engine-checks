//! The log settings of a project and of an export preset ([log levels](../../../../docs/design/foundations/log-levels.md)
//! section 5.2): the lowest level kept (`log.level`, default `info`), a level per category
//! (`log.categories`, a list of `category=level` texts: a settings document's field names have
//! no dots and a category may, so it is not a table as the design first said) and the muted
//! codes (`log.mute`). An exported game starts from the project's settings with its preset's
//! fields over them.
//!
//! ```text
//! //! atlas settings 1
//! { log: { level: "info", categories: ["phys=warning", "game.ai=debug"], mute: ["ATL-PROJECT-0036"] } }
//! ```

use std::path::Path;

use atlas_core::{err, is_category_name, AtlasError, ErrorCode, LogFilter, Result, Severity};
use atlas_reflect::Value;

use crate::errors::{BAD_LOG_SETTING, UNKNOWN_MUTED_CODE};
use crate::manifest::Manifest;
use crate::settings::{parse_settings, read_settings};

/// The section of the settings that holds the log.
pub(crate) const LOG: &str = "log"; // fixed: the settings key prefix of the log (LOG-2)
/// The fields of the log section.
const FIELDS: [&str; 3] = ["level", "categories", "mute"]; // fixed: the design's three keys
/// Why `off` is refused.
const NOT_OFF: &str =
    "errors are never dropped, so the highest level is error (trace, debug, info, warning, error)"; // fixed: the design's rule (section 4)

/// The log fields one layer sets; a field it leaves out is `None` and comes from below.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogSettings {
    /// `log.level`: the lowest level kept.
    pub level: Option<Severity>,
    /// `log.categories`: a level per category, sorted by name.
    pub categories: Option<Vec<(String, Severity)>>,
    /// `log.mute`: the muted codes in the file's order, a repeat left out.
    pub mute: Option<Vec<ErrorCode>>,
}

impl LogSettings {
    /// Whether it sets no field.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.level.is_none() && self.categories.is_none() && self.mute.is_none()
    }

    /// These settings laid over `base`: each field set here replaces the one of `base`.
    #[must_use]
    pub fn over(&self, base: &Self) -> Self {
        Self {
            level: self.level.or(base.level),
            categories: self.categories.clone().or_else(|| base.categories.clone()),
            mute: self.mute.clone().or_else(|| base.mute.clone()),
        }
    }

    /// The filter these settings give: the default (`info`, no rule, nothing muted) where a
    /// field is not set.
    #[must_use]
    pub fn filter(&self) -> LogFilter {
        let mut filter = LogFilter::new(self.level.unwrap_or(Severity::Info));
        for (name, level) in self.categories.iter().flatten() {
            // Names were checked when read; a name that fails is left out.
            filter = match filter.clone().with_category(name, *level) {
                Ok(next) => next,
                Err(_) => filter,
            };
        }
        for code in self.mute.iter().flatten() {
            filter = filter.with_mute(*code);
        }
        filter
    }

    /// A coded warning (`ATL-PROJECT-0050`) for each muted code `known` does not know, naming
    /// its key in `file`. The code stays muted: an extension that is not loaded may define it.
    #[must_use]
    pub fn unknown_mutes(&self, file: &str, known: &dyn Fn(ErrorCode) -> bool) -> Vec<AtlasError> {
        self.mute
            .iter()
            .flatten()
            .enumerate()
            .filter(|(_, code)| !known(**code))
            .map(|(i, code)| {
                err!(
                    UNKNOWN_MUTED_CODE,
                    key = format!("{LOG}.mute[{i}]"),
                    file = file,
                    code = code
                )
            })
            .collect()
    }

    /// The settings as the struct of a document, `None` when no field is set.
    #[must_use]
    pub(crate) fn value(&self) -> Option<Value> {
        if self.is_empty() {
            return None;
        }
        let mut fields = Vec::new();
        if let Some(l) = self.level {
            fields.push(("level".to_owned(), Value::Str(l.name().to_owned())));
        }
        if let Some(categories) = &self.categories {
            let list = categories
                .iter()
                .map(|(name, l)| Value::Str(format!("{name}={}", l.name())))
                .collect();
            fields.push(("categories".to_owned(), Value::List(list)));
        }
        if let Some(mute) = &self.mute {
            let codes = mute.iter().map(|c| Value::Str(c.to_string())).collect();
            fields.push(("mute".to_owned(), Value::List(codes)));
        }
        Some(Value::Struct(fields))
    }
}

/// A filter level as text, at `key`.
fn level(value: &Value, key: &str, bad: &dyn Fn(&str, &str) -> AtlasError) -> Result<Severity> {
    match value {
        Value::Str(text) if text.trim() == "off" => Err(bad(key, NOT_OFF)),
        Value::Str(text) => LogFilter::parse_level(text)
            .map_err(|_| bad(key, "a level is trace, debug, info, warning or error")),
        _ => Err(bad(
            key,
            "a level is text: trace, debug, info, warning or error",
        )),
    }
}

/// The log section `value` at `at` (`log`, `presets[0].log`).
///
/// # Errors
/// `bad` naming the key for a section that is not a struct, an unknown field, a bad level, a
/// category entry that is not `category=level`, names a bad category or one given twice, or a
/// muted entry that is not a code.
pub(crate) fn read_log(
    value: &Value,
    at: &str,
    bad: &dyn Fn(&str, &str) -> AtlasError,
) -> Result<LogSettings> {
    let Value::Struct(fields) = value else {
        return Err(bad(at, "it must be a struct of settings"));
    };
    let mut out = LogSettings::default();
    for (name, value) in fields {
        let key = format!("{at}.{name}");
        match name.as_str() {
            "level" => out.level = Some(level(value, &key, bad)?),
            "categories" => {
                let Value::List(items) = value else {
                    return Err(bad(&key, "it must be a list of `category=level` texts"));
                };
                let mut categories: Vec<(String, Severity)> = Vec::with_capacity(items.len());
                for (i, item) in items.iter().enumerate() {
                    let at = format!("{key}[{i}]");
                    let Some((category, named)) = (match item {
                        Value::Str(text) => text.split_once('='),
                        _ => None,
                    }) else {
                        return Err(bad(&at, "an entry is a `category=level` text"));
                    };
                    let category = category.trim();
                    if !is_category_name(category) {
                        return Err(bad(
                            &at,
                            "a category is 1 to 32 of a-z, 0-9, `_` and `.`, with no empty part",
                        ));
                    }
                    let level = level(&Value::Str(named.to_owned()), &at, bad)?;
                    match categories.binary_search_by(|(c, _)| c.as_str().cmp(category)) {
                        Ok(_) => return Err(bad(&at, "the category is given twice")),
                        Err(place) => categories.insert(place, (category.to_owned(), level)),
                    }
                }
                out.categories = Some(categories);
            }
            "mute" => {
                let Value::List(items) = value else {
                    return Err(bad(&key, "it must be a list of codes"));
                };
                let mut codes = Vec::with_capacity(items.len());
                for (i, item) in items.iter().enumerate() {
                    let code = match item {
                        Value::Str(text) => ErrorCode::parse(text.trim()).ok(),
                        _ => None,
                    };
                    let code = code.ok_or_else(|| {
                        bad(&format!("{key}[{i}]"), "a code is written ATL-DOMAIN-0000")
                    })?;
                    if !codes.contains(&code) {
                        codes.push(code);
                    }
                }
                out.mute = Some(codes);
            }
            _ => {
                return Err(bad(
                    &key,
                    &format!("the log settings are {}", FIELDS.join(", ")),
                ))
            }
        }
    }
    Ok(out)
}

/// The log settings of the settings text `text` (read from `file`).
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0049` naming the key for a bad
/// section, field, level, category or code.
pub fn log_settings_of(file: &str, text: &str) -> Result<LogSettings> {
    let bad = |key: &str, reason: &str| -> AtlasError {
        err!(BAD_LOG_SETTING, key = key, file = file, reason = reason)
    };
    let document = parse_settings(file, text)?;
    match document.value.field(LOG) {
        None => Ok(LogSettings::default()),
        Some(section) => read_log(section, LOG, &bad),
    }
}

/// The log settings of the project in `dir`: [`log_settings_of`] over its settings document, or
/// none set when the project has no settings file.
///
/// # Errors
/// `ATL-PROJECT-0005` when the settings file exists but cannot be read; the errors of
/// [`log_settings_of`].
pub fn log_settings(dir: &Path, manifest: &Manifest) -> Result<LogSettings> {
    match read_settings(dir, manifest)? {
        Some(text) => log_settings_of(&manifest.settings, &text),
        None => Ok(LogSettings::default()),
    }
}
