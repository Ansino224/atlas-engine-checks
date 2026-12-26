//! The log calls of scripts (LOG-6, [log levels](../../../docs/design/foundations/log-levels.md)
//! section 7), the same in `.as` and Lua:
//!
//! - `log_trace(text)`, `log_debug(text)`, `log_info(text)`, `log_warning(text)` and
//!   `log_error(text)` write a line in the category `game`; each also takes a category first,
//!   `log_info("ai", text)`, which writes in `game.ai`. A script cannot write an engine category.
//! - `log_enabled(level)` and `log_enabled(level, category)` answer whether a line of that level
//!   would be written now, for a line that is costly to build.
//! - The run's [`ScriptLog`] routes a line before it copies the text, so a line its filter
//!   drops costs no copy; it keeps [`LINES_PER_TICK`] lines of a script in a tick and counts
//!   the rest ([`LogCap`]), which one warning `ATL-SCR-0017` then names.
//! - A line keeps the first [`LINE_BYTES`] bytes of its text ([`line_text`]).
//! - A name that is not a category name, or a level that is not one of the five, fails the call
//!   with `ATL-SCR-0014`. A line is written at once, even when its call fails later: the log
//!   never reaches the simulation, so it changes no world hash.

use atlas_core::{AtlasError, Diagnostic, Result, Severity};
use atlas_ecs::Entity;
use atlas_lang::Value;
use atlas_vm::errors::{ARGUMENT_RANGE, LOG_LINES_DROPPED};

use crate::calls::Answer;
use crate::run::{Ask, Running};

/// The category of a script's lines; a named one lives under it (`game.ai`).
pub const GAME_CATEGORY: &str = "game"; // fixed: log-levels section 7

/// The lines one script keeps in one tick; the rest are dropped and counted.
pub const LINES_PER_TICK: usize = 256; // fixed: log-levels section 7, far above a useful log

/// The bytes of a line's text that are kept.
pub const LINE_BYTES: usize = 1024; // fixed: a log line, not a document

