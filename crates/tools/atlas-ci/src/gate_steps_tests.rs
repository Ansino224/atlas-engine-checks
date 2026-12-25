//! The steps of the milestone gates: what each builds and runs, and their order.

use std::path::PathBuf;

use crate::exec::Cmd;
use crate::gate_steps::{GATE_A_STEP, GATE_B_STEP};
use crate::plan::{Action, Mode, Plan, Scope};
use crate::plan_tests::{named, runs};
use crate::select::Selection;
use crate::tier::Tier;

fn commands(step: &str) -> Vec<Cmd> {
    let plan = Plan {
        tier: Tier::T2,
        scope: Scope::Full,
        target_dir: PathBuf::from("/t"),
        base: None,
        windows: false,
        hosted_ci: false,
        features: Vec::new(),
        first: Vec::new(),
    };
    match named(step).action {
        Action::Build(f) => f(&plan),
        _ => panic!("{step} is not a build step"),
    }
}

/// The packages a command builds.
fn built(cmd: &Cmd) -> Vec<&str> {
    let pairs = cmd.args.windows(2).filter(|w| w[0] == "-p");
    pairs.map(|w| w[1].as_str()).collect()
}

#[test]
fn a_t2_runs_gate_b_right_after_gate_a_with_the_programs_it_built() {
    let full = Selection::Full(vec!["test".to_string()]);
    let t2 = runs(Tier::T2, &full, Mode::Normal);
    let at = |name: &str| t2.iter().position(|s| *s == name);
    let a = at(GATE_A_STEP).expect("Gate A in a T2");
    assert_eq!(at(GATE_B_STEP), Some(a + 1));
    assert!(!runs(Tier::T1, &full, Mode::Normal).contains(&GATE_B_STEP));
    assert_eq!(GATE_B_STEP, "Gate B chain (atlas-studio --gate-b)");

    let (first, second) = (commands(GATE_A_STEP), commands(GATE_B_STEP));
    assert_eq!((first.len(), second.len()), (2, 2));
    // The same build and the runner of an exported game: only the runner is new.
    let shared = built(&first[0]);
    assert_eq!(built(&second[0])[..shared.len()], shared[..]);
    assert_eq!(built(&second[0])[shared.len()..], ["atlas-runner"]);
    let options = |cmd: &Cmd| cmd.args.split(|a| a == "-p").next().map(<[_]>::to_vec);
    assert_eq!(options(&first[0]), options(&second[0]));
    // The same Studio with the same runner, and nothing rewritten.
    assert_eq!(first[1].program, second[1].program);
    assert_eq!(second[1].args[..2], ["--gate-b", "--runner"]);
    assert_eq!(first[1].args[2], second[1].args[2]);
    assert_eq!(second[1].args.len(), 3);
}
