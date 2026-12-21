//! The sample `samples/rp1-0` (NAV-4): 1 000 agents on a grid, a native project whose crate is
//! outside the workspace. Its crowd is compiled here from its own source, so the gate runs its
//! scenario `walk` at one and at four threads against the golden replays; the sample's own
//! `cargo test` (through `atlas test`) runs that and its tests of the agents.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own setup must give"
)]

use std::path::Path;

use crate::common::Scratch;
use crate::third_person::copy;

use atlas_test::{Harness, Options, Scenario, Status};

#[path = "../../../../../samples/rp1-0/src/crowd.rs"]
mod crowd;

#[test]
fn rp1_0_walk_passes_at_one_and_four_threads() {
    let scratch = Scratch::new("rp1-0");
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples/rp1-0");
    for folder in ["scenes", "tests"] {
        copy(&sample.join(folder), &scratch.path().join(folder));
    }
    for file in ["project.atl", "settings.atl", "input.atl"] {
        std::fs::copy(sample.join(file), scratch.path().join(file)).unwrap();
    }
    let file = "tests/walk.scenario.atl";
    let scenario = Scenario::from_atl(file, &scratch.read(file)).unwrap();
    assert_eq!(
        scenario.threads,
        [1, 4],
        "the scenario compares 1 and N threads"
    );
    let report = Harness::new(crowd::setup)
        .component::<crowd::Crowd>()
        .run_folder(scratch.path(), &Options::default());
    assert_eq!(report.cases.len(), 1, "{:?}", report.cases);
    let case = &report.cases[0];
    assert_eq!(case.status, Status::Passed, "{:?}", case.message);
}
