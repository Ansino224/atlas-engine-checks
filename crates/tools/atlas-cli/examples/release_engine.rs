//! The programs of an engine release (`atlas_cli::shipped`), for `atlas-ci beta`:
//!
//! - `release_engine build <target folder> <out folder> <channel>` builds the Studio, `atlas`,
//!   `atlas-mcp` and the runner an export ships for every target, and puts them in the out folder
//!   (another target's runner in `runners/<target>/`);
//! - `release_engine check <path>...` reads every file of the paths and prints one line per C
//!   runtime library one loads and per folder of this machine one names; nothing when clean.

use std::io::{Error, Result};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use atlas_cli::shipped::{
    check_files, host, machine_folders, process_places, release_folder, release_programs,
    release_runner, release_runner_path, runner_place, TARGETS,
};

const USE: &str =
    "usage: release_engine build <target folder> <out folder> <channel> | check <path>...";

fn finish(mut build: Command) -> Result<()> {
    if build.status()?.success() {
        Ok(())
    } else {
        Err(Error::other("cargo did not build the release programs"))
    }
}

fn build(root: &Path, target: &Path, out: &Path, channel: &str) -> Result<()> {
    let (built, places) = (target.join("shipped"), process_places());
    finish(release_programs(root, &built, &places, channel))?;
    std::fs::create_dir_all(out)?;
    for name in ["atlas-studio", "atlas", "atlas-mcp"] {
        let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        std::fs::copy(release_folder(&built, host()).join(&file), out.join(&file))?;
    }
    // The runner of every target: the host's beside `atlas`, the others in `runners/<target>/`.
    for machine in &TARGETS {
        finish(release_runner(root, &built, &places, machine))?;
        let to = out.join(runner_place(machine));
        if let Some(folder) = to.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::copy(release_runner_path(&built, machine), to)?;
    }
    Ok(())
}

fn check(root: &Path, paths: &[PathBuf]) -> Result<()> {
    let folders = machine_folders(&process_places(), root)
        .ok_or_else(|| Error::other("the user's folder is not known, so nothing can be checked"))?;
    for fault in check_files(paths, &folders)? {
        println!("{fault}");
    }
    Ok(())
}

fn main() -> ExitCode {
    let Some(root) = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3) else {
        return ExitCode::FAILURE;
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args.as_slice() {
        ["build", target, out, channel] => build(root, Path::new(target), Path::new(out), channel),
        ["check", paths @ ..] if !paths.is_empty() => {
            let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
            check(root, &paths)
        }
        _ => Err(Error::other(USE)),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
