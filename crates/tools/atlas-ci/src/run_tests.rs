use std::io::Write;

use crate::plan::{Action, Rule, Step};
use crate::run::{
    left_out, list_lines, parse_args, run_steps, runs_from_default_target, select, summary,
    RunArgs, StepOutcome, Timing,
};
use crate::run_report::{Status, Units};
use crate::steps::STEPS;
use crate::tier::Tier;

const fn step(name: &'static str, check: &'static str) -> Step {
    Step {
        name,
        tier: Tier::T0,
        rule: Rule::Always,
        action: Action::Check(check),
    }
}

const STEP_TABLE: &[Step] = &[
    step("alpha one", "a"),
    step("alpha two", "b"),
    step("beta", "c"),
];

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_string).collect()
}

fn text(buffer: &[u8]) -> String {
    String::from_utf8(buffer.to_vec()).unwrap()
}

fn plain() -> RunArgs {
    parse_args(&[]).unwrap()
}

fn run_with(steps: &[&Step], fail_at: Option<&str>) -> (bool, Vec<String>, String, String) {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let result = run_steps(
        steps,
        false,
        &mut |_| Ok(()),
        &mut |step: &Step, out: &mut dyn Write| {
            seen.push(step.name.to_string());
            let _ = writeln!(out, "output of {}", step.name);
            if fail_at == Some(step.name) {
                StepOutcome::new(Units::default(), Err("failed: boom".to_string()))
            } else {
                StepOutcome::new(Units::default(), Ok(()))
            }
        },
        &mut out,
        &mut err,
    );
    (result.passed, seen, text(&out), text(&err))
}

#[test]
fn every_step_runs_in_order_and_the_run_passes() {
    let all = select(STEP_TABLE, None).unwrap();
    let (passed, seen, out, err) = run_with(&all, None);
    assert!(passed);
    assert_eq!(seen, ["alpha one", "alpha two", "beta"]);
    assert!(out.starts_with("== alpha one\noutput of alpha one\n== alpha two\n"));
    assert!(out.trim_end().ends_with("CI passed"));
    assert!(err.is_empty());
}

#[test]
fn the_first_failure_stops_the_run_and_is_never_called_passed() {
    let all = select(STEP_TABLE, None).unwrap();
    let (passed, seen, out, err) = run_with(&all, Some("alpha two"));
    assert!(!passed);
    assert_eq!(seen, ["alpha one", "alpha two"], "beta must not run");
    assert!(!out.contains("CI passed"));
    assert!(!out.contains("== beta"));
    assert!(out.contains("time per step"), "the table is still printed");
    assert!(err.contains("step 'alpha two' failed: failed: boom"));
    assert!(
        !err.contains("steps failed"),
        "one failure has no count line"
    );
}

#[test]
fn a_failure_in_the_last_step_still_fails() {
    let all = select(STEP_TABLE, None).unwrap();
    let (passed, _, out, _) = run_with(&all, Some("beta"));
    assert!(!passed);
    assert!(!out.contains("CI passed"));
}

#[test]
fn only_picks_an_exact_name_ignoring_case() {
    let one = select(STEP_TABLE, Some("ALPHA ONE")).unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].name, "alpha one");
}

#[test]
fn only_picks_a_unique_part_of_a_name() {
    let one = select(STEP_TABLE, Some("bet")).unwrap();
    assert_eq!(one[0].name, "beta");
}

#[test]
fn only_with_several_matches_or_none_is_an_error() {
    let many = select(STEP_TABLE, Some("alpha")).unwrap_err();
    assert!(many.contains("matches 2 steps"), "{many}");
    assert!(many.contains("alpha one, alpha two"));
    let none = select(STEP_TABLE, Some("gamma")).unwrap_err();
    assert!(none.contains("no step matches"));
}

#[test]
fn an_exact_name_wins_over_a_longer_name_that_contains_it() {
    let table = [step("tests", "a"), step("tests (f32)", "b")];
    assert_eq!(select(&table, Some("tests")).unwrap()[0].name, "tests");
}

