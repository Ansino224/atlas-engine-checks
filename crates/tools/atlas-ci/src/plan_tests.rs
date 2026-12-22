use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::exec::Cmd;
use crate::plan::{decide, Action, Decision, Mode, Plan, Scope, Step};
use crate::select::Selection;
use crate::steps::STEPS;
use crate::tier::Tier;

pub(crate) fn named(name: &str) -> &'static Step {
    STEPS
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no step {name}"))
}

fn packages(names: &[&str]) -> Selection {
    Selection::Packages(
        names
            .iter()
            .map(|n| ((*n).to_string(), "test".to_string()))
            .collect::<BTreeMap<_, _>>(),
    )
}

fn full() -> Selection {
    Selection::Full(vec!["test".to_string()])
}

pub(crate) fn runs(tier: Tier, selection: &Selection, mode: Mode) -> Vec<&'static str> {
    STEPS
        .iter()
        .filter(|s| matches!(decide(s, tier, selection, mode), Decision::Run(_)))
        .map(|s| s.name)
        .collect()
}

fn commands(step: &str, scope: Scope) -> Vec<Cmd> {
    let plan = Plan {
        tier: Tier::T1,
        scope,
        target_dir: PathBuf::from("/t"),
        base: None,
        windows: false,
        hosted_ci: false,
        features: Vec::new(),
        first: Vec::new(),
    };
    match named(step).action {
        Action::Build(f) => f(&plan),
        _ => panic!("{step} does not build commands"),
    }
}

#[test]
fn t0_runs_only_the_checks_that_need_no_build_and_no_lock() {
    let names = runs(Tier::T0, &full(), Mode::Normal);
    assert!(names.contains(&"format"));
    assert!(names.contains(&"documentation links"));
    assert!(names.contains(&"extra inputs"));
    assert!(!names.contains(&"clippy (f64)"));
    assert!(names.iter().all(|n| !named(n).needs_lock()));
}

#[test]
fn t2_is_everything_the_ci_did_before_tiers_and_no_more() {
    let names = runs(Tier::T2, &packages(&[]), Mode::Normal);
    for expected in [
        "documentation links",
        "format",
        "error registry",
        "settings reference",
        "clippy (f64)",
        "clippy (f32)",
        "tests (f64)",
        "tests (f32)",
        "feature runs (profiling, controllers)",
        "render tests on the software adapter",
        "tier determinism (native CPU)",
        "headless determinism (1, 2, 4, 8 threads)",
        crate::steps::GATE_A_STEP,
        "shader check (atlas shader check)",
        "windowed examples (GPU validation clean)",
    ] {
        assert!(names.contains(&expected), "T2 must run {expected}");
    }
    // the cross checks are the one exception: nothing affected, nothing to cross-compile (G9)
    let all = runs(Tier::T2, &full(), Mode::Normal);
    for cross in [
        "cross-compilation i686-pc-windows-msvc",
        "cross-compilation aarch64-pc-windows-msvc",
    ] {
        assert!(!names.contains(&cross), "{cross} with nothing affected");
        assert!(all.contains(&cross), "{cross} in a full T2");
    }
    assert!(!names.contains(&"feature runs, one at a time"));
    assert!(!names.iter().any(|n| n.starts_with("nightly")));
    // the selection never narrows T2, even when it names nothing
    assert_eq!(
        decide(named("tests (f64)"), Tier::T2, &packages(&[]), Mode::Normal),
        Decision::Run(Scope::Full)
    );
}

#[test]
fn t3_adds_the_slow_legs() {
    let names = runs(Tier::T3, &full(), Mode::Normal);
    assert!(names.contains(&"feature runs, one at a time"));
    assert!(names.contains(&"headless determinism (release, fat LTO)"));
    assert!(names.iter().any(|n| n.starts_with("nightly gates")));
    assert!(names.len() > runs(Tier::T2, &full(), Mode::Normal).len());
}

