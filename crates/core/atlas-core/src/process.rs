//! Starting a program by its path.

use std::ffi::OsStr;
use std::process::Command;

/// A [`Command`] that starts `program`: a path of any length, or a name to look for in `PATH`.
#[must_use]
pub fn command(program: impl AsRef<OsStr>) -> Command {
    Command::new(program)
}