#[test]
fn the_summary_lists_the_slowest_first_with_a_total() {
    let timings = [
        Timing {
            name: "fast".into(),
            seconds: 0.04,
        },
        Timing {
            name: "slow".into(),
            seconds: 12.34,
        },
        Timing {
            name: "mid".into(),
            seconds: 3.0,
        },
    ];
    assert_eq!(
        summary(&timings),
        [
            "== time per step (seconds)",
            "    12.3  slow",
            "     3.0  mid",
            "     0.0  fast",
            "    15.4  total",
        ]
    );
}

#[test]
fn arguments_parse() {
    assert_eq!(parse_args(&[]).unwrap(), plain());
    assert!(parse_args(&words("--list")).unwrap().list);
    assert_eq!(
        parse_args(&words("--only format")).unwrap().only.as_deref(),
        Some("format")
    );
    assert_eq!(
        parse_args(&words("--only=format")).unwrap().only.as_deref(),
        Some("format")
    );
    assert_eq!(
        parse_args(&words("--step format")).unwrap().only.as_deref(),
        Some("format")
    );
    assert_eq!(
        parse_args(&words("--step=format")).unwrap().only.as_deref(),
        Some("format")
    );
    assert!(parse_args(&words("--only")).is_err());
    assert!(parse_args(&words("--bogus")).is_err());
}

#[test]
fn timings_json_takes_a_path() {
    let parsed = parse_args(&words("--timings-json out.json")).unwrap();
    assert_eq!(parsed.timings_json.as_deref(), Some("out.json"));
    let parsed = parse_args(&words("--timings-json=a/b.json --list")).unwrap();
    assert_eq!(parsed.timings_json.as_deref(), Some("a/b.json"));
    assert!(parse_args(&words("--timings-json")).is_err());
}

#[test]
fn the_tier_defaults_to_nothing_so_the_run_can_choose_t2() {
    assert_eq!(plain().tier, None);
    assert_eq!(
        parse_args(&words("--tier t1")).unwrap().tier,
        Some(Tier::T1)
    );
    assert_eq!(
        parse_args(&words("--tier=T3")).unwrap().tier,
        Some(Tier::T3)
    );
    assert!(parse_args(&words("--tier t9")).is_err());
    assert!(parse_args(&words("--tier")).is_err());
}

#[test]
fn explain_audit_and_base_are_options() {
    let parsed = parse_args(&words("--explain --audit-selection --base HEAD~3")).unwrap();
    assert!(parsed.explain && parsed.audit);
    assert_eq!(parsed.base.as_deref(), Some("HEAD~3"));
    assert!(!plain().explain && !plain().audit);
}

#[test]
fn every_executed_step_leaves_a_record_with_its_status_and_units() {
    let all = select(STEP_TABLE, None).unwrap();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let result = run_steps(
        &all,
        false,
        &mut |_| Ok(()),
        &mut |step: &Step, _out: &mut dyn Write| {
            let units = Units {
                first_party: 2,
                third_party: 0,
                observed: true,
                crates: Vec::new(),
            };
            if step.name == "alpha two" {
                StepOutcome::new(units, Err("boom".to_string()))
            } else {
                StepOutcome::new(units, Ok(()))
            }
        },
        &mut out,
        &mut err,
    );
    assert!(!result.passed);
    let names: Vec<&str> = result.records.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["alpha one", "alpha two"]);
    assert_eq!(result.records[0].status, Status::Passed);
    assert_eq!(result.records[1].status, Status::Failed);
    assert_eq!(result.records[1].units.first_party, 2);
    assert_eq!(result.records[0].note, "");
    assert_eq!(
        result.records[1].note, "boom",
        "history keeps why it failed"
    );
}

#[test]
fn prepare_runs_before_each_step_and_its_failure_fails_the_step_without_running_it() {
    let all = select(STEP_TABLE, None).unwrap();
    let mut prepared = Vec::new();
    let mut ran = Vec::new();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let result = run_steps(
        &all,
        false,
        &mut |step: &Step| {
            prepared.push(step.name);
            if step.name == "alpha two" {
                Err("lock timed out".to_string())
            } else {
                Ok(())
            }
        },
        &mut |step: &Step, _out: &mut dyn Write| {
            ran.push(step.name);
            StepOutcome::new(Units::default(), Ok(()))
        },
        &mut out,
        &mut err,
    );
    assert!(!result.passed);
    assert_eq!(prepared, ["alpha one", "alpha two"]);
    assert_eq!(
        ran,
        ["alpha one"],
        "a step whose preparation failed does not run"
    );
    assert!(text(&err).contains("lock timed out"));
}

