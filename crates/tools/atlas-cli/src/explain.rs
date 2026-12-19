//! `atlas explain <code>`: the page of an error code, the command every diagnostic's hint names
//! (`Diagnostic::explain_command`). The text has one source, the `atlas-explain` library; this
//! crate cannot link it (it gathers every crate's registry, this one's among them), so the command
//! runs the `atlas-explain` program that sits beside `atlas` and passes its page on.

use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};

use atlas_core::{err, ErrorCode, Result};

use crate::cli::{refused, Command, Outcome};
use crate::errors::{EXPLAIN_TOOL, EXPLAIN_UNKNOWN, USAGE};

/// The program that holds the pages, without the platform's executable suffix.
const TOOL: &str = "atlas-explain"; // fixed: the binary of crates/tools/atlas-explain

/// Reads the arguments after `explain`: exactly one code.
pub(crate) fn parse(rest: &[&str]) -> Result<Command> {
    match rest {
        [code] if !code.starts_with('-') => Ok(Command::Explain {
            code: (*code).to_owned(),
        }),
        _ => Err(err!(USAGE, reason = "`atlas explain` takes one error code")),
    }
}

/// The `atlas-explain` program beside the executable `exe`.
#[must_use]
pub fn tool_beside(exe: &Path) -> PathBuf {
    exe.with_file_name(format!("{TOOL}{}", std::env::consts::EXE_SUFFIX))
}

/// [`run`] with the `atlas-explain` program beside the running `atlas`.
pub(crate) fn run_installed(code: &str) -> Outcome {
    let tool =
        std::env::current_exe().map_or_else(|_| PathBuf::from(TOOL), |exe| tool_beside(&exe));
    run(code, &tool)
}

/// Refuses text that is not an error code (`ATL-DOMAIN-NNNN`) before any program runs.
///
/// # Errors
/// `ATL-CLI-0006` when `code` does not have the form of a code.
pub fn check_code(code: &str) -> Result<()> {
    ErrorCode::parse(code)
        .map(|_| ())
        .map_err(|_| err!(EXPLAIN_UNKNOWN, code = code))
}

/// Runs the command line `args` (without the program name) as `atlas` does, with `tool` as the
/// `atlas-explain` program: the tests pass the one cargo built, the binary the one beside it.
#[must_use]
pub fn explain_with(args: &[String], tool: &Path) -> Outcome {
    match crate::parse_args(args) {
        Ok(Command::Explain { code }) => run(&code, tool),
        Ok(other) => refused(&err!(
            USAGE,
            reason = format!("{other:?} is not `atlas explain`")
        )),
        Err(error) => refused(&error),
    }
}

/// Prints the page of `code` from `tool`: its lines on success, `ATL-CLI-0006` when no crate
/// defines the code, `ATL-CLI-0007` when the program cannot run.
pub(crate) fn run(code: &str, tool: &Path) -> Outcome {
    if let Err(error) = check_code(code) {
        return refused(&error);
    }
    let failed =
        |reason: String| refused(&err!(EXPLAIN_TOOL, path = tool.display(), reason = reason));
    let mut command = Process::new(tool);
    command
        .arg(code)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    without_window(&mut command);
    let output = match command.output() {
        Ok(output) => output,
        Err(error) => return failed(error.to_string()),
    };
    let lines = |bytes: &[u8]| -> Vec<String> {
        String::from_utf8_lossy(bytes)
            .lines()
            .map(str::to_owned)
            .collect()
    };
    match output.status.code() {
        Some(0) => Outcome {
            code: 0,
            stdout: lines(&output.stdout),
            stderr: Vec::new(),
        },
        // `atlas-explain <code>` ends with 1 only when no crate defines the code.
        Some(1) => refused(&err!(EXPLAIN_UNKNOWN, code = code)),
        status => {
            let said = lines(&output.stderr).into_iter().next().unwrap_or_default();
            let status =
                status.map_or_else(|| "no exit code".to_owned(), |c| format!("exit code {c}"));
            failed(format!("it ended with {status}: {said}"))
        }
    }
}

/// Keeps the program from opening a console window when `atlas` runs without one.
#[cfg(windows)]
fn without_window(command: &mut Process) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000; // fixed: the Windows process creation flag
    command.creation_flags(CREATE_NO_WINDOW);
}

/// Keeps the program from opening a console window when `atlas` runs without one.
#[cfg(not(windows))]
fn without_window(_command: &mut Process) {}
