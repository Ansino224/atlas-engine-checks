//! Colour for diagnostics: ANSI SGR sequences chosen by a [`ColourMode`] and a snapshot of the
//! [`Environment`]. The renderer never reads the process environment, so every rule is testable.
//!
//! Colour is SGR only (`ESC [ ... m`). Every coloured piece is closed with a reset before the line
//! ends. An escape byte that already sits in a message or a source line is shown as the text
//! `\u{1b}`, so the plain output never holds one and [`strip_sgr`] removes only the renderer's own
//! sequences.

use std::borrow::Cow;

use crate::{Diagnostic, Severity};

/// Whether diagnostics are printed with colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColourMode {
    /// Colour when the environment says a terminal wants it (the default).
    #[default]
    Auto,
    /// Colour always, even when `NO_COLOR` is set or the output is a file.
    Always,
    /// Never colour: the output is the plain text of [`Diagnostic::render`].
    Never,
}

/// The facts `Auto` decides from, read by the caller and passed in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "four independent facts read from the environment; an enum would hide their combinations"
)]
pub struct Environment {
    /// Standard output is a terminal.
    pub stdout_is_terminal: bool,
    /// `NO_COLOR` is set to a non-empty value.
    pub no_color: bool,
    /// `TERM` is `dumb`.
    pub term_dumb: bool,
    /// `CLICOLOR_FORCE` is set to a non-empty value other than `0`.
    pub clicolor_force: bool,
}

impl Environment {
    /// Builds the snapshot from a variable lookup (the caller passes `std::env::var(name).ok()`).
    /// An empty `NO_COLOR` is not set, as the `NO_COLOR` convention says.
    #[must_use]
    pub fn from_lookup(stdout_is_terminal: bool, lookup: impl Fn(&str) -> Option<String>) -> Self {
        Self {
            stdout_is_terminal,
            no_color: lookup("NO_COLOR").is_some_and(|v| !v.is_empty()),
            term_dumb: lookup("TERM").as_deref() == Some("dumb"),
            clicolor_force: lookup("CLICOLOR_FORCE").is_some_and(|v| !v.is_empty() && v != "0"),
        }
    }
}

impl ColourMode {
    /// Whether this mode colours the output in `env`. `Auto` in order: `NO_COLOR` disables
    /// colour, `CLICOLOR_FORCE` enables it, `TERM=dumb` disables it, and a terminal enables it.
    #[must_use]
    pub fn resolve(self, env: &Environment) -> bool {
        match self {
            Self::Always => true,
            Self::Never => false,
            Self::Auto => {
                if env.no_color {
                    false
                } else if env.clicolor_force {
                    true
                } else {
                    env.stdout_is_terminal && !env.term_dumb
                }
            }
        }
    }
}

/// Removes the SGR sequences (`ESC [ digits and semicolons m`) of `text`; other bytes stay.
#[must_use]
pub fn strip_sgr(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == ESC_BYTE && bytes.get(i + 1) == Some(&b'[') {
            let mut j = i + 2;
            while j < bytes.len() && (bytes[j].is_ascii_digit() || bytes[j] == b';') {
                j += 1;
            }
            if bytes.get(j) == Some(&b'm') {
                i = j + 1;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    // Only whole ASCII sequences were removed, so the bytes are still UTF-8.
    String::from_utf8_lossy(&out).into_owned()
}

const ESC_BYTE: u8 = 0x1b; // fixed: the escape byte that starts an ANSI sequence (ECMA-48)
/// Reset of every attribute; each coloured piece ends with it.
pub(crate) const RESET: &str = "\u{1b}[0m";
pub(crate) const BOLD: &str = "\u{1b}[1m";
/// The `note` word of a note line.
pub(crate) const NOTE: &str = "\u{1b}[36m";
/// The `help` word of a hint line.
pub(crate) const HINT: &str = "\u{1b}[32m";
const ERROR_SGR: &str = "\u{1b}[1;31m";
const WARNING_SGR: &str = "\u{1b}[33m";
const INFO_SGR: &str = "\u{1b}[34m";

/// The colour of a severity: error and fatal red and bold, warning yellow, info (and the
/// quieter debug and trace) blue.
pub(crate) fn severity_sgr(severity: Severity) -> &'static str {
    match severity {
        Severity::Error | Severity::Fatal => ERROR_SGR,
        Severity::Warning => WARNING_SGR,
        Severity::Info | Severity::Debug | Severity::Trace => INFO_SGR,
    }
}

/// `sgr` when colour is on, `None` (plain text) when it is off.
pub(crate) fn sgr_if(colour: bool, sgr: &'static str) -> Option<&'static str> {
    colour.then_some(sgr)
}

/// Appends `text`, wrapped in `sgr` and a reset on every line, or plain when `sgr` is `None`.
/// Lines are wrapped one by one so that no sequence crosses a line break.
pub(crate) fn paint(out: &mut String, sgr: Option<&str>, text: &str) {
    let Some(sgr) = sgr else {
        out.push_str(text);
        return;
    };
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        if !line.is_empty() {
            out.push_str(sgr);
            out.push_str(line);
            out.push_str(RESET);
        }
    }
}

/// Shows text from a diagnostic or a source file: an escape byte becomes the text `\u{1b}`.
pub(crate) fn show(text: &str) -> Cow<'_, str> {
    if text.contains('\u{1b}') {
        Cow::Owned(text.replace('\u{1b}', "\\u{1b}"))
    } else {
        Cow::Borrowed(text)
    }
}

impl Diagnostic {
    /// Renders the diagnostic as [`Diagnostic::render`] does, with colour when `mode` resolved in
    /// `env` says so. With colour off the output is byte-identical to [`Diagnostic::render`].
    #[must_use]
    pub fn render_styled<'a>(
        &self,
        source_of: impl Fn(&str) -> Option<&'a str>,
        mode: ColourMode,
        env: &Environment,
    ) -> String {
        self.render_text(source_of, mode.resolve(env))
    }
}

#[cfg(test)]
#[path = "colour_tests.rs"]
mod tests;
