//! Output helpers for commands that print while they work (long runs show progress live instead
//! of one block at the end).

use std::io::Write;

use crate::report::Report;

/// Writes one line. A closed pipe must not turn a green run into a panic; the exit code carries
/// the verdict.
pub fn say(out: &mut dyn Write, line: &str) {
    let _ = writeln!(out, "{line}");
}

/// Writes every line of a report.
pub fn print_report(out: &mut dyn Write, report: &Report) {
    for line in report.lines() {
        say(out, line);
    }
}
