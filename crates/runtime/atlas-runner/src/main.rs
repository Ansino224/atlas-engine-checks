//! The prebuilt runner of the engine (build-system design, section 6.2): plays the pack
//! `<exe stem>.atlaspack` beside the executable, or the one `--pack <file>` names, through the
//! one runner library of the engine (`atlas_runtime::runner_main`). A data project exports as
//! this binary renamed to the project's name and its pack; nothing of the project folder is read.

use std::process::ExitCode;

fn main() -> ExitCode {
    atlas_runtime::runner_main(|_| {})
}
