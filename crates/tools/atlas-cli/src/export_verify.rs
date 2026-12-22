//! `atlas export --verify` (EXP-B): the exported executable plays its own pack without a window
//! and must end with the result of the project folder after the same ticks.
//!
//! Both runs write into empty folders of the build cache, never into the project or the user's
//! data folder, so an old save changes neither; a native project's own run plays a copy of the
//! project there.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use atlas_core::{err, AtlasError, Result};
use atlas_runtime::{run_source, FolderSource, Writes};

use crate::cli_run::DEFAULT_FRAMES;
use crate::errors::VERIFY_FAILED;
use crate::export_report::{ExportReport, Method, Verified};

/// The folder of a check under the project's build cache.
const VERIFY_DIR: &str = "verify"; // fixed: a name of its own in the cache
/// How long the exported game may take for its ticks.
const DEADLINE: Duration = Duration::from_mins(2); // fixed: a second of simulation on a slow machine, and a hung game still ends
/// The pause between two looks at the running game.
const POLL: Duration = Duration::from_millis(5); // fixed: short next to the start of a process

fn failed(reason: impl std::fmt::Display) -> AtlasError {
    err!(VERIFY_FAILED, reason = reason)
}

/// Keeps a child process from opening a console window.
#[cfg(windows)]
fn without_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000; // fixed: the Windows process creation flag
    command.creation_flags(CREATE_NO_WINDOW);
}

/// Keeps a child process from opening a console window.
#[cfg(not(windows))]
fn without_window(_command: &mut Command) {}

/// Runs `exe` with `args` and `user` as the user's data folder; its output goes to the file `log`
/// and is returned.
fn run(exe: &Path, args: &[&str], user: &Path, log: &Path, deadline: Duration) -> Result<String> {
    let file = File::create(log).map_err(failed)?;
    let errors = file.try_clone().map_err(failed)?;
    let mut command = atlas_core::process::command(exe);
    command
        .args(args)
        .current_dir(user)
        .env("APPDATA", user)
        .env("XDG_DATA_HOME", user)
        .stdin(Stdio::null())
        .stdout(file)
        .stderr(errors);
    without_window(&mut command);
    let mut child = command
        .spawn()
        .map_err(|e| failed(format!("{} did not start ({e})", exe.display())))?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(failed)? {
            break status;
        }
        if start.elapsed() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(failed(format!(
                "the game did not end in {} s",
                deadline.as_secs()
            )));
        }
        std::thread::sleep(POLL);
    };
    let output = std::fs::read(log).map_err(failed)?;
    let output = String::from_utf8_lossy(&output).into_owned();
    if status.success() {
        return Ok(output);
    }
    let last = output.lines().rfind(|l| !l.trim().is_empty());
    Err(failed(format!(
        "the game ended with exit code {}: {}",
        status.code().unwrap_or(-1),
        last.unwrap_or("it printed nothing")
    )))
}

/// The result in the last line of `output` that starts with `start`.
fn result_of(output: &str, start: &str) -> Result<String> {
    output
        .lines()
        .rev()
        .find(|l| l.starts_with(start))
        .and_then(|l| l.split_once(" result "))
        .map(|(_, result)| result.trim().to_owned())
        .ok_or_else(|| failed("the game printed no result"))
}

/// The result of the project folder after the same ticks.
fn folder_result(dir: &Path, base: &Path, ticks: u64) -> Result<String> {
    let source = Arc::new(FolderSource::new(dir));
    let mut run = run_source(source, &Writes::User(base.to_path_buf()), |_| {})?;
    for _ in 0..ticks {
        run.step()?;
    }
    Ok(run.report()?.hash.to_string())
}

/// Copies the project in `from` to `to` without the folders `skip` and the hidden ones (a save is
/// in `.atlas`).
fn copy_project(from: &Path, to: &Path, skip: &[PathBuf]) -> Result<()> {
    std::fs::create_dir_all(to).map_err(failed)?;
    for entry in std::fs::read_dir(from).map_err(failed)? {
        let entry = entry.map_err(failed)?;
        let (path, kind) = (entry.path(), entry.file_type().map_err(failed)?);
        if kind.is_file() {
            std::fs::copy(&path, to.join(entry.file_name())).map_err(failed)?;
        } else if kind.is_dir()
            && !entry.file_name().to_string_lossy().starts_with('.')
            && !skip.contains(&path)
        {
            copy_project(&path, &to.join(entry.file_name()), skip)?;
        }
    }
    Ok(())
}

/// Plays the export of the project in `dir` that `report` tells of and compares its result with
/// the project folder's.
///
/// # Errors
/// `ATL-EXPORT-0012` when the game does not start, fails, does not end, prints no result or ends
/// with another result, and when the project folder does not run.
pub fn verify_export(dir: &Path, report: &ExportReport) -> Result<Verified> {
    let base = std::path::absolute(report.cache.join(VERIFY_DIR)).map_err(failed)?;
    let _ = std::fs::remove_dir_all(&base);
    let folder = |name: &str| -> Result<PathBuf> {
        let path = base.join(name);
        std::fs::create_dir_all(&path).map_err(failed)?;
        Ok(path)
    };
    let dir = std::path::absolute(dir).map_err(failed)?;
    let exe = report
        .files
        .iter()
        .find(|(name, _)| Path::new(name).extension().is_some_and(|e| e == "exe"))
        .map(|(name, _)| std::path::absolute(report.out.join(name)))
        .ok_or_else(|| failed("the export has no executable"))?
        .map_err(failed)?;
    let ticks = DEFAULT_FRAMES.to_string();
    let game = run(
        &exe,
        &["--headless", "--frames", &ticks, "--result"],
        &folder("game")?,
        &base.join("game.log"),
        DEADLINE,
    )?;
    let game = result_of(&game, "atlas runner: ")?;
    let project = match report.method {
        Method::Prebuilt => folder_result(&dir, &folder("project")?, DEFAULT_FRAMES)
            .map_err(|e| failed(format!("the project folder does not run: {e}")))?,
        Method::Native => {
            // The game on a folder keeps its saves in the folder, so it plays a copy.
            let copy = base.join("copy");
            let out = std::path::absolute(&report.out).map_err(failed)?;
            copy_project(&dir, &copy, &[dir.join("target"), out])?;
            let output = run(
                &exe,
                &[&copy.to_string_lossy(), "--frames", &ticks],
                &folder("project")?,
                &base.join("project.log"),
                DEADLINE,
            )?;
            result_of(&output, "atlas run: ")?
        }
    };
    if game != project {
        return Err(failed(format!(
            "after {ticks} ticks its result is {game} and the project's is {project}"
        )));
    }
    Ok(Verified {
        ticks: DEFAULT_FRAMES,
        result: game,
    })
}

#[cfg(test)]
#[path = "export_verify_tests.rs"]
mod tests;
