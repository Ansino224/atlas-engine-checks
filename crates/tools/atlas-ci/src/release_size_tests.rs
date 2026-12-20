use crate::plan::Action;
use crate::release_size::{
    check_target, measure, minimal_folder, parse_args, runner_command, runner_path,
    shipped_build_command, shipped_check_command, shipped_path, shipped_row, size_row, Size,
    RELEASE_SIZE_STEP,
};
use crate::steps::STEPS;
use crate::test_support::Fixture;
use crate::tier::Tier;

fn size(bytes: u64, compressed: u64) -> Size {
    Size { bytes, compressed }
}

#[test]
fn release_size_row_is_reported() {
    let over = size_row(size(12_345_678, 5_678_000));
    assert!(over.contains("12.35 MB"), "{over}");
    assert!(over.contains("12345678 bytes"), "{over}");
    assert!(over.contains("5.68 MB (5678000 bytes) in a zip"), "{over}");
    assert!(
        over.contains("features window"),
        "names the features: {over}"
    );
    assert!(
        over.ends_with("T-49a (under 5 MB in a zip): missed"),
        "{over}"
    );
    let under = size_row(size(9_602_048, 4_999_999));
    assert!(
        under.ends_with("T-49a (under 5 MB in a zip): met"),
        "{under}"
    );
    let at = size_row(size(9_602_048, 5_000_000));
    assert!(at.ends_with("missed"), "5 MB is not under 5 MB: {at}");
}

#[test]
fn a_minimal_runner_over_the_target_is_a_failure() {
    assert_eq!(check_target(size(9_602_048, 4_999_999)), Ok(()));
    let error = check_target(size(9_602_048, 5_000_000)).unwrap_err();
    assert!(
        error.contains("T-49a") && error.contains("5000000 bytes"),
        "{error}"
    );
}

#[test]
fn the_size_of_the_built_runner_is_also_measured_compressed() {
    let fixture = Fixture::new();
    fixture.write("release/runner.exe", &[0; 1234]);
    let size = measure(&fixture.root().join("release/runner.exe")).unwrap();
    assert_eq!(size.bytes, 1234);
    assert!(size.compressed < 100, "{size}");
    let missing = measure(&fixture.root().join("nothing.exe")).unwrap_err();
    assert!(missing.contains("nothing.exe"), "names the path: {missing}");
}

#[test]
fn the_minimal_runner_is_the_runner_of_an_export_without_optional_systems() {
    let target = std::path::Path::new("t");
    let minimal = runner_command(target, true, None);
    let args = minimal.args.join(" ");
    assert_eq!(minimal.program, "cargo");
    assert!(
        args.starts_with(
            "rustc --locked --release -p atlas-runner --target x86_64-pc-windows-msvc"
        ),
        "the shipped release profile: {args}"
    );
    assert!(args.contains("+crt-static"), "as it ships: {args}");
    assert!(
        args.ends_with("--target-dir t --no-default-features --features window"),
        "{args}"
    );
    let map = std::path::Path::new("m.map");
    let full = runner_command(target, false, Some(map)).args.join(" ");
    assert!(
        full.ends_with("--target-dir t -- -Clink-arg=/MAP:m.map"),
        "{full}"
    );
    let path = runner_path(target);
    assert!(
        path.starts_with("t/x86_64-pc-windows-msvc/release"),
        "{}",
        path.display()
    );
    assert!(path.to_string_lossy().contains("atlas-runner"));
    assert_ne!(minimal_folder(target), target);
    assert_ne!(
        runner_path(&minimal_folder(target)),
        shipped_path(target),
        "one build does not overwrite the other"
    );
}

#[test]
fn the_number_of_crates_is_an_option() {
    let parse =
        |args: &[&str]| parse_args(&args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>());
    assert_eq!(parse(&[]), Ok(25));
    assert_eq!(parse(&["--crates", "3"]), Ok(3));
    assert!(parse(&["--crates", "x"]).is_err());
    assert!(parse(&["--crates"]).is_err());
    assert!(parse(&["--all"]).is_err());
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
    let row = shipped_row(size(14_880_000, 8_200_000));
    assert!(row.contains("14.88 MB (14880000 bytes)"), "{row}");
}
