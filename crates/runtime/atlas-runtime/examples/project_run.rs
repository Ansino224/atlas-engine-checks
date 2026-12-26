//! A data project run through the runtime's own command line: `cargo run -p atlas-runtime
//! --features window --example project_run -- <folder> --window` shows its scene in a window.

fn main() -> std::process::ExitCode {
    atlas_runtime::project_main(|_| {})
}
