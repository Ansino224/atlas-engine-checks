//! A scenario reads the pose hash of an `Animator` (AN-4), and a golden replay keeps it.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own setup must give"
)]

use crate::common::Scratch;

use atlas_runtime::Animator;
use atlas_test::{write_project, Harness, Options, Scenario, Status};

const RIG: &str = include_str!("../data/rig.gltf");

const SCENE: &str = "//! atlas scene 1\n{\n  entities: [\n    { id: \"ent_hero1\", transform: { position: [0.0, 0.0, 0.0] }, \
Animator: { skeleton: \"models/rig.gltf\", clip: \"Walk\", speed: 1.0, time: 0.0, playing: true, looping: true, pose_hash: 0 } },\n  ],\n}\n";

/// Plays a third of a second, reads the pose hash, then keeps half a second in a golden replay.
const POSE: &str = r#"//! atlas scenario 1
{
  name: "pose",
  steps: [
    { id: "play", wait: { ticks: 20 } },
    { id: "hash", query: { entity: "ent_hero1", field: "Animator.pose_hash", name: "pose" } },
    { id: "replay", golden: { file: "tests/replays/pose.atl", ticks: 30, every: 10 } },
  ],
}
"#;

#[test]
fn scenario_reads_pose_hash_field() {
    let scratch = Scratch::new("pose");
    write_project(scratch.path(), SCENE, &[("models/rig.gltf", RIG)]).unwrap();
    // The pose hash after 20 ticks, read from a run of the project directly.
    let mut run = atlas_runtime::run_project(scratch.path(), |_| {}).unwrap();
    for _ in 0..20 {
        run.step().unwrap();
    }
    let mut host = run.into_host();
    let mut hashes = Vec::new();
    host.sim_mut()
        .world
        .for_each::<(&Animator,)>(|_, (animator,)| hashes.push(animator.pose_hash))
        .unwrap();
    assert_eq!(hashes.len(), 1);
    assert_ne!(hashes[0], 0);

    let scenario = Scenario::from_atl("pose", POSE).unwrap();
    let harness = Harness::data().component::<Animator>();
    let bless = Options {
        bless: true,
        ..Options::default()
    };
    let case = harness.run(scratch.path(), "tests/pose.scenario.atl", &scenario, &bless);
    assert_eq!(case.status, Status::Passed, "{:?}", case.message);
    assert!(
        case.log
            .iter()
            .any(|l| *l == format!("pose = {}", hashes[0])),
        "the query reads the hash: {:?}",
        case.log
    );
    let golden = scratch.read("tests/replays/pose.atl");
    assert!(golden.contains("Animator.pose_hash"), "{golden}");
    let again = harness.run(
        scratch.path(),
        "tests/pose.scenario.atl",
        &scenario,
        &Options::default(),
    );
    assert_eq!(again.status, Status::Passed, "{:?}", again.message);
}
