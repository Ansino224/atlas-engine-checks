use crate::plan::Action;
use crate::release_size::{
    build_command, measure, runner_path, shipped_build_command, shipped_check_command,
    shipped_path, shipped_row, size_row, RELEASE_SIZE_STEP,
};
use crate::steps::STEPS;
use crate::test_support::Fixture;
use crate::tier::Tier;

#[test]
fn release_size_row_is_reported() {
    let over = size_row(12_345_678);
    assert!(over.contains("12.35 MB"), "{over}");
    assert!(over.contains("12345678 bytes"), "{over}");
    assert!(
        over.contains("project,window"),
        "names the features: {over}"
    );
    assert!(over.ends_with("T-49 (under 5 MB): missed"), "{over}");
    let under = size_row(4_999_999);
    assert!(under.ends_with("T-49 (under 5 MB): met"), "{under}");
    let at = size_row(5_000_000);
    assert!(at.ends_with("missed"), "5 MB is not under 5 MB: {at}");
}

#[test]
fn the_row_reads_the_size_of_the_built_runner() {
    let fixture = Fixture::new();
    fixture.write("release/examples/runner.exe", &[0; 1234]);
    let row = measure(
        &fixture.root().join("release/examples/runner.exe"),
        size_row,
    )
    .unwrap();
    assert_eq!(row, size_row(1234));
    let missing = measure(&fixture.root().join("nothing.exe"), size_row).unwrap_err();
    assert!(missing.contains("nothing.exe"), "names the path: {missing}");
}

#[test]
fn the_minimal_runner_is_the_project_runner_with_the_template_features() {
    let cmd = build_command();
    let args = cmd.args.join(" ");
    assert_eq!(cmd.program, "cargo");
    assert!(
        args.starts_with("build --locked --release -p atlas-runtime --example project_run"),
        "the shipped release profile: {args}"
    );
    assert!(
        args.ends_with("--no-default-features --features project,window"),
        "{args}"
    );
    let path = runner_path(std::path::Path::new("t"));
    assert!(path.starts_with("t/release/examples"), "{}", path.display());
    assert!(path.to_string_lossy().contains("project_run"));
}

#[test]
fn the_release_size_step_runs_only_in_t3() {
    let step = STEPS
        .iter()
        .find(|s| s.name == RELEASE_SIZE_STEP)
        .unwrap_or_else(|| panic!("no step {RELEASE_SIZE_STEP}"));
    assert_eq!(
        step.tier,
        Tier::T3,
        "a fat-LTO build stays out of T1 and T2"
    );
    assert!(matches!(step.action, Action::Custom(_)));
}

#[test]
fn the_shipped_runner_is_built_measured_and_checked() {
    let target = std::path::Path::new("t");
    let build = shipped_build_command(target).args.join(" ");
    assert_eq!(
        build,
        "run --locked -p atlas-cli --example release_runner -- t"
    );
    let path = shipped_path(target);
    assert!(path.starts_with("t/release"), "{}", path.display());
    assert!(path.to_string_lossy().contains("atlas-runner"));
    let check = shipped_check_command().args.join(" ");
    assert!(check.ends_with("-- --ignored release::"), "{check}");
    let row = shipped_row(14_880_000);
    assert!(row.contains("14.88 MB (14880000 bytes)"), "{row}");
}
