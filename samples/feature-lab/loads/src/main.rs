//! The project's own binary: it registers the loads and runs the project folder it is given
//! (`atlas run` builds and starts it).

mod loads;

fn main() -> std::process::ExitCode {
    atlas_runtime::project_main(loads::setup)
}

/// Every scenario of `tests/` passes with the project's own setup (`atlas test --bless` records
/// the golden replay again).
#[cfg(test)]
#[test]
fn scenarios_pass() {
    let report = atlas_test::Harness::new(loads::setup).run_folder(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")),
        &atlas_test::Options::from_env(),
    );
    assert!(report.passed(), "{}", report.lines().join("\n"));
}