#[test]
fn the_real_table_has_unique_names_and_a_cheap_start() {
    let mut names: Vec<&str> = STEPS.iter().map(|s| s.name).collect();
    assert_eq!(names.first(), Some(&"environment"));
    names.sort_unstable();
    let before = names.len();
    names.dedup();
    assert_eq!(before, names.len(), "step names must be unique");
}

#[test]
fn the_real_table_is_ordered_by_tier_so_t0_runs_before_the_lock_is_taken() {
    // A lint leg of a higher tier runs with the T1 lints, before the first test build (WF-16).
    let tiers: Vec<Tier> = STEPS
        .iter()
        .map(|s| {
            if crate::steps::is_lint(s) {
                Tier::T1
            } else {
                s.tier
            }
        })
        .collect();
    let mut sorted = tiers.clone();
    sorted.sort();
    assert_eq!(
        tiers, sorted,
        "steps must be listed from the lowest tier up"
    );
    assert!(STEPS
        .iter()
        .filter(|s| s.tier == Tier::T0)
        .all(|s| !s.needs_lock()));
    // Every step above T0 compiles, so it takes the lock, except the Python script tests (WF-1):
    // they compile nothing, and a T1 that reaches only a script must not queue for the lock.
    assert!(STEPS
        .iter()
        .filter(|s| s.tier > Tier::T0)
        .all(|s| s.needs_lock() != matches!(s.rule, Rule::Scripts)));
}

#[test]
fn every_check_step_names_a_real_command() {
    for step in STEPS {
        if let Action::Check(name) = step.action {
            assert!(
                crate::commands::COMMANDS.iter().any(|c| c.name == name),
                "{name}"
            );
        }
    }
}

#[test]
fn list_shows_the_tier_and_the_rule_of_every_step() {
    let lines = list_lines();
    assert_eq!(lines.len(), STEPS.len());
    assert!(lines.contains(&"format  [t0, always]".to_string()));
    assert!(lines.contains(&"clippy (f64)  [t1, affected packages]".to_string()));
    assert!(lines
        .iter()
        .any(|l| l.contains("[t1, when atlas-math affected]")));
}

#[test]
fn only_the_default_target_folder_is_a_problem() {
    use std::path::Path;
    let root = Path::new("/repo");
    assert!(runs_from_default_target(
        Path::new("/repo/target/debug/atlas-ci"),
        root
    ));
    assert!(runs_from_default_target(
        Path::new("/repo/target/release/atlas-ci"),
        root
    ));
    assert!(!runs_from_default_target(
        Path::new("/repo/target/ci-tool/debug/atlas-ci"),
        root
    ));
    assert!(!runs_from_default_target(
        Path::new("/elsewhere/atlas-ci"),
        root
    ));
}

#[test]
fn mutants_and_skip_are_options() {
    let parsed = parse_args(&words("--mutants --skip format --skip=tests")).unwrap();
    assert!(parsed.mutants);
    assert_eq!(parsed.skip, ["format", "tests"]);
    assert!(!plain().mutants && plain().skip.is_empty());
    assert!(parse_args(&words("--skip")).is_err());
}

#[test]
fn the_mutation_step_belongs_to_t3_and_mutants_pulls_it_into_a_lower_tier() {
    use crate::plan::{decide, Decision, Mode, Scope};
    use crate::run::opt_in;
    use crate::select::Selection;
    use crate::steps::MUTANTS_STEP;
    let step = STEPS.iter().find(|s| s.name == MUTANTS_STEP).unwrap();
    assert_eq!(step.tier, Tier::T3);
    let selection = Selection::Full(vec!["x".into()]);
    let t3 = decide(step, Tier::T3, &selection, Mode::Normal);
    assert_eq!(t3, Decision::Run(Scope::Full));
    let t2 = decide(step, Tier::T2, &selection, Mode::Normal);
    assert!(
        matches!(t2, Decision::Skip(_)),
        "a plain T2 run no longer mutates"
    );
    let mut at_t1 = vec![
        (step, decide(step, Tier::T1, &selection, Mode::Normal)),
        (&STEPS[0], Decision::Skip("belongs to tier t9".into())),
    ];
    assert!(matches!(at_t1[0].1, Decision::Skip(_)));
    opt_in(&mut at_t1, MUTANTS_STEP);
    assert_eq!(at_t1[0].1, Decision::Run(Scope::Full));
    assert!(
        matches!(at_t1[1].1, Decision::Skip(_)),
        "other steps are not pulled in"
    );
    // a step that was skipped for another reason stays skipped
    let mut other = vec![(step, Decision::Skip("no package is affected".into()))];
    opt_in(&mut other, MUTANTS_STEP);
    assert!(matches!(other[0].1, Decision::Skip(_)));
}