/// `text` up to [`LINE_BYTES`] bytes, never cutting a character.
#[must_use]
pub fn line_text(text: &str) -> &str {
    let mut end = text.len().min(LINE_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The five levels a script names, in order.
const LEVELS: [Severity; 5] = [
    Severity::Trace,
    Severity::Debug,
    Severity::Info,
    Severity::Warning,
    Severity::Error,
]; // fixed: the levels of log-levels section 3

/// The log of a run, as scripts write to it.
pub trait ScriptLog {
    /// Whether a line of `level` in `category` would be written now: the run's filter keeps it
    /// and the script has not written its lines of the tick.
    fn enabled(&self, level: Severity, category: &str) -> bool;
    /// Writes one line of the call running for `entity`. The run routes it first and copies
    /// `text` only when it keeps the line.
    fn write(&self, level: Severity, category: &str, entity: Option<Entity>, text: &str);
}

/// The `ATL-SCR-0014` of `call`, which got `value` as `what` and takes `takes`.
pub(crate) fn range(call: &str, what: &str, value: &str, takes: &str) -> AtlasError {
    AtlasError::coded(Diagnostic::new(
        &ARGUMENT_RANGE,
        &[
            ("call", call.to_owned()),
            ("what", what.to_owned()),
            ("value", format!("`{value}`")),
            ("range", takes.to_owned()),
        ],
    ))
}

/// The level `name` names for `call`: one of the five level names.
///
/// # Errors
/// `ATL-SCR-0014` for any other name (`fatal` and `off` included).
fn level_named(call: &str, name: &str) -> Result<Severity> {
    LEVELS
        .into_iter()
        .find(|l| l.name() == name)
        .ok_or_else(|| {
            range(
                call,
                "a level",
                name,
                "trace, debug, info, warning or error",
            )
        })
}

/// The category of a line of `call`: `game`, or `game.<name>` for a named one.
///
/// # Errors
/// `ATL-SCR-0014` when `game.<name>` is not a category name (lower-case letters, digits and
/// `_`, parts joined by `.`, at most 32 bytes).
pub fn script_category(call: &str, name: Option<&str>) -> Result<String> {
    let Some(name) = name else {
        return Ok(GAME_CATEGORY.to_owned());
    };
    let category = format!("{GAME_CATEGORY}.{name}");
    if atlas_core::is_category_name(&category) {
        Ok(category)
    } else {
        Err(bad_category(call, name))
    }
}

/// The `ATL-SCR-0014` of `call` given `name`, which is not a category name.
fn bad_category(call: &str, name: &str) -> AtlasError {
    range(
        call,
        "a category",
        name,
        "lower-case letters, digits and `_`, parts joined by `.`, up to 27 bytes",
    )
}

/// `log_enabled`: the level first, then the category.
pub(crate) fn enabled(run: &mut Running<'_>, ask: &Ask<'_>) -> Answer {
    let call = ask.call.flat;
    let level = level_named(call, ask.name(0)?)?;
    let category = script_category(call, ask.names.get(1).map(String::as_str))?;
    let enabled = run
        .sinks
        .log
        .is_some_and(|log| log.enabled(level, &category));
    Ok(Some(Value::Bool(enabled)))
}

/// The lines of one script in one tick: the first [`LINES_PER_TICK`] are kept, the rest
/// counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LogCap {
    written: usize,
    dropped: usize,
}

impl LogCap {
    /// Whether the script has written its lines of the tick.
    #[must_use]
    pub fn full(&self) -> bool {
        self.written >= LINES_PER_TICK
    }

    /// Takes one line: `true` when it is kept, `false` (and counted) past the cap.
    pub fn take(&mut self) -> bool {
        if self.full() {
            self.dropped += 1;
            false
        } else {
            self.written += 1;
            true
        }
    }

    /// The lines dropped so far.
    #[must_use]
    pub fn dropped(&self) -> usize {
        self.dropped
    }

    /// The warning `ATL-SCR-0017` for the script `file`, when it dropped lines.
    #[must_use]
    pub fn warning(&self, file: &str) -> Option<Diagnostic> {
        (self.dropped > 0).then(|| {
            Diagnostic::new(
                &LOG_LINES_DROPPED,
                &[
                    ("script", file.to_owned()),
                    ("count", self.dropped.to_string()),
                    ("limit", LINES_PER_TICK.to_string()),
                ],
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_cut_between_characters() {
        assert_eq!(line_text("a\u{e9}"), "a\u{e9}");
        let exact = "\u{e9}".repeat(LINE_BYTES / 2);
        assert_eq!(line_text(&exact), exact);
        let odd = format!("a{exact}");
        assert_eq!(line_text(&odd), &odd[..LINE_BYTES - 1]);
    }

    #[test]
    fn levels_categories_and_the_cap() {
        assert_eq!(
            level_named("log_enabled", "warning").ok(),
            Some(Severity::Warning)
        );
        for bad in ["fatal", "off", "Info", ""] {
            let error = level_named("log_enabled", bad).unwrap_err();
            assert_eq!(error.code().to_string(), "ATL-SCR-0014", "{bad}");
        }
        assert_eq!(script_category("log_info", None).unwrap(), "game");
        assert_eq!(
            script_category("log_info", Some("ai.path")).unwrap(),
            "game.ai.path"
        );
        // `game.` and 27 bytes make the 32 of a category.
        let longest = "a".repeat(27);
        assert!(script_category("log_info", Some(&longest)).is_ok());
        for bad in ["AI", "", "a..b", "a b", &"a".repeat(28)] {
            let error = script_category("log_info", Some(bad)).unwrap_err();
            assert_eq!(error.code().to_string(), "ATL-SCR-0014", "{bad}");
        }
        let mut cap = LogCap::default();
        assert!(cap.warning("a.as").is_none());
        for _ in 0..LINES_PER_TICK {
            assert!(cap.take());
        }
        assert!(cap.full());
        assert!(!cap.take() && !cap.take());
        let warning = cap.warning("a.as").unwrap();
        assert_eq!(warning.code.to_string(), "ATL-SCR-0017");
        assert_eq!(warning.severity, Severity::Warning);
        assert!(
            warning.message.contains(" 2 log lines more than the 256 "),
            "{}",
            warning.message
        );
    }
}
