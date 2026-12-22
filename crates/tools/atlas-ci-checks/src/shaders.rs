//! The shader check of the run: `atlas shader check` on the engine and on every project of the
//! repository that has shaders, with the `atlas` the run built (SH-2, a T2 step).
//!
//! [`step`] builds `atlas` with the same packages as the Gate A step, so after that step cargo
//! has nothing left to build; [`check`] is the part without a process.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;

use crate::console::say;
use crate::repo::Repo;
use crate::report::Report;

/// Where the projects of the repository are.
const PROJECTS: &str = "samples"; // fixed: the folder of the sample projects
/// The manifest of a project.
const MANIFEST: &str = "project.atl"; // fixed: the file name of the project manifest

/// Whether a command passed, and the lines it printed.
pub type Ran = (bool, Vec<String>);

/// The project folders that hold at least one `.wgsl` file, sorted.
pub fn projects(repo: &Repo) -> Vec<String> {
    let found: BTreeSet<String> = repo
        .files_with_extension(&[PROJECTS], &["wgsl"])
        .iter()
        .filter_map(|file| {
            Path::new(file)
                .ancestors()
                .skip(1)
                .filter_map(Path::to_str)
                .find(|dir| !dir.is_empty() && repo.is_file(&format!("{dir}/{MANIFEST}")))
                .map(str::to_owned)
        })
        .collect();
    found.into_iter().collect()
}

/// Runs `atlas shader check` through `atlas` (given the arguments, it tells whether the command
/// passed and its lines) on the engine, then on each of [`projects`].
///
/// # Errors
/// The message of `atlas` when it does not start.
pub fn check(
    repo: &Repo,
    atlas: &mut dyn FnMut(&[&str]) -> Result<Ran, String>,
) -> Result<Report, String> {
    let projects = projects(repo);
    let mut report = Report::new();
    for project in std::iter::once(None).chain(projects.iter().map(Some)) {
        let mut args = vec!["shader", "check"];
        args.extend(project.map(String::as_str));
        let (passed, lines) = atlas(&args)?;
        for line in lines {
            report.note(line);
        }
        if !passed {
            report.finding(format!("atlas {} failed", args.join(" ")));
        }
    }
    Ok(report)
}

/// The step of the run: builds `atlas` with `profile` (its folder under `target_dir` has the
/// same name), then [`check`]. The lines go to `out`.
///
/// # Errors
/// A message when the build or a shader fails, or a process does not start.
pub fn step(
    repo: &Repo,
    target_dir: &Path,
    profile: &str,
    out: &mut dyn Write,
) -> Result<(), String> {
    let run = |program: &Path, args: &[&str]| {
        let output = crate::quiet::command(program)
            .args(args)
            .current_dir(repo.root())
            .output()
            .map_err(|e| format!("cannot start {}: {e}", program.display()))?;
        let mut lines = Vec::new();
        for stream in [&output.stdout, &output.stderr] {
            lines.extend(String::from_utf8_lossy(stream).lines().map(str::to_owned));
        }
        Ok::<_, String>((output.status.success(), lines))
    };
    let (built, lines) = run(
        Path::new("cargo"),
        &[
            "build",
            "--locked",
            "--quiet",
            "--profile",
            profile,
            "-p",
            "atlas-cli",
            "-p",
            "atlas-studio",
        ],
    )?;
    if !built {
        for line in lines {
            say(out, &line);
        }
        return Err("atlas does not build".to_owned());
    }
    let exe = format!("atlas{}", std::env::consts::EXE_SUFFIX);
    let atlas = target_dir.join(profile).join(exe);
    let report = check(repo, &mut |args| run(&atlas, args))?;
    for line in report.lines() {
        say(out, line);
    }
    if report.failed() {
        return Err("a shader does not validate".to_owned());
    }
    Ok(())
}
