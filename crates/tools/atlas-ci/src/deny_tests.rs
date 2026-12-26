use std::path::Path;

use crate::deny::{command, find_tool, main_checkout, skip_without_tool, DENY_STEP, MISSING};
use crate::plan::{decide, Action, Decision, Mode, Scope};
use crate::select::Selection;
use crate::steps::STEPS;
use crate::test_support::Fixture;
use crate::tier::Tier;

fn tool_rel() -> &'static str {
    if cfg!(windows) {
        ".tools/cargo-deny/cargo-deny.exe"
    } else {
        ".tools/cargo-deny/cargo-deny"
    }
}

#[test]
fn the_deny_step_belongs_to_t2_and_runs_the_offline_checks_only() {
    let step = STEPS.iter().find(|s| s.name == DENY_STEP).unwrap();
    assert!(matches!(step.action, Action::Custom(_)));
    let selection = Selection::Full(vec!["x".into()]);
    assert_eq!(
        decide(step, Tier::T2, &selection, Mode::Normal),
        Decision::Run(Scope::Full)
    );
    let partial = Selection::Packages(std::collections::BTreeMap::new());
    assert!(matches!(
        decide(step, Tier::T1, &partial, Mode::Normal),
        Decision::Skip(_)
    ));
    let cmd = command(Path::new("deny.exe"));
    assert_eq!(cmd.program, "deny.exe");
    assert_eq!(
        cmd.args,
        [
            "--offline",
            "--locked",
            "--log-level",
            "error",
            "check",
            "--hide-inclusion-graph",
            "licenses",
            "bans",
            "sources"
        ]
    );
}

#[test]
fn without_the_tool_the_deny_step_is_skipped_and_says_how_to_install_it() {
    let step = STEPS.iter().find(|s| s.name == DENY_STEP).unwrap();
    let other = STEPS.iter().find(|s| s.name == "format").unwrap();
    let mut plan = vec![
        (step, Decision::Run(Scope::Full)),
        (other, Decision::Run(Scope::Full)),
    ];
    skip_without_tool(&mut plan, true);
    assert_eq!(plan[0].1, Decision::Run(Scope::Full), "found: it runs");
    skip_without_tool(&mut plan, false);
    assert_eq!(plan[0].1, Decision::Skip(MISSING.to_string()));
    assert!(MISSING.contains("atlas-ci tools install"));
    assert_eq!(plan[1].1, Decision::Run(Scope::Full), "other steps stay");
    // a step already skipped (by its tier) keeps its own reason
    let mut below = vec![(step, Decision::Skip("belongs to tier t2".into()))];
    skip_without_tool(&mut below, false);
    assert_eq!(below[0].1, Decision::Skip("belongs to tier t2".into()));
}

#[test]
fn the_tool_is_found_in_the_checkout_or_in_the_main_checkout_of_a_worktree() {
    let main = Fixture::new().with(tool_rel(), "exe");
    let gitdir = main.root().join(".git").join("worktrees").join("slot-x");
    std::fs::create_dir_all(&gitdir).unwrap();
    let worktree = Fixture::new().with(".git", &format!("gitdir: {}\n", gitdir.display()));
    assert_eq!(
        main_checkout(worktree.root()),
        Some(main.root().to_path_buf())
    );
    assert_eq!(
        find_tool(worktree.root()),
        Some(main.root().join(tool_rel()))
    );
    assert_eq!(find_tool(main.root()), Some(main.root().join(tool_rel())));
    // a main checkout (a `.git` folder) has no other checkout to look in
    let plain = Fixture::new().with(".git/HEAD", "ref: refs/heads/main\n");
    assert_eq!(main_checkout(plain.root()), None);
    assert_eq!(find_tool(plain.root()), None);
    // a `.git` file that names something else is not a worktree
    let odd = Fixture::new().with(".git", "gitdir: /somewhere/else\n");
    assert_eq!(main_checkout(odd.root()), None);
}
