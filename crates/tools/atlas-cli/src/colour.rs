//! Colour of the command line: the global `--colour` option, the one read of the process
//! environment, and the painting of the diagnostic lines. The choice between colour and plain text
//! is [`atlas_core::ColourMode::resolve`]; this module only feeds it and applies it.

use std::io::IsTerminal;

use atlas_core::{err, ColourMode, Environment, Result};

use crate::cli::{Outcome, FIX_PREFIX};
use crate::errors::USAGE;

/// Bold red: the word `error:`.
const ERROR_SGR: &str = "\u{1b}[1;31m"; // fixed: the ECMA-48 SGR of an error word, as atlas-core uses
/// Cyan: the word `note:`.
const NOTE_SGR: &str = "\u{1b}[36m"; // fixed: the ECMA-48 SGR of a note word, as atlas-core uses
/// Green: the word `fix:`, as the `help` word of `atlas-core`.
const FIX_SGR: &str = "\u{1b}[32m"; // fixed: the ECMA-48 SGR of a hint word, as atlas-core uses
/// Reset of every attribute; each painted word ends with it.
const RESET: &str = "\u{1b}[0m"; // fixed: the ECMA-48 reset

/// The only place that reads the process environment: whether standard output is a terminal and
/// the variables that `Auto` reads.
#[must_use]
pub fn process_environment() -> Environment {
    Environment::from_lookup(std::io::stdout().is_terminal(), |name| {
        std::env::var(name).ok()
    })
}

/// Takes the global `--colour <auto|always|never>` option out of `args`; it may stand anywhere.
/// Without the option the mode is `Auto`.
///
/// # Errors
/// `ATL-CLI-0001` for a missing, unknown or repeated value.
pub(crate) fn split_colour(args: &[String]) -> Result<(ColourMode, Vec<String>)> {
    let mut mode = None;
    let mut rest = Vec::with_capacity(args.len());
    let mut values = args.iter();
    while let Some(arg) = values.next() {
        if arg != "--colour" {
            rest.push(arg.clone());
            continue;
        }
        if mode.is_some() {
            return Err(err!(USAGE, reason = "`--colour` is given more than once"));
        }
        let Some(value) = values.next() else {
            return Err(err!(
                USAGE,
                reason = "`--colour` needs a value: auto, always or never"
            ));
        };
        mode = Some(match value.as_str() {
            "auto" => ColourMode::Auto,
            "always" => ColourMode::Always,
            "never" => ColourMode::Never,
            other => {
                return Err(err!(
                    USAGE,
                    reason = format!("`--colour` takes auto, always or never, not `{other}`")
                ));
            }
        });
    }
    Ok((mode.unwrap_or_default(), rest))
}

/// Paints the word `error:` or `note:` at the start of a line, or `fix:` after its indent; other lines are unchanged.
fn painted(line: &str) -> String {
    for (word, sgr) in [("error:", ERROR_SGR), ("note:", NOTE_SGR)] {
        if let Some(rest) = line.strip_prefix(word) {
            return format!("{sgr}{word}{RESET}{rest}");
        }
    }
    if let Some(hint) = line.strip_prefix(FIX_PREFIX) {
        return format!("  {FIX_SGR}fix:{RESET} {hint}");
    }
    line.to_owned()
}

/// Applies the colour choice to the diagnostic lines of an outcome. Without colour the outcome is
/// returned as it is, so plain output stays byte-identical.
#[must_use]
pub(crate) fn finish(outcome: Outcome, colour: bool) -> Outcome {
    if !colour {
        return outcome;
    }
    Outcome {
        code: outcome.code,
        stdout: outcome.stdout.iter().map(|line| painted(line)).collect(),
        stderr: outcome.stderr.iter().map(|line| painted(line)).collect(),
    }
}