#[test]
fn keep_going_runs_every_step_and_lists_each_failure() {
    let all = select(STEP_TABLE, None).unwrap();
    let mut seen = Vec::new();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let result = run_steps(
        &all,
        true,
        &mut |_| Ok(()),
        &mut |step: &Step, _out: &mut dyn Write| {
            seen.push(step.name);
            if step.name == "alpha two" {
                StepOutcome::new(Units::default(), Ok(()))
            } else {
                StepOutcome::new(Units::default(), Err(format!("{} broke", step.name)))
            }
        },
        &mut out,
        &mut err,
    );
    assert!(!result.passed);
    assert_eq!(seen, ["alpha one", "alpha two", "beta"], "every step ran");
    let statuses: Vec<Status> = result.records.iter().map(|r| r.status).collect();
    assert_eq!(statuses, [Status::Failed, Status::Passed, Status::Failed]);
    let err = text(&err);
    assert!(
        err.contains("step 'alpha one' failed: alpha one broke"),
        "{err}"
    );
    assert!(err.contains("step 'beta' failed: beta broke"), "{err}");
    assert!(err.contains("2 steps failed"), "{err}");
    assert!(!text(&out).contains("CI passed"));
    assert!(parse_args(&words("--keep-going")).unwrap().keep_going);
    assert!(!plain().keep_going);
}

#[test]
fn a_retried_test_is_kept_in_the_record_of_its_failed_step() {
    use crate::quarantine::Class;
    use crate::retry::Retried;
    let all = select(STEP_TABLE, Some("beta")).unwrap();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let unstable = Retried {
        test: "a::flaky".into(),
        class: Class::Unstable,
    };
    let result = run_steps(
        &all,
        false,
        &mut |_| Ok(()),
        &mut |_: &Step, _out: &mut dyn Write| StepOutcome {
            units: Units::default(),
            result: Err("failed: tests (1 unstable on a rerun)".into()),
            retried: vec![unstable.clone()],
            failed_tests: vec!["x::a::flaky".into(), "y::b".into()],
        },
        &mut out,
        &mut err,
    );
    assert!(!result.passed, "an unstable test still fails the run");
    assert_eq!(result.records[0].status, Status::Failed);
    assert_eq!(result.records[0].retried, [unstable]);
    assert!(text(&out).contains("retried: a::flaky unstable"));
    // Every failed test of every program closes the run, after the timing table.
    let err = text(&err);
    let end = "failed test: x::a::flaky (unstable)\nfailed test: y::b\n";
    assert!(err.ends_with(end), "{err}");
}

#[test]
fn only_and_skip_make_a_partial_run_that_records_what_it_left_out() {
    assert!(!plain().partial());
    assert!(parse_args(&words("--only format")).unwrap().partial());
    assert!(parse_args(&words("--skip format")).unwrap().partial());
    assert!(!parse_args(&words("--keep-going --mutants"))
        .unwrap()
        .partial());
    let chosen = select(STEP_TABLE, Some("beta")).unwrap();
    let records = left_out(STEP_TABLE, &chosen);
    let names: Vec<&str> = records.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["alpha one", "alpha two"]);
    assert!(records.iter().all(|r| r.status == Status::Skipped));
    assert!(
        records[0].note.contains("--only or --skip"),
        "{}",
        records[0].note
    );
    let all = select(STEP_TABLE, None).unwrap();
    assert!(left_out(STEP_TABLE, &all).is_empty());
}

