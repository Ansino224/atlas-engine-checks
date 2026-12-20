//! What an export does after the last edit of its executable (EXP-H, build-system design section
//! 6.1): the signing hook and the zip.
//!
//! - **Signing.** A preset with `sign: true` has the executable signed by the program the
//!   environment variable [`SIGN_VARIABLE`] names; the project holds only yes or no, never the
//!   command, a key or a password. The executable is written to `sign/` in the build cache (outside
//!   the project and the export folder) after its last edit, the command runs there without a
//!   shell with [`FILE_MARK`] replaced by its path, and the signed bytes are what the export
//!   writes; the program's output goes to the report. A failure fails the export before anything
//!   is written and leaves no executable in the cache.
//! - **Zip.** `package: "zip"` also writes `<name>-<version>-<target>.zip` of the export's files
//!   with the writer of `atlas-install` ([`ZipWriter`]): names in order, a fixed date and each file
//!   deflated, or stored when that is not smaller, so two exports of the same files give the same
//!   bytes. The pack the game reads keeps its own compression; the zip is only for the way.

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::process::{Command, Stdio};

use atlas_core::{err, AtlasError, Result};
use atlas_install::{RelPath, ZipWriter};
use atlas_jobs::JobSystem;
use atlas_project::{Package, Preset};

use crate::errors::{SIGN_FAILED, SIGN_NO_COMMAND, WRITE_FAILED};
use crate::identity::DEFAULT_VERSION;
use crate::pe;
use crate::shipped::Target;

/// The environment variable that holds the signing command: the program and its arguments.
pub const SIGN_VARIABLE: &str = "ATLAS_SIGN_COMMAND"; // fixed: EXP-H, the one place the command lives
/// The mark in the command that the executable's path replaces.
pub const FILE_MARK: &str = "{file}"; // fixed: EXP-H, the design's mark
/// The folder of the build cache where the executable is signed.
const SIGN_FOLDER: &str = "sign"; // fixed: inside the cache outside the project (section 6.1 item 2)

/// The signing command of an export with `preset`: none without `sign`, else `command` (the
/// engine's [`SIGN_VARIABLE`]), checked before anything is built.
///
/// # Errors
/// `ATL-EXPORT-0015` when the preset signs and there is no command.
pub fn sign_command<'a>(preset: &Preset, command: Option<&'a str>) -> Result<Option<&'a str>> {
    match (preset.sign, command) {
        (false, _) => Ok(None),
        (true, Some(command)) => Ok(Some(command)),
        (true, None) => Err(err!(
            SIGN_NO_COMMAND,
            preset = preset.name,
            variable = SIGN_VARIABLE
        )),
    }
}

/// The words of `command`: split at white space outside double quotes, the quotes removed, nothing
/// else changed (a `\` is a character of a path).
#[must_use]
pub fn command_words(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let (mut quoted, mut started) = (false, false);
    for c in command.chars() {
        match c {
            '"' => (quoted, started) = (!quoted, true),
            c if c.is_whitespace() && !quoted => {
                if started {
                    words.push(std::mem::take(&mut word));
                }
                started = false;
            }
            c => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}

/// An executable after the signing command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signed {
    /// Its bytes as the command left them.
    pub bytes: Vec<u8>,
    /// What the command printed, one line each, without empty lines.
    pub output: Vec<String>,
}

fn failed(file: &str, reason: impl std::fmt::Display) -> AtlasError {
    err!(SIGN_FAILED, file = file, reason = reason)
}

/// Signs the executable `bytes` of `machine`, named `file`, with `command` in the folder `sign/` of
/// the build cache `cache`, and gives the signed bytes. The file is removed from the cache in every
/// case.
///
/// # Errors
/// `ATL-EXPORT-0016` when the command is empty or has no [`FILE_MARK`], when it cannot start or
/// fails, and when it leaves no executable of `machine`; `ATL-EXPORT-0008` when the file cannot be
/// written to the cache.
pub fn sign_executable(
    command: &str,
    bytes: &[u8],
    file: &str,
    cache: &Path,
    machine: &Target,
) -> Result<Signed> {
    let words = command_words(command);
    let Some((program, args)) = words.split_first() else {
        return Err(failed(file, "the command is empty"));
    };
    if !args.iter().any(|a| a.contains(FILE_MARK)) {
        return Err(failed(
            file,
            format!("the command does not say where the executable goes: put {FILE_MARK} in it"),
        ));
    }
    let folder = cache.join(SIGN_FOLDER);
    let path = std::path::absolute(folder.join(file)).unwrap_or_else(|_| folder.join(file));
    std::fs::create_dir_all(&folder)
        .and_then(|()| atlas_core::fs::write_atomically(&path, bytes))
        .map_err(|e| err!(WRITE_FAILED, path = path.display(), reason = e))?;
    let result = run(program, args, &path, &folder, file, machine);
    let _ = std::fs::remove_file(&path);
    result
}

/// Runs the signing `program` with `args` on `path` and reads what it left.
fn run(
    program: &str,
    args: &[String],
    path: &Path,
    folder: &Path,
    file: &str,
    machine: &Target,
) -> Result<Signed> {
    let place = path.to_string_lossy();
    let output = Command::new(program)
        .args(args.iter().map(|a| a.replace(FILE_MARK, &place)))
        .current_dir(folder)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| failed(file, format!("the program `{program}` did not start ({e})")))?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    let lines: Vec<String> = text
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .map(str::to_owned)
        .collect();
    if !output.status.success() {
        return Err(failed(
            file,
            format!(
                "`{program}` ended with exit code {}: {}",
                output.status.code().unwrap_or(-1),
                lines.last().map_or("", String::as_str)
            ),
        ));
    }
    let bytes = std::fs::read(path)
        .map_err(|e| failed(file, format!("the signed file cannot be read ({e})")))?;
    if pe::read(&bytes).map(|e| e.machine) != Some(machine.machine) {
        return Err(failed(
            file,
            format!("the command left no executable of {}", machine.export.key()),
        ));
    }
    Ok(Signed {
        bytes,
        output: lines,
    })
}

