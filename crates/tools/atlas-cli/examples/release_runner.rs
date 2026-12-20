//! Builds the release runner an export ships (`atlas_cli::shipped`) and puts it beside a release
//! `atlas`: `cargo run -p atlas-cli --example release_runner [-- <target folder>]`, the engine's
//! own `target` by default.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use atlas_cli::export::RUNNER_FILE;
use atlas_cli::shipped::{process_places, release_runner, release_runner_path};

fn build(root: &Path, target: &Path) -> std::io::Result<PathBuf> {
    let built = target.join("shipped");
    let status = release_runner(root, &built, &process_places()).status()?;
    if !status.success() {
        return Err(std::io::Error::other("cargo did not build the runner"));
    }
    let runner = target.join("release").join(RUNNER_FILE);
    std::fs::create_dir_all(target.join("release"))?;
    std::fs::copy(release_runner_path(&built), &runner)?;
    Ok(runner)
}

fn main() -> ExitCode {
    let Some(root) = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3) else {
        return ExitCode::FAILURE;
    };
    let target = std::env::args_os()
        .nth(1)
        .map_or_else(|| root.join("target"), PathBuf::from);
    match build(root, &target) {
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