#[test]
fn t1_for_a_leaf_runs_its_own_clippy_and_tests_and_nothing_tied_elsewhere() {
    let selection = packages(&["example-boids-10k"]);
    let clippy = decide(named("clippy (f64)"), Tier::T1, &selection, Mode::Normal);
    assert_eq!(
        clippy,
        Decision::Run(Scope::Packages(vec!["example-boids-10k".to_string()]))
    );
    let names = runs(Tier::T1, &selection, Mode::Normal);
    assert!(names.contains(&"tests (f64)"));
    for tied in [
        "clippy (f32)",
        "tests (f32)",
        "tier determinism (native CPU)",
        "error registry",
        "render tests on the software adapter",
        "feature runs (profiling, controllers)",
    ] {
        assert!(!names.contains(&tied), "{tied} is tied to other packages");
    }
    for later in [
        "headless determinism (1, 2, 4, 8 threads)",
        "windowed examples (GPU validation clean)",
        "cross-compilation i686-pc-windows-msvc",
    ] {
        assert!(!names.contains(&later), "{later} belongs to T2");
    }
}

#[test]
fn t1_for_the_base_crate_runs_the_tied_math_steps() {
    let selection = packages(&["atlas-math", "atlas-sim", "atlas-explain"]);
    let names = runs(Tier::T1, &selection, Mode::Normal);
    for tied in [
        "clippy (f32)",
        "tests (f32)",
        "tier determinism (native CPU)",
        "error registry",
        "settings reference",
        "feature runs (profiling, controllers)",
    ] {
        assert!(names.contains(&tied), "{tied}");
    }
    assert!(!names.contains(&"render tests on the software adapter"));
}

#[test]
fn t1_with_nothing_affected_runs_no_cargo_step_and_says_why() {
    let decision = decide(
        named("clippy (f64)"),
        Tier::T1,
        &packages(&[]),
        Mode::Normal,
    );
    assert_eq!(
        decision,
        Decision::Skip("no package is affected".to_string())
    );
    let names = runs(Tier::T1, &packages(&[]), Mode::Normal);
    assert!(names.iter().all(|n| !named(n).needs_lock()), "{names:?}");
}

#[test]
fn a_full_selection_makes_t1_run_everything_of_t1_over_the_workspace() {
    let names = runs(Tier::T1, &full(), Mode::Normal);
    assert!(names.contains(&"clippy (f32)") && names.contains(&"error registry"));
    assert_eq!(
        decide(named("tests (f64)"), Tier::T1, &full(), Mode::Normal),
        Decision::Run(Scope::Full)
    );
}

#[test]
fn the_audit_runs_what_the_selection_left_out_and_nothing_twice() {
    let selection = packages(&["example-boids-10k"]);
    let first = runs(Tier::T3, &selection, Mode::Selected);
    assert!(first.contains(&"headless determinism (release, fat LTO)"));
    assert!(
        !first.contains(&"clippy (f32)"),
        "the selection applies in the first pass"
    );
    let second = runs(Tier::T3, &selection, Mode::Rest);
    assert!(second.contains(&"clippy (f32)"), "left out, so audited");
    assert!(second.contains(&"error registry"));
    assert!(!second.contains(&"format"), "T0 is not repeated");
    assert!(!second.contains(&"windowed examples (GPU validation clean)"));
    assert_eq!(
        decide(named("tests (f64)"), Tier::T3, &selection, Mode::Rest),
        Decision::Run(Scope::Complement(vec!["example-boids-10k".to_string()]))
    );
    // a tied step that ran in the first pass is not repeated
    let math = packages(&["atlas-math"]);
    assert!(!runs(Tier::T3, &math, Mode::Rest).contains(&"tests (f32)"));
    // a full selection leaves nothing to audit
    assert!(runs(Tier::T3, &full(), Mode::Rest).is_empty());
}

#[test]
fn the_audit_respects_the_tier() {
    let selection = packages(&["atlas-core"]);
    let second = runs(Tier::T1, &selection, Mode::Rest);
    assert!(!second.contains(&"windowed examples (GPU validation clean)"));
    assert!(second.contains(&"tests (f64)"));
}

#[test]
fn package_arguments_follow_the_scope() {
    assert_eq!(Scope::Full.package_args(), ["--workspace"]);
    assert_eq!(
        Scope::Packages(vec!["a".into(), "b".into()]).package_args(),
        ["-p", "a", "-p", "b"]
    );
    assert_eq!(
        Scope::Complement(vec!["a".into()]).package_args(),
        ["--workspace", "--exclude", "a"]
    );
}