/// The name of the zip of the game `name` of `preset`: `<name>-<version>-<target>.zip`, the version
/// of the preset's identity or the game's default.
#[must_use]
pub fn zip_name(name: &str, preset: &Preset) -> String {
    let version = preset
        .identity
        .version
        .as_ref()
        .map_or_else(|| DEFAULT_VERSION.to_owned(), ToString::to_string);
    format!("{name}-{version}-{}.zip", preset.target.key())
}

/// The files the zip of an export may write, none without one: the zip, then its name while it is
/// written, which an export that was killed may have left.
#[must_use]
pub fn zip_files(name: &str, preset: &Preset) -> Vec<String> {
    if preset.package != Package::Zip {
        return Vec::new();
    }
    let zip = zip_name(name, preset);
    vec![zip.clone(), partial_name(&zip)]
}

/// The name of the zip `zip` while it is written: never the name of a whole one.
#[must_use]
pub fn partial_name(zip: &str) -> String {
    format!(".{zip}.partial")
}

/// Writes the zip `zip` of the files `names` of the folder `out` into it, in name order, each
/// compressed on `threads` threads unless that does not make it smaller, and gives its size.
/// The zip gets its name when it is whole: a failure leaves the one that was there before.
///
/// # Errors
/// The errors of [`ZipWriter`]; `ATL-EXPORT-0008` when a file cannot be read or the zip written.
pub fn write_zip(out: &Path, zip: &str, names: &[String], threads: usize) -> Result<u64> {
    let jobs = JobSystem::new(threads)?;
    let partial = out.join(partial_name(zip));
    let written = write_partial(out, zip, names, &jobs, &partial);
    if written.is_err() {
        // The first error is the one to tell.
        let _ = std::fs::remove_file(&partial);
    }
    written
}

/// The steps of [`write_zip`]: into the file `partial`, to the disk, then the zip's name.
fn write_partial(
    out: &Path,
    zip: &str,
    names: &[String],
    jobs: &JobSystem,
    partial: &Path,
) -> Result<u64> {
    let failed =
        |path: &Path, e: std::io::Error| err!(WRITE_FAILED, path = path.display(), reason = e);
    let mut sorted: Vec<&String> = names.iter().collect();
    sorted.sort();
    let file = File::create(partial).map_err(|e| failed(partial, e))?;
    let mut writer = ZipWriter::new(zip, BufWriter::new(file));
    for name in sorted {
        let from = out.join(name);
        let mut data = File::open(&from).map_err(|e| failed(&from, e))?;
        writer.add_deflated(&RelPath::parse(zip, name)?, &mut data, jobs)?;
    }
    let file = writer.finish()?;
    let path = out.join(zip);
    let size = file
        .into_inner()
        .map_err(std::io::IntoInnerError::into_error)
        .and_then(|file| {
            file.sync_all()?;
            Ok(file.metadata()?.len())
        })
        .map_err(|e| failed(partial, e))?;
    std::fs::rename(partial, &path).map_err(|e| failed(&path, e))?;
    Ok(size)
}

#[cfg(test)]
#[path = "sign_tests.rs"]
mod tests;
