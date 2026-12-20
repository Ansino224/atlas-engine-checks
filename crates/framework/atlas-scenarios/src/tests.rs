//! Tests of the arena scenario: its builder is deterministic, and its manifest keeps it below the
//! examples and the tools.

use proptest::prelude::*;

use crate::arena::world::{build, registry, ArenaParams};
use crate::arena::{check, reference_scenario};
use atlas_replay::hash_world;

fn world_hash(seed: u64, agents: usize) -> u64 {
    let params = ArenaParams {
        agents,
        ..ArenaParams::default()
    };
    let sim = build(&params, seed, 1).unwrap();
    hash_world(&sim.world, &registry().unwrap())
}

#[test]
fn the_scenario_builder_is_deterministic_run_twice() {
    let params = ArenaParams {
        agents: 500,
        ..ArenaParams::default()
    };
    let run = || {
        let mut sim = build(&params, 77, 2).unwrap();
        for _ in 0..40 {
            sim.step().unwrap();
        }
        hash_world(&sim.world, &registry().unwrap())
    };
    assert_eq!(run(), run());
}

proptest! {
    /// Building the arena twice with the same seed and size gives the same world, whatever they
    /// are.
    #[test]
    fn building_the_arena_with_the_same_seed_gives_the_same_world_hash(
        seed in any::<u64>(),
        agents in 1usize..300,
    ) {
        prop_assert_eq!(world_hash(seed, agents), world_hash(seed, agents));
    }
}

#[test]
fn the_declared_check_passes_on_one_and_two_threads() {
    let report = check(&[1, 2]).unwrap();
    assert!(report.passed(), "{report:?}");
    assert_eq!(report.runs.len(), 4, "two thread counts, two repeats each");
    assert_eq!(reference_scenario().params.agents, 2000);
}

#[test]
fn atlas_scenarios_has_no_dependency_on_an_example_or_a_tool() {
    const TOOLS: [&str; 4] = ["atlas-cli", "atlas-ci", "atlas-mcp", "atlas-explain"];
    let manifest = include_str!("../Cargo.toml");
    let mut in_dependencies = false;
    let mut checked = 0;
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            in_dependencies = matches!(
                line,
                "[dependencies]" | "[dev-dependencies]" | "[build-dependencies]"
            );
            continue;
        }
        if !in_dependencies || line.is_empty() {
            continue;
        }
        let name = line.split(['.', ' ', '=']).next().unwrap_or_default();
        checked += 1;
        assert!(
            !name.starts_with("example-"),
            "depends on the example {name}"
        );
        assert!(!TOOLS.contains(&name), "depends on the tool {name}");
    }
    assert!(checked > 0, "the manifest lists no dependency");
}