#[test]
fn clippy_and_tests_get_the_scope_and_keep_their_flags() {
    let scope = Scope::Packages(vec!["atlas-core".into()]);
    let clippy = &commands("clippy (f64)", scope.clone())[0];
    assert_eq!(
        clippy.args,
        [
            "clippy",
            "--locked",
            "-p",
            "atlas-core",
            "--all-targets",
            "--",
            "-D",
            "warnings"
        ]
    );
    let tests = &commands("tests (f64)", scope)[0];
    assert_eq!(
        tests.args,
        ["test", "--locked", "--no-fail-fast", "-p", "atlas-core"]
    );
    let whole = &commands("tests (f64)", Scope::Full)[0];
    assert_eq!(
        whole.args,
        ["test", "--locked", "--no-fail-fast", "--workspace"]
    );
}

#[test]
fn the_f32_steps_build_the_maths_and_physics_crates_in_f32() {
    let all = [
        "atlas-math",
        "atlas-spatial",
        "atlas-collision",
        "atlas-anim",
        "atlas-physics",
    ];
    let features = "atlas-math/precision-f32,atlas-physics/rapier-f32";
    let tests = &commands("tests (f32)", Scope::Full)[0];
    let mut want = vec!["test", "--locked", "--no-fail-fast"];
    for p in all {
        want.extend(["-p", p]);
    }
    want.extend(["--no-default-features", "--features", features]);
    assert_eq!(tests.args, want);
    let clippy = &commands("clippy (f32)", Scope::Full)[0];
    assert!(clippy.args.windows(2).any(|w| w == ["-p", "atlas-physics"]));
    assert!(clippy
        .args
        .windows(2)
        .any(|w| w == ["--features", features]));
    assert!(clippy
        .args
        .ends_with(&strs(&["--all-targets", "--", "-D", "warnings"])));
    // a change to the collision crate alone builds what it reaches, without Rapier's feature
    let one = Scope::Packages(vec!["atlas-collision".into(), "atlas-core".into()]);
    assert_eq!(
        commands("tests (f32)", one)[0].args,
        [
            "test",
            "--locked",
            "--no-fail-fast",
            "-p",
            "atlas-collision",
            "--no-default-features",
            "--features",
            "atlas-math/precision-f32"
        ]
    );
    for step in ["clippy (f32)", "tests (f32)"] {
        for p in all {
            assert!(
                matches!(
                    decide(named(step), Tier::T1, &packages(&[p]), Mode::Normal),
                    Decision::Run(_)
                ),
                "{step} runs when {p} is affected"
            );
        }
    }
}

#[test]
fn the_f32_steps_build_the_runtime_with_its_renderer_in_f32() {
    // L-runtime-53: the runtime's own leg keeps its default features (the renderer), so it is a
    // second command after the maths and physics one; it runs whenever the runtime is affected;
    // a check of the library, because its tests do not build in f32 yet (L-runtime-54)
    let runtime = packages(&["atlas-runtime"]);
    assert!(matches!(
        decide(named("tests (f32)"), Tier::T1, &runtime, Mode::Normal),
        Decision::Run(_)
    ));
    // clippy over the runtime's whole tree in f32 is not part of it
    assert!(matches!(
        decide(named("clippy (f32)"), Tier::T1, &runtime, Mode::Normal),
        Decision::Skip(_)
    ));
    let features = "atlas-math/precision-f32,atlas-physics/rapier-f32";
    let tests = commands("tests (f32)", Scope::Full);
    assert_eq!(tests.len(), 2);
    assert_eq!(
        tests[1].args,
        [
            "check",
            "--locked",
            "-p",
            "atlas-runtime",
            "--lib",
            "--features",
            features
        ]
    );
    assert_eq!(commands("clippy (f32)", Scope::Full).len(), 1);
    // a change the runtime reaches but none of the maths crates: the runtime leg alone
    let render = Scope::Packages(vec!["atlas-render".into(), "atlas-runtime".into()]);
    let only = commands("tests (f32)", render);
    assert_eq!(only.len(), 1);
    assert_eq!(only[0].args, tests[1].args);
    assert!(!only[0].args.contains(&"--no-default-features".to_string()));
    // a change outside the runtime: no runtime leg
    let one = Scope::Packages(vec!["atlas-collision".into()]);
    assert_eq!(commands("tests (f32)", one).len(), 1);
}

