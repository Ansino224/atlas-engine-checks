//! Old files keep loading (docs/design/foundations/format-upgrades.md): every fixture of the
//! scenario and golden replay formats under `tests/fixtures/formats/<format>/v<N>/`.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own fixtures must give"
)]

use std::path::PathBuf;

use atlas_reflect::Value;
use atlas_test::{GoldenReplay, Scenario, StepKind, Subject};

fn fixture(format: &str, version: u32, file: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats")
        .join(format)
        .join(format!("v{version}"))
        .join(file);
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn old_scenario_fixtures_load() {
    let scenario = Scenario::from_atl("walk.atl", &fixture("scenario", 1, "walk.atl")).unwrap();
    assert_eq!(scenario.name.as_deref(), Some("walk"));
    assert_eq!(scenario.seed, Some(1));
    assert_eq!(scenario.steps.len(), 8);
    assert_eq!(scenario.total_ticks(), 50);
    assert!(matches!(
        &scenario.steps[4].kind,
        StepKind::Check { subject: Subject::Query(name), equals: Value::Float(e), .. }
            if name == "x" && (*e - 1.0).abs() < 1e-12
    ));
}

#[test]
fn old_golden_replay_fixtures_load() {
    let golden =
        GoldenReplay::from_atl("walk.atl", &fixture("golden_replay", 1, "walk.atl")).unwrap();
    assert_eq!(golden.scenario, "walk");
    assert_eq!(golden.every, 10);
    assert_eq!(golden.checkpoints.len(), 1);
    assert_eq!(golden.checkpoints[0].tick, 10);
    assert_eq!(golden.checkpoints[0].state.len(), 4);
    assert_eq!(golden.checkpoints[0].state[1].field, "position.x");
}

#[test]
fn scenario_and_golden_newer_versions_are_refused() {
    let newer = fixture("scenario", 1, "walk.atl").replace("scenario 1", "scenario 2");
    let error = Scenario::from_atl("walk.atl", &newer).unwrap_err();
    assert!(error.to_string().contains("ATL-FORMAT-0007"), "{error}");
    let newer =
        fixture("golden_replay", 1, "walk.atl").replace("golden_replay 1", "golden_replay 2");
    let error = GoldenReplay::from_atl("walk.atl", &newer).unwrap_err();
    assert!(error.to_string().contains("ATL-FORMAT-0007"), "{error}");
}
