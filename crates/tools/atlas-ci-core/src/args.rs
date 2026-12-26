//! Command-line parsing without a dependency. The shape is `atlas-ci <command> [options]`;
//! `--root DIR` (or `--root=DIR`) names the repository, `--help` prints the usage; every other
//! argument is handed to the command unchanged.

use std::path::PathBuf;

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Parsed {
    /// Print the usage and the list of commands.
    Help,
    /// Run one command.
    Run {
        /// The command name, the first argument that is not an option.
        command: String,
        /// The repository root given with `--root`, if any.
        root: Option<PathBuf>,
        /// Arguments for the command itself, in order.
        rest: Vec<String>,
    },
}

/// Parses the arguments after the program name.
///
/// # Errors
/// The message for the user: no command, or an option without its value.
pub fn parse(args: &[String]) -> Result<Parsed, String> {
    let mut command: Option<String> = None;
    let mut root: Option<PathBuf> = None;
    let mut rest = Vec::new();
    let mut help = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--" {
            // Everything after a bare `--` belongs to the command (a wrapped program keeps its own
            // `--help` and `--root`).
            rest.push(arg.clone());
            rest.extend(iter.by_ref().cloned());
        } else if arg == "--help" || arg == "-h" {
            help = true;
        } else if arg == "--root" {
            let Some(value) = iter.next() else {
                return Err("--root needs a directory".to_string());
            };
            root = Some(PathBuf::from(value));
        } else if let Some(value) = arg.strip_prefix("--root=") {
            if value.is_empty() {
                return Err("--root needs a directory".to_string());
            }
            root = Some(PathBuf::from(value));
        } else if command.is_none() && !arg.starts_with('-') {
            command = Some(arg.clone());
        } else {
            rest.push(arg.clone());
        }
    }
    if help {
        return Ok(Parsed::Help);
    }
    match command {
        Some(command) => Ok(Parsed::Run {
            command,
            root,
            rest,
        }),
        None => Err("no command given".to_string()),
    }
}