#[test]
fn the_doc_step_belongs_to_t3_documents_the_libraries_and_denies_warnings() {
    use crate::plan::{decide, Decision, Mode, Plan, Scope};
    use crate::select::Selection;
    use crate::steps::DOC_STEP;
    let step = STEPS.iter().find(|s| s.name == DOC_STEP).unwrap();
    let full = Selection::Full(vec!["x".into()]);
    assert_eq!(
        decide(step, Tier::T3, &full, Mode::Normal),
        Decision::Run(Scope::Full)
    );
    assert!(matches!(
        decide(step, Tier::T2, &full, Mode::Normal),
        Decision::Skip(_)
    ));
    let Action::Build(commands) = step.action else {
        panic!("the doc step runs cargo");
    };
    let plan = Plan {
        tier: Tier::T3,
        scope: Scope::Full,
        target_dir: "target".into(),
        base: None,
        windows: false,
        hosted_ci: false,
        features: Vec::new(),
        first: Vec::new(),
    };
    let cmds = commands(&plan);
    assert_eq!(cmds.len(), 1);
    assert_eq!(
        cmds[0].args,
        ["doc", "--locked", "--no-deps", "--lib", "--workspace"]
    );
    assert_eq!(
        cmds[0].env,
        [("RUSTDOCFLAGS".to_string(), "-D warnings".to_string())]
    );
}

#[test]
fn a_tree_changed_during_the_run_gives_no_verdict() {
    use crate::run::{settle, Tested};
    let start = Tested {
        commit: "abc1234".into(),
        dirty: false,
        tree: "t1".into(),
    };
    // unchanged: the start is what the run tested
    let (same, changed) = settle(start.clone(), &start);
    assert!(!changed);
    assert_eq!(same, start);
    // an edit staged during the run (audit F-002): the end tree is not what the run compiled
    let staged = Tested {
        tree: "t2".into(),
        ..start.clone()
    };
    let (kept, changed) = settle(start.clone(), &staged);
    assert!(changed);
    assert!(kept.dirty, "a changed tree answers for no commit");
    assert!(kept.tree.is_empty());
    assert_eq!(kept.commit, "abc1234", "the commit the run started from");
    // a commit made during the run
    let committed = Tested {
        commit: "def5678".into(),
        ..start.clone()
    };
    let (kept, changed) = settle(start.clone(), &committed);
    assert!(changed && kept.dirty && kept.tree.is_empty());
    assert_eq!(kept.commit, "abc1234");
    // a tree that became dirty or clean during the run
    let dirty_end = Tested {
        dirty: true,
        tree: String::new(),
        ..start.clone()
    };
    assert!(settle(start.clone(), &dirty_end).1);
    assert!(settle(dirty_end, &start).1);
}

#[test]
fn the_tested_tree_comes_from_one_status_listing() {
    use crate::run::index_holds_everything;
    assert!(index_holds_everything(""));
    assert!(index_holds_everything(
        "M  staged.rs\nA  added.rs\nD  gone.rs\n"
    ));
    assert!(!index_holds_everything(" M unstaged.rs\n"));
    assert!(!index_holds_everything("MM both.rs\n"));
    assert!(!index_holds_everything("?? new.rs\n"));
}

/// The worker brief leaves the generated views unstaged on a branch, and the merge writes them
/// again: a T1 or a handoff over them still answers for its commit.
#[test]
fn the_unstaged_views_of_a_branch_do_not_dirty_its_run() {
    use crate::run::{without_views, BRANCH_VIEWS};
    let views = " M docs/index/ids.tsv\n M docs/PROGRESS.md\n";
    assert_eq!(without_views(views), "");
    let edited = format!("{views} M docs/modules/x.md\nM  docs/plans/backlog.md\n");
    assert_eq!(
        without_views(&edited),
        " M docs/modules/x.md\nM  docs/plans/backlog.md\n",
        "a staged view is a change of the branch"
    );
    let script = "import sys; sys.path.insert(0, 'scripts'); import gitsetup; \
                  print(*gitsetup.BRANCH_UNSTAGED)";
    let listed = crate::quiet::command(crate::steps::PYTHON)
        .args(["-I", "-c", script])
        .current_dir(crate::test_support::real_repo().root())
        .output()
        .unwrap();
    let listed = String::from_utf8_lossy(&listed.stdout).into_owned();
    assert_eq!(
        listed.split_whitespace().collect::<Vec<_>>(),
        BRANCH_VIEWS,
        "the list of scripts/gitsetup.py"
    );
}
