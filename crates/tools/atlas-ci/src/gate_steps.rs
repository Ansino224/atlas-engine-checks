//! The steps of the milestone gates: each builds the programs of its chain and runs the chain.

use crate::exec::{built_program, Cmd};
use crate::plan::Plan;
use crate::steps::{program, CI_PROFILE};

/// The step of Gate A.
pub const GATE_A_STEP: &str = "Gate A chain (atlas-studio --gate-a)"; // fixed: the step name the docs cite
/// The step of Gate B.
pub const GATE_B_STEP: &str = "Gate B chain (atlas-studio --gate-b)"; // fixed: the step name the docs cite

/// The Gate A chain of the engine, with the runner built beside the Studio.
pub(crate) fn gate_a(plan: &Plan) -> Vec<Cmd> {
    chain(
        plan,
        "--gate-a",
        "the Gate A chain failed",
        &["atlas-cli", "atlas-studio"],
    )
}

/// The Gate B chain over the third-person sample. Right after Gate A it builds one program more,
/// the runner an export copies.
pub(crate) fn gate_b(plan: &Plan) -> Vec<Cmd> {
    chain(
        plan,
        "--gate-b",
        "the Gate B chain failed",
        &["atlas-cli", "atlas-studio", "atlas-runner"],
    )
}

fn chain(plan: &Plan, gate: &str, failed: &str, packages: &[&str]) -> Vec<Cmd> {
    let mut build = vec!["build", "--locked", "--profile", CI_PROFILE];
    for package in packages {
        build.extend(["-p", package]);
    }
    let runner = built_program(&plan.target_dir, CI_PROFILE, "atlas");
    vec![
        Cmd::cargo("build the programs of the chain", &build),
        program(
            plan,
            CI_PROFILE,
            failed,
            "atlas-studio",
            &[gate, "--runner", &runner.to_string_lossy()],
        ),
    ]
}
