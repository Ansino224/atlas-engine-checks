//! Builds the release runner an export ships (`atlas_cli::shipped`) and puts it beside a release
//! `atlas`: `cargo run -p atlas-cli --example release_runner [-- <target folder> [<target>]]`,
//! the engine's own `target` and the host by default. The runner of another target
//! (`windows-arm64`) goes to `release/runners/<target>/`, where `atlas export` looks for it.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use atlas_cli::shipped::{
    host, process_places, release_runner, release_runner_path, runner_place, target_named, Target,
};

fn build(root: &Path, target: &Path, machine: &Target) -> std::io::Result<PathBuf> {
    let built = target.join("shipped");
    let status = release_runner(root, &built, &process_places(), machine).status()?;
    if !status.success() {
        return Err(std::io::Error::other("cargo did not build the runner"));
    }
    let runner = target.join("release").join(runner_place(machine));
    if let Some(folder) = runner.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::copy(release_runner_path(&built, machine), &runner)?;
    Ok(runner)
}

fn main() -> ExitCode {
    let Some(root) = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3) else {
        return ExitCode::FAILURE;
    };
    let mut args = std::env::args_os().skip(1);
    let target = args
        .next()
        .map_or_else(|| root.join("target"), PathBuf::from);
    let machine = match args.next() {
        None => host(),
        Some(name) => match target_named(&name.to_string_lossy()) {
            Ok(machine) => machine,
            Err(error) => {
                eprintln!("error: {error}");
                return ExitCode::FAILURE;
            }
        },
    };
    match build(root, &target, machine) {
        Ok(runner) => {
            println!("release runner: {}", runner.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