pub(crate) fn strs(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn the_feature_runs_are_two_invocations_for_the_packages_in_scope() {
    let both = |scope: Scope| -> Vec<Cmd> {
        [FEATURE_LINTS, "feature runs (profiling, controllers)"]
            .iter()
            .flat_map(|step| commands(step, scope.clone()))
            .collect()
    };
    let all = both(Scope::Full);
    assert_eq!(all.len(), 2, "one clippy and one test run");
    assert_eq!(
        all[0].args,
        [
            "clippy",
            "--locked",
            "-p",
            "atlas-profile",
            "-p",
            "atlas-sim",
            "-p",
            "atlas-platform",
            "--all-targets",
            "--features",
            "atlas-profile/enabled,atlas-sim/profile,atlas-platform/gamepad",
            "--",
            "-D",
            "warnings"
        ]
    );
    assert_eq!(all[1].args[0], "test");
    assert!(all[1]
        .args
        .iter()
        .any(|a| a.contains("atlas-platform/gamepad")));
    let only_sim = both(Scope::Packages(vec![
        "atlas-sim".into(),
        "atlas-core".into(),
    ]));
    assert!(only_sim[1]
        .args
        .iter()
        .any(|a| a.contains("atlas-sim/profile")));
    assert!(!only_sim[1].args.iter().any(|a| a.contains("gamepad")));
    assert!(!only_sim[1].args.iter().any(|a| a == "atlas-core"));
}

#[test]
fn t3_still_has_every_feature_alone() {
    let alone = commands("feature runs, one at a time", Scope::Full);
    assert_eq!(alone.len(), 6);
    let labels: Vec<&str> = alone.iter().map(|c| c.label.as_str()).collect();
    assert!(labels.iter().any(|l| l.contains("atlas-profile/enabled")));
    assert!(labels.iter().any(|l| l.contains("atlas-platform/gamepad")));
}

#[test]
fn the_tier_tests_are_one_invocation_in_their_own_target_folder_with_native_cpu() {
    let cmds = commands("tier determinism (native CPU)", Scope::Full);
    assert_eq!(cmds.len(), 1);
    assert_eq!(cmds[0].args.iter().filter(|a| *a == "--test").count(), 3);
    let native = PathBuf::from("/t").join("native");
    assert!(cmds[0]
        .args
        .windows(2)
        .any(|w| w[0] == "--target-dir" && w[1] == native.to_string_lossy()));
    assert_eq!(
        cmds[0].env,
        [("RUSTFLAGS".to_string(), "-C target-cpu=native".to_string())]
    );
}

#[test]
fn render_tests_choose_the_software_adapter_by_environment_only() {
    let cmds = commands("render tests on the software adapter", Scope::Full);
    assert_eq!(
        cmds[0].env,
        [("ATLAS_TEST_GPU".to_string(), "software".to_string())]
    );
}

#[test]
fn the_gate_a_step_builds_the_runner_and_the_studio_then_runs_the_chain_with_that_runner() {
    let cmds = commands(crate::steps::GATE_A_STEP, Scope::Full);
    assert_eq!(cmds.len(), 2);
    assert_eq!(cmds[0].program, "cargo");
    for want in ["atlas-cli", "atlas-studio", "ci-release"] {
        assert!(
            cmds[0].args.contains(&want.to_string()),
            "{:?}",
            cmds[0].args
        );
    }
    assert!(cmds[1].program.contains("ci-release") && cmds[1].program.contains("atlas-studio"));
    assert_eq!(cmds[1].args[..2], ["--gate-a", "--runner"]);
    assert!(cmds[1].args[2].contains("ci-release") && cmds[1].args[2].contains("atlas"));
    let t1 = runs(Tier::T1, &packages(&["atlas-studio"]), Mode::Normal);
    assert!(!t1.contains(&crate::steps::GATE_A_STEP), "a T2 step");
}

#[test]
fn determinism_and_window_steps_build_once_then_run_the_built_program() {
    let headless = commands("headless determinism (1, 2, 4, 8 threads)", Scope::Full);
    assert_eq!(headless.len(), 2);
    assert_eq!(headless[0].program, "cargo");
    assert!(headless[0]
        .args
        .windows(2)
        .any(|w| w == ["--profile", "ci-release"]));
    assert_ne!(
        headless[1].program, "cargo",
        "the built program runs directly"
    );
    assert!(headless[1].program.contains("ci-release"));
    assert!(headless[1].program.contains("example-headless-sim"));
    assert_eq!(headless[1].args, ["--agents", "5000", "--ticks", "200"]);

    let windows = crate::steps::windowed(&Plan {
        tier: Tier::T2,
        scope: Scope::Full,
        target_dir: PathBuf::from("/t"),
        base: None,
        windows: true,
        hosted_ci: false,
        features: Vec::new(),
        first: Vec::new(),
    });
    assert_eq!(windows.len(), 4, "one build, three runs");
    let build = &windows[0];
    assert!(build.args.contains(&"example-spinning-cube".to_string()));
    assert!(build.args.contains(&"example-boids-10k".to_string()));

    let fat = commands("headless determinism (release, fat LTO)", Scope::Full);
    assert!(fat[0].args.contains(&"--release".to_string()));
    assert!(fat[1].program.contains("release"));
    assert!(!fat[1].program.contains("ci-release"));
}

#[test]
fn cross_compilation_checks_the_whole_workspace_for_both_targets() {
    for (step, target) in [
        (
            "cross-compilation i686-pc-windows-msvc",
            "i686-pc-windows-msvc",
        ),
        (
            "cross-compilation aarch64-pc-windows-msvc",
            "aarch64-pc-windows-msvc",
        ),
    ] {
        let cmds = commands(step, Scope::Full);
        assert_eq!(
            cmds[0].args,
            ["check", "--locked", "--workspace", "--target", target]
        );
    }
}

#[test]
fn restrict_keeps_only_the_covered_tied_packages() {
    let tied = ["a", "b", "c"];
    assert_eq!(Scope::Full.restrict(&tied), ["a", "b", "c"]);
    assert_eq!(Scope::Packages(vec!["b".into()]).restrict(&tied), ["b"]);
    assert_eq!(
        Scope::Complement(vec!["b".into()]).restrict(&tied),
        ["a", "c"]
    );
}

const RUNTIME_LEGS: &str = "runtime without default features"; // fixed: the step name
pub(crate) const RUNTIME_LINTS: &str = "clippy (runtime without default features)"; // fixed: the step name
pub(crate) const FEATURE_LINTS: &str = "clippy (profiling, controllers)"; // fixed: the step name

#[test]
fn t1_runs_the_runtime_legs_when_the_runtime_is_affected() {
    let selection = packages(&["atlas-runtime", "atlas-scene"]);
    for step in [RUNTIME_LINTS, RUNTIME_LEGS] {
        assert_eq!(
            decide(named(step), Tier::T1, &selection, Mode::Normal),
            Decision::Run(Scope::Full)
        );
    }
    let names: Vec<String> = [RUNTIME_LINTS, RUNTIME_LEGS]
        .iter()
        .flat_map(|step| commands(step, Scope::Full))
        .map(|c| c.label)
        .collect();
    for leg in [
        "clippy (runtime, no default features)",
        "clippy (runtime, the native template's features)",
        "clippy (runtime, physics without scripts)",
        "tests (runtime, no default features)",
    ] {
        assert!(names.iter().any(|n| n == leg), "{leg} in {names:?}");
    }
    // covered by the tests step, which builds the runtime with the Studio's features (G6)
    assert!(!names.iter().any(|n| n.contains("debug overlay")));
    assert!(runs(Tier::T2, &full(), Mode::Normal).contains(&RUNTIME_LEGS));
}

#[test]
fn t1_skips_the_runtime_legs_otherwise() {
    let selection = packages(&["atlas-scene"]);
    assert!(matches!(
        decide(named(RUNTIME_LEGS), Tier::T1, &selection, Mode::Normal),
        Decision::Skip(_)
    ));
    assert!(!runs(Tier::T1, &packages(&[]), Mode::Normal).contains(&RUNTIME_LEGS));
    assert!(!runs(Tier::T0, &full(), Mode::Normal).contains(&RUNTIME_LEGS));
}

/// The benchmark gate logic is the `bench_logic` tests of `atlas-ci`'s library: `tests (f64)`
/// runs them in every pass where a step of their own was tied to `atlas-ci`, so they have no step
/// of their own (build-speed, 2026-11-29: that step's `-p atlas-ci` build cost up to 38 s of a T2).
#[test]
fn the_benchmark_gate_tests_run_inside_the_tests_step_without_a_step_of_their_own() {
    assert!(STEPS.iter().all(|s| !s.name.contains("benchmark gate")));
    let selections = [
        packages(&["atlas-ci"]),
        packages(&["atlas-ci", "atlas-core"]),
        full(),
    ];
    for tier in [Tier::T1, Tier::T2, Tier::T3] {
        for selection in &selections {
            let Decision::Run(scope) = decide(named("tests (f64)"), tier, selection, Mode::Normal)
            else {
                panic!("tests (f64) must run at {tier} when atlas-ci is affected");
            };
            assert_eq!(scope.restrict(&["atlas-ci"]), ["atlas-ci"], "at {tier}");
            let command = &commands("tests (f64)", scope)[0];
            assert!(
                !command.args.iter().any(|a| a == "--" || a == "--skip"),
                "no test of the library is filtered out"
            );
        }
    }
}

/// The cleanup audit of 2026-11-30 found a stale docs index, a stray root file and leftover
/// worktree folders that no step caught: T0 now runs those checks (C5).
#[test]
fn t0_runs_the_docs_index_the_root_files_and_the_worktree_script_tests() {
    let names = runs(Tier::T0, &packages(&[]), Mode::Normal);
    for step in [
        "docs index and progress",
        "root files",
        "worktree script tests",
    ] {
        assert!(names.contains(&step), "{step} runs at T0");
        assert!(!named(step).needs_lock(), "{step} takes no lock");
    }
    let python = if cfg!(windows) { "python" } else { "python3" };
    let index = &commands("docs index and progress", Scope::Full)[0];
    assert_eq!(index.program, python);
    assert_eq!(index.args, ["-I", "scripts/views.py", "check"]);
    let scripts = &commands("worktree script tests", Scope::Full)[0];
    assert_eq!(scripts.program, python);
    assert_eq!(scripts.args, ["-I", "scripts/test_worktrees_prune.py"]);
    assert!(matches!(
        named("root files").action,
        Action::Check("root-files")
    ));
}

/// A build flag that changes float results would break replays across machines (PN-1): T0
/// refuses it before anything builds.
#[test]
fn t0_runs_the_determinism_flags_check() {
    let names = runs(Tier::T0, &packages(&[]), Mode::Normal);
    assert!(names.contains(&"determinism flags"));
    assert!(matches!(
        named("determinism flags").action,
        Action::Check("determinism-flags")
    ));
}

pub(crate) const TEST_BUILD: &str = "test build (f64)"; // fixed: the step name

/// The test build of `tests (f64)` is a step of its own (registry-step, 2026-12-01): when the
/// registry steps built it, a T2 that recompiled 27 crates booked 104 s of `tests (f64)`'s
/// compile under `error registry`, which read as a regression of that step. The build step has
/// the rule and the flags of the tests step plus `--no-run`, so cargo builds each unit once and
/// `tests (f64)` and the registry steps find it built.
#[test]
fn the_test_build_is_its_own_step_with_the_scope_and_flags_of_the_tests_step() {
    let selections = [
        packages(&["atlas-explain", "atlas-ui"]),
        packages(&["example-boids-10k"]),
        packages(&[]),
        full(),
    ];
    for tier in [Tier::T0, Tier::T1, Tier::T2, Tier::T3] {
        for mode in [Mode::Normal, Mode::Selected, Mode::Rest] {
            for selection in &selections {
                let build = decide(named(TEST_BUILD), tier, selection, mode);
                let tests = decide(named("tests (f64)"), tier, selection, mode);
                assert_eq!(build, tests, "at {tier} {mode:?}");
            }
        }
    }
    for scope in [
        Scope::Full,
        Scope::Packages(vec!["atlas-explain".into(), "atlas-ui".into()]),
    ] {
        let build = commands(TEST_BUILD, scope.clone());
        let tests = commands("tests (f64)", scope.clone());
        assert_eq!(build.len(), 1);
        let mut expected = tests[0].args.clone();
        // It changes what runs after a failure, not what is built.
        expected.retain(|a| a != "--no-fail-fast");
        expected.push("--no-run".to_string());
        assert_eq!(build[0].args, expected);
        assert_eq!(build[0].env, tests[0].env);
        assert_eq!(build[0].args, crate::registry::explain_build(&scope).args);
    }
}

/// Clippy first (it fails in seconds), then the test build, then the registry checks that start
/// the program it built, then the tests that reuse it.
#[test]
fn the_registry_steps_follow_the_test_build_and_precede_the_tests() {
    let at = |name: &str| {
        STEPS
            .iter()
            .position(|s| s.name == name)
            .unwrap_or_else(|| panic!("no step {name}"))
    };
    assert!(at("clippy (f64)") < at(TEST_BUILD));
    assert!(at(TEST_BUILD) < at("error registry"));
    assert!(at("error registry") < at("settings reference"));
    assert!(at("settings reference") < at("tests (f64)"));
}

#[test]
fn the_script_step_runs_the_changed_scripts_at_t1_and_every_script_above() {
    let step = named(crate::script_tests::SCRIPT_TESTS_STEP);
    let changed_only = Decision::Run(Scope::Packages(Vec::new()));
    assert_eq!(
        decide(step, Tier::T1, &packages(&[]), Mode::Normal),
        changed_only,
        "no package affected: the step still looks at the changed scripts"
    );
    assert_eq!(
        decide(step, Tier::T1, &packages(&["atlas-sim"]), Mode::Normal),
        changed_only
    );
    for (tier, selection) in [
        (Tier::T1, packages(&["atlas-ci"])),
        (Tier::T1, full()),
        (Tier::T2, packages(&[])),
    ] {
        assert_eq!(
            decide(step, tier, &selection, Mode::Normal),
            Decision::Run(Scope::Full),
            "{tier}"
        );
    }
    assert!(matches!(
        decide(step, Tier::T1, &packages(&[]), Mode::Rest),
        Decision::Skip(_)
    ));
}

/// The packages whose own change runs the nested builds at T1 (the native template is a file of
/// `atlas-project`).
const NATIVE_CRATES: [&str; 2] = ["atlas-cli", "atlas-project"];

/// The selection of a change that touches `changed`; `dependents` join through the graph.
pub(crate) fn changed(changed: &[&str], dependents: &[&str]) -> Selection {
    let why = |names: &[&str], reason: &str| -> Vec<(String, String)> {
        names
            .iter()
            .map(|n| ((*n).to_string(), reason.to_string()))
            .collect()
    };
    let mut set: BTreeMap<String, String> = why(dependents, "depends on atlas-core")
        .into_iter()
        .collect();
    set.extend(why(changed, "changed (src/lib.rs)"));
    Selection::Packages(set)
}

/// WF-15: the two tests of `atlas-cli` that run a whole cargo build of a native project took 5 to
/// 96 percent of `tests (f64)` (2026-12-19). They are ignored tests of a step of their own.
#[test]
fn t2_always_runs_the_native_project_step() {
    let step = named(crate::steps::NATIVE_STEP);
    for selection in [packages(&[]), packages(&["atlas-text"]), full()] {
        for tier in [Tier::T2, Tier::T3] {
            assert_eq!(
                decide(step, tier, &selection, Mode::Normal),
                Decision::Run(Scope::Full),
                "{tier}"
            );
        }
    }
    let commands = commands(crate::steps::NATIVE_STEP, Scope::Full);
    assert_eq!(commands.len(), 1);
    assert_eq!(
        commands[0].args,
        [
            "test",
            "--locked",
            "--no-fail-fast",
            "--workspace",
            "--lib",
            "--",
            "--ignored",
            "native_tests::native_project_builds_and_moves_an_entity",
            "export_tests::export_of_a_native_project_says_compiler_needed_and_builds_its_binary",
        ],
        "the scope of the tests step, so nothing is compiled with other features"
    );
}

#[test]
fn t1_runs_it_only_when_the_cli_the_project_or_the_template_changed() {
    let step = named(crate::steps::NATIVE_STEP);
    for name in NATIVE_CRATES {
        let Decision::Run(scope) = decide(
            step,
            Tier::T1,
            &changed(&[name], &["atlas-studio"]),
            Mode::Normal,
        ) else {
            panic!("a change of {name} runs the nested builds");
        };
        assert_eq!(scope.restrict(&[name, "atlas-studio"]).len(), 2);
    }
    // A change below them reaches atlas-cli, and leaves the nested builds to the T2.
    let below = changed(&["atlas-scene"], &["atlas-cli", "atlas-project"]);
    let Decision::Skip(why) = decide(step, Tier::T1, &below, Mode::Normal) else {
        panic!("only reached, not changed");
    };
    assert!(
        why.contains("atlas-cli") && why.contains("not changed"),
        "{why}"
    );
    assert!(matches!(
        decide(step, Tier::T1, &packages(&[]), Mode::Normal),
        Decision::Skip(_)
    ));
    assert_eq!(
        decide(step, Tier::T1, &full(), Mode::Normal),
        Decision::Run(Scope::Full)
    );
    // The audit's second pass runs what the first left out.
    assert_eq!(
        decide(step, Tier::T3, &below, Mode::Rest),
        Decision::Run(Scope::Full)
    );
    assert!(matches!(
        decide(step, Tier::T3, &changed(&["atlas-cli"], &[]), Mode::Rest),
        Decision::Skip(_)
    ));
}

#[test]
fn the_plain_test_step_runs_no_nested_build() {
    let nested: Vec<&str> = STEPS
        .iter()
        .filter_map(|step| match step.action {
            Action::Build(_) => Some(step.name),
            _ => None,
        })
        .filter(|name| {
            commands(name, Scope::Full).iter().any(|c| {
                c.args
                    .iter()
                    .any(|a| a == "--ignored" || a == "--include-ignored")
            })
        })
        .collect();
    assert_eq!(nested, [crate::steps::NATIVE_STEP]);
    // Before the tests: a T2's other nested build (the Studio's Gate A test) finds it warm.
    let at = |name: &str| STEPS.iter().position(|s| s.name == name).unwrap();
    assert!(at(crate::steps::NATIVE_STEP) < at("tests (f64)"));
    assert!(at(TEST_BUILD) < at(crate::steps::NATIVE_STEP));
}

/// WF-16: a lint took 542 s of a T2 to show (2026-12-19), because two of the legs ran after the
/// tests. Every clippy command of a T2 is in a step before the first build of a test.
#[test]
fn every_clippy_leg_runs_before_the_first_test_build() {
    let first_build = STEPS.iter().position(|s| s.name == TEST_BUILD).unwrap();
    let mut legs = 0;
    for (at, step) in STEPS.iter().enumerate() {
        if step.tier > Tier::T2 || !matches!(step.action, Action::Build(_)) {
            continue;
        }
        let cmds = commands(step.name, Scope::Full);
        let lints = cmds
            .iter()
            .filter(|c| c.args.first().is_some_and(|a| a == "clippy"))
            .count();
        assert!(
            lints == 0 || lints == cmds.len(),
            "{} mixes lints and tests",
            step.name
        );
        legs += lints;
        assert_eq!(lints > 0, crate::steps::is_lint(step), "{}", step.name);
        if lints > 0 {
            assert!(at < first_build, "{} runs after the test build", step.name);
        } else if cmds
            .iter()
            .any(|c| c.args.first().is_some_and(|a| a == "test"))
        {
            assert!(at >= first_build, "{} builds tests early", step.name);
        }
    }
    assert_eq!(
        legs, 7,
        "f64, f32, window, features and three of the runtime"
    );
}

/// `--dry-check` (the train, before its T2): T0 and every clippy leg. `clippy (f64)` checks every
/// target of every package, so a `cargo check --all-targets` of its own would find nothing more.
#[test]
fn the_dry_check_is_t0_and_every_clippy_leg() {
    let names: Vec<&str> = STEPS
        .iter()
        .filter(|s| crate::steps::in_dry_check(s))
        .map(|s| s.name)
        .collect();
    for step in STEPS {
        let cheap = step.tier == Tier::T0 || step.name.starts_with("clippy (");
        assert_eq!(names.contains(&step.name), cheap, "{}", step.name);
    }
    let args = crate::run::parse_args(&strs(&["--tier", "t2", "--dry-check"])).unwrap();
    assert!(
        args.dry_check && args.partial(),
        "never the verdict of a T2"
    );
}
