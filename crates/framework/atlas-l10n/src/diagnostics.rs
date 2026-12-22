//! Translated diagnostics: the message and the first hint of an error code, looked up by key in
//! a catalogue. The code, the arguments and every other field of the diagnostic stay as they
//! are, so tools that match on the code are not affected by the language.
//!
//! Keys: `diag.atl_asset_0012` for the message and `diag.atl_asset_0012.hint` for the hint of the
//! registry entry (the code in lowercase with underscores, because a catalogue key is lowercase
//! letters, digits and underscores separated by dots). The templates of the registries use the same `{name}` placeholders as the
//! catalogues, so a registry is its own English source catalogue ([`source_table`]).

use atlas_core::{Diagnostic, ErrorCode, ErrorInfo, Result};

use crate::locale::Locale;
use crate::table::{Message, StringTable};
use crate::translator::Translator;

/// The catalogue key of the message of an error code.
#[must_use]
pub fn message_key(code: &ErrorCode) -> String {
    format!("diag.{}", code.to_string().to_lowercase().replace('-', "_"))
}

/// The catalogue key of the hint of an error code.
#[must_use]
pub fn hint_key(code: &ErrorCode) -> String {
    format!("{}.hint", message_key(code))
}

/// The text as a catalogue message: a `{name}` whose name is letters, digits and underscores
/// stays a placeholder; every other brace (a hint that shows `{ vsync: false }`) is escaped so it
/// is shown as it is.
pub(crate) fn as_message_source(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['{', '}']) {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        if let Some(inner) = tail.strip_prefix('{') {
            let name = inner.split_once('}').map(|(name, _)| name);
            match name {
                Some(name)
                    if !name.is_empty()
                        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') =>
                {
                    out.push_str(&tail[..name.len() + 2]);
                    rest = &tail[name.len() + 2..];
                    continue;
                }
                _ => out.push_str("{{"),
            }
        } else {
            out.push_str("}}");
        }
        rest = &tail[1..];
    }
    out.push_str(rest);
    out
}

/// The English source catalogue of a registry: one message per code and one hint per code that
/// has one. It is what a translator starts from, and a check that every template is a valid
/// message.
///
/// # Errors
/// `ATL-L10N-0006` when a template has a malformed placeholder, `ATL-L10N-0005` for a duplicate
/// key (two registry entries with one code).
pub fn source_table(registry: &[ErrorInfo]) -> Result<StringTable> {
    let mut table = StringTable::new(Locale::parse("en")?);
    for info in registry {
        table.insert(
            &message_key(&info.code),
            Message::text(&as_message_source(info.message))?,
        )?;
        if !info.hint.is_empty() {
            table.insert(
                &hint_key(&info.code),
                Message::text(&as_message_source(info.hint))?,
            )?;
        }
    }
    Ok(table)
}

/// The codes of `registry` whose message is missing from `table`.
#[must_use]
pub fn missing_codes(table: &StringTable, registry: &[ErrorInfo]) -> Vec<ErrorCode> {
    registry
        .iter()
        .filter(|info| table.get(&message_key(&info.code)).is_none())
        .map(|info| info.code)
        .collect()
}

/// The diagnostic with its message, and its hint when it is still the registry's own, in
/// `locale`. A message the translator does not have, or cannot compose from the arguments of the
/// diagnostic, stays as it is (the English text of the registry).
#[must_use]
pub fn translate_diagnostic(
    translator: &Translator,
    locale: &Locale,
    diagnostic: &Diagnostic,
    registry: &[ErrorInfo],
) -> Diagnostic {
    let args: Vec<(&str, &str)> = diagnostic
        .args
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let mut out = diagnostic.clone();
    if let Ok(text) = translator.translate(locale, &message_key(&diagnostic.code), &args) {
        out.message = text;
    }
    let own = registry.iter().find(|info| info.code == diagnostic.code);
    if let (Some(info), Some(first)) = (own, out.hints.first_mut()) {
        if first == info.hint {
            if let Ok(text) = translator.translate(locale, &hint_key(&info.code), &args) {
                *first = text;
            }
        }
    }
    out
}
