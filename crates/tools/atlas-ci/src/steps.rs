//! The steps of the continuous-integration run, in order, with the tier that first runs each and
//! the rule that says how the affected-crate selection applies (see [`crate::plan`]). This table is
//! what `ci.ps1` used to be; `atlas-ci run --list` prints it.
//!
//! The order is: the T0 checks (no compilation, no machine lock), then the T1 steps (clippy and
//! tests of the affected packages, tied runs), then what only T2 runs (release determinism, the
//! windowed examples, cross-compilation), then what only T3 adds.

use std::io::Write;

use crate::console::say;
use crate::exec::{built_program, Cmd};
use crate::mutants_diff;
use crate::plan::{Action, Ctx, Plan, Rule, Scope, Step};
use crate::preflight;
use crate::registry;
use crate::release_size;
use crate::tier::Tier;

const fn check(name: &'static str, command: &'static str) -> Step {
    Step {
        name,
        tier: Tier::T0,
        rule: Rule::Always,
        action: Action::Check(command),
    }
}

/// The CPU-tier determinism tests run with the native target CPU, in their own target folder.
const NATIVE: (&str, &str) = ("RUSTFLAGS", "-C target-cpu=native");

/// The packages of the feature runs and the feature each one turns on.
const FEATURE_RUNS: [(&str, &str); 3] = [
    ("atlas-profile", "atlas-profile/enabled"),
    ("atlas-sim", "atlas-sim/profile"),
    ("atlas-platform", "atlas-platform/gamepad"),
];

/// The packages of [`FEATURE_RUNS`], whose change runs them.
const FEATURE_TIED: &[&str] = &["atlas-profile", "atlas-sim", "atlas-platform"]; // fixed: in its order

/// The profile for release builds in T2: optimised like release, without fat LTO and with the
/// default number of code-generation units, so the build takes a fraction of the time. T3 keeps
/// the shipped `release` profile.
pub const CI_PROFILE: &str = "ci-release"; // fixed: the name of the profile in the root Cargo.toml

/// The example programs the determinism and window steps run.
const HEADLESS: &str = "example-headless-sim"; // fixed: the example crate of the determinism run
const CUBE: &str = "example-spinning-cube"; // fixed: a windowed example
const BOIDS: &str = "example-boids-10k"; // fixed: a windowed example

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_string()).collect()
}

/// The Python interpreter of the script checks: Linux runners have only `python3`.
pub const PYTHON: &str = if cfg!(windows) { "python" } else { "python3" }; // fixed: the interpreter name per platform

/// The generated docs index is current, no id is defined twice and the progress views match
/// `docs/progress.toml` (the cleanup audit of 2026-11-30 found a stale index and a duplicate id).
fn docs_index(_plan: &Plan) -> Vec<Cmd> {
    vec![Cmd::new(
        "docs index and progress (python -I scripts/views.py check)",
        PYTHON,
        &["-I", "scripts/views.py", "check"],
    )]
}

/// The tests of `worktrees.py` (prune and clean), well under a second: a broken `clean` left five
/// stray worktree folders behind (cleanup audit, 2026-11-30).
fn worktree_script_tests(_plan: &Plan) -> Vec<Cmd> {
    vec![Cmd::new(
        "worktree script tests (scripts/test_worktrees_prune.py)",
        PYTHON,
        &["-I", "scripts/test_worktrees_prune.py"],
    )]
}

fn fmt(_plan: &Plan) -> Vec<Cmd> {
    vec![Cmd::cargo("format", &["fmt", "--all", "--", "--check"])]
}

fn clippy_f64(plan: &Plan) -> Vec<Cmd> {
    vec![Cmd::cargo("clippy (f64)", &["clippy", "--locked"])
        .with_args(&plan.scope.package_args())
        .with_args(&strings(&["--all-targets", "--", "-D", "warnings"]))]
}

/// The packages built in f32 by `clippy (f32)` and `tests (f32)`, each with the feature that
/// selects f32 for it (`precision-f32` of `atlas-math` reaches the crates that use `Real`; the
/// physics crate needs its f32 Rapier backend).
const F32_RUNS: [(&str, &str); 5] = [
    // fixed: the crates whose code or tests depend on the precision of `Real` (L-physics-06)
    ("atlas-math", "atlas-math/precision-f32"),
    ("atlas-spatial", "atlas-math/precision-f32"),
    ("atlas-collision", "atlas-math/precision-f32"),
    ("atlas-anim", "atlas-math/precision-f32"),
    ("atlas-physics", "atlas-physics/rapier-f32"),
];

/// The game runtime in f32 with its default features (renderer, physics, scripts, audio): every
/// crate a game pulls in must build in f32, and nothing else builds them so (L-runtime-53). Its
/// own command, because the `--no-default-features` of [`F32_RUNS`] would leave the renderer out.
/// Only in `tests (f32)`, and a `cargo check` of the runtime's library, which checks every crate
/// it reaches: the runtime's own tests do not build in f32 yet (L-runtime-54), and clippy over
/// that whole tree in f32 is not checked (its first run took 23 minutes with lock waits and
/// stopped on lints of other crates).
const F32_RUNTIME: (&str, &str) = (
    // fixed: the runtime and the features that select f32 for everything it reaches
    "atlas-runtime",
    "atlas-math/precision-f32,atlas-physics/rapier-f32",
);

/// The packages of [`F32_RUNS`], whose change runs `clippy (f32)`.
const F32_TIED: &[&str] = &[
    // fixed: the packages of `F32_RUNS`, in its order
    "atlas-math",
    "atlas-spatial",
    "atlas-collision",
    "atlas-anim",
    "atlas-physics",
];

/// The packages of [`F32_RUNS`] and [`F32_RUNTIME`], whose change runs `tests (f32)`.
const F32_TESTS_TIED: &[&str] = &[
    // fixed: the packages of `F32_RUNS`, in its order, then the runtime
    "atlas-math",
    "atlas-spatial",
    "atlas-collision",
    "atlas-anim",
    "atlas-physics",
    "atlas-runtime",
];

/// The f32 runtime leg's arguments (`-p atlas-runtime --lib --features ...`) when the runtime is
/// in the scope.
fn f32_runtime_args(plan: &Plan) -> Option<Vec<String>> {
    let (package, features) = F32_RUNTIME;
    (!plan.scope.restrict(&[package]).is_empty())
        .then(|| strings(&["-p", package, "--lib", "--features", features]))
}

/// The packages of the scope among [`F32_RUNS`] and the features that build them in f32, or
/// nothing when none is in the scope.
fn f32_args(plan: &Plan) -> Option<Vec<String>> {
    let names: Vec<&str> = F32_RUNS.iter().map(|(p, _)| *p).collect();
    let chosen = plan.scope.restrict(&names);
    if chosen.is_empty() {
        return None;
    }
    let mut args = Vec::new();
    let mut features: Vec<&str> = Vec::new();
    for (package, feature) in F32_RUNS {
        if chosen.contains(&package) {
            args.extend(strings(&["-p", package]));
            if !features.contains(&feature) {
                features.push(feature);
            }
        }
    }
    args.extend(strings(&[
        "--no-default-features",
        "--features",
        &features.join(","),
    ]));
    Some(args)
}

fn clippy_f32(plan: &Plan) -> Vec<Cmd> {
    f32_args(plan)
        .map(|args| {
            Cmd::cargo("clippy (f32)", &["clippy", "--locked"])
                .with_args(&args)
                .with_args(&strings(&["--all-targets", "--", "-D", "warnings"]))
        })
        .into_iter()
        .collect()
}

/// The build of `tests (f64)` alone (`--no-run`, same flags), so the registry steps and the tests
/// step reuse it and the report books its compile time under its own name (registry-step).
fn test_build_f64(plan: &Plan) -> Vec<Cmd> {
    let mut cmd = registry::explain_build(&plan.scope);
    cmd.label = "test build (f64)".to_string();
    vec![cmd.with_args(&workspace_features(plan))]
}

/// `--features` with those of [`Plan::features`] that belong to a package of the scope. A handoff
/// tests a crate without the dependants that turn its features on.
fn workspace_features(plan: &Plan) -> Vec<String> {
    let Scope::Packages(names) = &plan.scope else {
        return Vec::new();
    };
    let on: Vec<&str> = plan
        .features
        .iter()
        .filter(|f| {
            f.split_once('/')
                .is_some_and(|(package, _)| names.iter().any(|n| n == package))
        })
        .map(String::as_str)
        .collect();
    if on.is_empty() {
        return Vec::new();
    }
    strings(&["--features", &on.join(",")])
}

/// The step that tests the crates `--first` names. Like every test run of the table it passes
/// `--no-fail-fast`, so one red run shows the faults of every program.
pub const FIRST_STEP: &str = "tests (first)"; // fixed: the step name the docs cite

/// The library tests of the crates `run --first` names, which `atlas-ci train` gives the crates
/// two branches of its batch changed: they break together more than any other (2026-12-19, two
/// reds in `atlas-runtime` after 28 minutes). It reuses the test build of the workspace, with its
/// features; the watcher leaves the programs of the other packages alone.
fn first_tests(plan: &Plan) -> Vec<Cmd> {
    if plan.first.is_empty() {
        return Vec::new();
    }
    vec![
        Cmd::cargo(FIRST_STEP, &["test", "--locked", "--no-fail-fast"])
            .with_args(&Scope::Full.package_args())
            .with_args(&strings(&["--lib"]))
            .with_env(crate::watch::ONLY_VAR, &plan.first.join(",")),
    ]
}

fn tests_f64(plan: &Plan) -> Vec<Cmd> {
    vec![
        Cmd::cargo("tests (f64)", &["test", "--locked", "--no-fail-fast"])
            .with_args(&plan.scope.package_args())
            .with_args(&workspace_features(plan)),
    ]
}

/// The name of the step of the nested native builds.
pub const NATIVE_STEP: &str = "native project build"; // fixed: the step name the docs cite

/// The crates whose own change runs [`NATIVE_STEP`] at T1: the command line that builds a native
/// project and the project crate that writes its template.
const NATIVE_TIED: &[&str] = &["atlas-cli", "atlas-project"]; // fixed: where the two tests live and what they build

/// The shortest time limit of the nested builds: they print nothing while cargo compiles, 1 256 s
/// on a loaded machine.
const NATIVE_FLOOR_MINUTES: &str = "60"; // fixed: about three times the slowest seen

/// The two ignored tests of `atlas-cli` that run a whole cargo build of a native project (debug
/// run, release export). They were 5 to 96 percent of `tests (f64)` in every T1 whose change
/// reached the runtime (WF-15, 2026-12-19). The scope is the one of the tests step: `-p atlas-cli`
/// alone would compile the workspace again with other features. `atlas-cli` checks that both names
/// exist (`the_nested_builds_are_ignored_under_the_names_their_ci_step_asks_for`).
fn native_build(plan: &Plan) -> Vec<Cmd> {
    vec![Cmd::cargo(NATIVE_STEP, &["test", "--locked", "--no-fail-fast"])
        .with_args(&plan.scope.package_args())
        .with_args(&strings(&[
            "--lib",
            "--",
            "--ignored",
            "native_tests::native_project_builds_and_moves_an_entity",
            "export_tests::export_of_a_native_project_says_compiler_needed_and_builds_its_binary",
        ]))
        .with_env(crate::watch::FLOOR_VAR, NATIVE_FLOOR_MINUTES)]
}

fn tests_f32(plan: &Plan) -> Vec<Cmd> {
    let mut cmds: Vec<Cmd> = f32_args(plan)
        .map(|args| {
            Cmd::cargo("tests (f32)", &["test", "--locked", "--no-fail-fast"]).with_args(&args)
        })
        .into_iter()
        .collect();
    cmds.extend(
        f32_runtime_args(plan).map(|args| {
            Cmd::cargo("check (f32, runtime)", &["check", "--locked"]).with_args(&args)
        }),
    );
    cmds
}

/// Profiling and gamepad together: the packages of the scope that have a feature run (at T1 only
/// the affected ones) and their features, one clippy and one test invocation. T3 also runs each
/// feature alone.
fn feature_args(plan: &Plan) -> (Vec<String>, String) {
    let names: Vec<&str> = FEATURE_RUNS.iter().map(|(p, _)| *p).collect();
    let chosen = plan.scope.restrict(&names);
    let mut packages = Vec::new();
    let mut features = Vec::new();
    for (package, feature) in FEATURE_RUNS {
        if chosen.contains(&package) {
            packages.extend(strings(&["-p", package]));
            features.push(feature);
        }
    }
    (packages, features.join(","))
}

fn feature_clippy(plan: &Plan) -> Vec<Cmd> {
    let (packages, features) = feature_args(plan);
    vec![
        Cmd::cargo("clippy with the features", &["clippy", "--locked"])
            .with_args(&packages)
            .with_args(&strings(&[
                "--all-targets",
                "--features",
                &features,
                "--",
                "-D",
                "warnings",
            ])),
    ]
}

fn feature_runs(plan: &Plan) -> Vec<Cmd> {
    let (packages, features) = feature_args(plan);
    vec![Cmd::cargo(
        "tests with the features",
        &["test", "--locked", "--no-fail-fast"],
    )
    .with_args(&packages)
    .with_args(&strings(&["--features", &features]))]
}

/// The same feature runs one at a time, as before they were merged (T3).
fn feature_runs_alone(_plan: &Plan) -> Vec<Cmd> {
    let mut commands = Vec::new();
    for (package, feature) in FEATURE_RUNS {
        commands.push(Cmd::cargo(
            &format!("clippy with {feature}"),
            &[
                "clippy",
                "--locked",
                "-p",
                package,
                "--all-targets",
                "--features",
                feature,
                "--",
                "-D",
                "warnings",
            ],
        ));
        commands.push(Cmd::cargo(
            &format!("{package} tests with {feature}"),
            &[
                "test",
                "--locked",
                "--no-fail-fast",
                "-p",
                package,
                "--features",
                feature,
            ],
        ));
    }
    commands
}

// A second, independent implementation of the graphics API: the reference images were made on
// a graphics card, and these tests show how much of an image depends on the driver.
fn render_software(_plan: &Plan) -> Vec<Cmd> {
    vec![Cmd::cargo(
        "render tests on the software adapter",
        &[
            "test",
            "--locked",
            "--no-fail-fast",
            "-p",
            "atlas-render",
            "-p",
            "atlas-rhi",
        ],
    )
    .with_env("ATLAS_TEST_GPU", "software")]
}

fn tier_determinism(plan: &Plan) -> Vec<Cmd> {
    let native = plan.target_dir.join("native");
    vec![Cmd::cargo(
        "tier tests (tier_determinism, batch_tier, det_tier)",
        &[
            "test",
            "--locked",
            "--no-fail-fast",
            "-p",
            "atlas-math",
            "--test",
            "tier_determinism",
            "--test",
            "batch_tier",
            "--test",
            "det_tier",
            "--target-dir",
            &native.to_string_lossy(),
        ],
    )
    .with_env(NATIVE.0, NATIVE.1)]
}

/// The command that builds the examples with `profile` (`release` or a named profile) in one
/// cargo call.
fn build_examples(profile: &str, packages: &[&str]) -> Cmd {
    let mut args = strings(&["build", "--locked"]);
    if profile == "release" {
        args.push("--release".to_string());
    } else {
        args.extend(strings(&["--profile", profile]));
    }
    for package in packages {
        args.extend(strings(&["-p", package]));
    }
    Cmd::cargo("build the examples", &[]).with_args(&args)
}

/// Runs a program the build produced, straight from the target folder.
fn program(plan: &Plan, profile: &str, label: &str, name: &str, args: &[&str]) -> Cmd {
    let exe = built_program(&plan.target_dir, profile, name);
    Cmd::new(label, &exe.to_string_lossy(), args)
}

fn headless(plan: &Plan, profile: &str) -> Vec<Cmd> {
    vec![
        build_examples(profile, &[HEADLESS]),
        program(
            plan,
            profile,
            "headless-sim replay diverged",
            HEADLESS,
            &["--agents", "5000", "--ticks", "200"],
        ),
    ]
}

/// The name of the Gate A step.
pub const GATE_A_STEP: &str = "Gate A chain (atlas-studio --gate-a)"; // fixed: the step name the docs cite

/// The Gate A chain: the `atlas` runner and the Studio built once, then the chain with no window
/// (new project, import, MCP edits, check, build, a headless run in a child process, save,
/// reopen, the Studio picture against its golden).
fn gate_a(plan: &Plan) -> Vec<Cmd> {
    let runner = built_program(&plan.target_dir, CI_PROFILE, "atlas");
    vec![
        Cmd::cargo(
            "build the atlas runner and the Studio",
            &[
                "build",
                "--locked",
                "--profile",
                CI_PROFILE,
                "-p",
                "atlas-cli",
                "-p",
                "atlas-studio",
            ],
        ),
        program(
            plan,
            CI_PROFILE,
            "the Gate A chain failed",
            "atlas-studio",
            &["--gate-a", "--runner", &runner.to_string_lossy()],
        ),
    ]
}

fn headless_ci(plan: &Plan) -> Vec<Cmd> {
    headless(plan, CI_PROFILE)
}

fn headless_fat(plan: &Plan) -> Vec<Cmd> {
    headless(plan, "release")
}

/// Why the stress step is left out, or `None` when it runs. It minimises and restores a window,
/// which changes the focus even when the window is hidden, so it needs `--windows` or the `CI`
/// variable (the hosted CI, where nobody is at the keyboard).
pub fn stress_skip_reason(plan: &Plan) -> Option<&'static str> {
    (!plan.windows && !plan.hosted_ci).then_some(
        "skipped the window stress run (it minimises a window and changes the focus): use --windows or set CI",
    )
}

/// The windowed examples: the build and the runs. Real adapter, 120 frames each; an example
/// exits with an error if the graphics API reported anything. The windows are hidden unless
/// `--windows` asks to see them; then, and for the stress run (it minimises and restores a real
/// window), `ATLAS_HEADLESS_WINDOWS=0` lifts the hidden window every CI process otherwise gets.
pub fn windowed(plan: &Plan) -> Vec<Cmd> {
    let seen = |cmd: Cmd| cmd.with_env(crate::locked::HEADLESS_WINDOWS_VAR, "0");
    let shown = |cmd: Cmd| if plan.windows { seen(cmd) } else { cmd };
    let hidden: &[&str] = if plan.windows { &[] } else { &["--hidden"] };
    let frames: Vec<&str> = ["--frames", "120"]
        .into_iter()
        .chain(hidden.iter().copied())
        .collect();
    let mut commands = vec![
        build_examples(CI_PROFILE, &[CUBE, BOIDS]),
        shown(program(
            plan,
            CI_PROFILE,
            "spinning-cube in a window",
            CUBE,
            &frames,
        )),
    ];
    if stress_skip_reason(plan).is_none() {
        commands.push(seen(program(
            plan,
            CI_PROFILE,
            "spinning-cube resizing, minimising and restoring",
            CUBE,
            &["--stress-window"],
        )));
    }
    commands.push(shown(program(
        plan,
        CI_PROFILE,
        "boids-10k in a window",
        BOIDS,
        &frames,
    )));
    commands
}

fn windowed_step(ctx: &Ctx<'_>, out: &mut dyn Write) -> Result<(), String> {
    if let Some(reason) = stress_skip_reason(ctx.plan) {
        say(out, reason);
    }
    windowed(ctx.plan)
        .iter()
        .try_for_each(|command| ctx.runner.run(command))
}

/// The packages that declare a `window` feature (the windowing library behind it): they are
/// compiled, linted and tested with it at T2. Nothing here starts a window: the loop tests use a
/// fake driver, so the steps need a compiler and no display.
const WINDOW_CRATES: &[&str] = &["atlas-platform", "atlas-runtime", "example-scene-load"]; // fixed: the crates that declare the feature
/// The feature of each window crate, qualified by package so one cargo call covers them all.
const WINDOW_FEATURES: &str =
    "atlas-platform/window,atlas-runtime/window,example-scene-load/window"; // fixed: the feature names in the manifests

fn window_packages() -> Vec<String> {
    let mut args = Vec::new();
    for krate in WINDOW_CRATES {
        args.extend(strings(&["-p", krate]));
    }
    args
}

fn window_clippy(_plan: &Plan) -> Vec<Cmd> {
    vec![
        Cmd::cargo("clippy (window feature)", &["clippy", "--locked"])
            .with_args(&window_packages())
            .with_args(&strings(&[
                "--all-targets",
                "--features",
                WINDOW_FEATURES,
                "--",
                "-D",
                "warnings",
            ])),
    ]
}

/// The tests leave out `atlas-platform`: whenever this step runs, the tests step builds it with
/// `window` (its dependent `atlas-runner` turns it on by default), so a second build only repeated
/// them. The runtime stays: its tests that need `window` without the Studio's overlay and live
/// reload (`*_off_tests`) run here only; and nothing else turns on the example's `window`
/// (ci-speed-3, audit G6).
fn window_tests(_plan: &Plan) -> Vec<Cmd> {
    vec![Cmd::cargo(
        "tests (window feature)",
        &["test", "--locked", "--no-fail-fast"],
    )
    .with_args(&strings(&[
        "-p",
        "atlas-runtime",
        "-p",
        "example-scene-load",
        "--features",
        "atlas-runtime/window,example-scene-load/window",
    ]))]
}

/// The generic runtime must keep building without its default features, so the ECS extraction
/// (`ecs-extract`) never creeps back into it (audit A1, L-runtime-08).
const RUNTIME_STEP: &[&str] = &["atlas-runtime"]; // fixed: the crate whose bare build is guarded

fn runtime_clippy(_plan: &Plan) -> Vec<Cmd> {
    vec![
        Cmd::cargo(
            "clippy (runtime, no default features)",
            &[
                "clippy",
                "--locked",
                "-p",
                "atlas-runtime",
                "--no-default-features",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ],
        ),
        // The native project template's feature set (atlas-project native_cargo.toml.in): an unused
        // `mut` in project.rs passed every other step and warned only here (2026-11-29).
        Cmd::cargo(
            "clippy (runtime, the native template's features)",
            &[
                "clippy",
                "--locked",
                "-p",
                "atlas-runtime",
                "--no-default-features",
                "--features",
                "project,window",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ],
        ),
        // Physics with no script language: a method only scripts call was unused here and no step
        // saw it (2026-12-12, L-runtime-65).
        Cmd::cargo(
            "clippy (runtime, physics without scripts)",
            &[
                "clippy",
                "--locked",
                "-p",
                "atlas-runtime",
                "--no-default-features",
                "--features",
                "physics",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ],
        ),
    ]
}

fn runtime_tests(_plan: &Plan) -> Vec<Cmd> {
    vec![
        Cmd::cargo(
            "tests (runtime, no default features)",
            &[
                "test",
                "--locked",
                "--no-fail-fast",
                "-p",
                "atlas-runtime",
                "--no-default-features",
            ],
        ),
        // No leg for the debug overlay and live reload (one until ci-speed-3, audit G6): this step
        // runs only when the runtime is affected, and then its dependent `atlas-studio` is in the
        // tests step too, which builds the runtime with both features on
        // (`the_workspace_run_enables_the_window_and_overlay_features`).
    ]
}

fn cross_i686(plan: &Plan) -> Vec<Cmd> {
    cross(plan, "i686-pc-windows-msvc")
}

fn cross_aarch64(plan: &Plan) -> Vec<Cmd> {
    cross(plan, "aarch64-pc-windows-msvc")
}

/// `cargo check` for another target over the scope of the `Built` rule: the affected packages,
/// or the whole workspace when the build configuration changed (ci-speed-3, audit G9). A
/// target-only break (a `cfg` or a pointer width) in a package the change does not reach could
/// only come from the toolchain, the lock file or a manifest, and those check everything.
fn cross(plan: &Plan, target: &str) -> Vec<Cmd> {
    vec![Cmd::cargo(
        &format!("cross-compilation {target}"),
        &["check", "--locked"],
    )
    .with_args(&plan.scope.package_args())
    .with_args(&strings(&["--target", target]))]
}

const fn custom(
    name: &'static str,
    tier: Tier,
    rule: Rule,
    run: fn(&Ctx<'_>, &mut dyn Write) -> Result<(), String>,
) -> Step {
    Step {
        name,
        tier,
        rule,
        action: Action::Custom(run),
    }
}

const fn build(
    name: &'static str,
    tier: Tier,
    rule: Rule,
    commands: fn(&Plan) -> Vec<Cmd>,
) -> Step {
    Step {
        name,
        tier,
        rule,
        action: Action::Build(commands),
    }
}

/// The mutation test of the diff: a T3 step (phase close, nightly); `--mutants` pulls it into any tier. It was a T2 step until
/// 2026-10-31, when one merge of a new crate spent 679 of 764 seconds in it; the per-package run is the agent's gate.
pub const MUTANTS_STEP: &str = "mutants on the diff"; // fixed: the name of the step, used by --mutants

/// Mutation testing of the changed lines: the package graph of the run, the base of the run.
fn mutants_on_diff(ctx: &crate::plan::Ctx<'_>, out: &mut dyn std::io::Write) -> Result<(), String> {
    let ws = crate::select::Workspace::from_packages(ctx.packages);
    let args = mutants_diff::DiffArgs {
        base: ctx.plan.base.clone(),
        ..mutants_diff::DiffArgs::default()
    };
    let report = mutants_diff::run_in_diff(ctx.repo, &args, &ws, &mutants_diff::run_tool, out)?;
    if report.failed() {
        for line in report.lines() {
            crate::console::say(out, line);
        }
        return Err("survivors on the diff".to_string());
    }
    Ok(())
}

/// The name of the documentation build step.
pub const DOC_STEP: &str = "documentation build (cargo doc, warnings denied)"; // fixed: the step name the docs cite

/// `cargo doc` of the libraries with rustdoc warnings denied (broken and private intra-doc links).
fn doc(plan: &Plan) -> Vec<Cmd> {
    vec![
        Cmd::cargo("cargo doc", &["doc", "--locked", "--no-deps", "--lib"])
            .with_args(&plan.scope.package_args())
            .with_env("RUSTDOCFLAGS", "-D warnings"),
    ]
}

/// The start of the name of every step that only lints.
const LINT_STEP: &str = "clippy ("; // fixed: the naming of the clippy steps

/// True for a step that only runs clippy.
pub fn is_lint(step: &Step) -> bool {
    step.name.starts_with(LINT_STEP)
}

/// True for a step of the train's dry check (`run --dry-check`, WF-16): the T0 checks and every
/// clippy leg, about a minute warm. `clippy (f64)` checks all targets of the whole workspace, so a
/// merge that does not compile fails there.
pub fn in_dry_check(step: &Step) -> bool {
    step.tier == Tier::T0 || is_lint(step)
}

/// The steps of a handoff beside the T0 checks and the clippy legs.
const HANDOFF_STEPS: [&str; 3] = [
    "test build (f64)",
    "tests (f64)",
    crate::script_tests::SCRIPT_TESTS_STEP,
]; // fixed: WF-18, the tests of the change itself

/// True for a step of a handoff (`run --handoff`): what the dry check runs, and the tests of the
/// changed packages and scripts.
pub fn in_handoff(step: &Step) -> bool {
    in_dry_check(step) || HANDOFF_STEPS.contains(&step.name)
}

/// Every step, in the order they run.
pub const STEPS: &[Step] = &[
    Step {
        name: "environment",
        tier: Tier::T0,
        rule: Rule::Always,
        action: Action::Custom(preflight::check_environment),
    },
    check("documentation links", "docs"),
    build(
        "docs index and progress",
        Tier::T0,
        Rule::Always,
        docs_index,
    ),
    check("root files", "root-files"),
    build(
        "worktree script tests",
        Tier::T0,
        Rule::Always,
        worktree_script_tests,
    ),
    check("language policy", "language"),
    check("genericity", "genericity"),
    check("tunables", "tunables"),
    // Against the merge base of `--base` when the run has one: a loss an agent committed shows in
    // its own T1, not first at the merge (2026-11-29).
    custom(
        "content loss",
        Tier::T0,
        Rule::Always,
        crate::content_loss::step,
    ),
    check("file sizes", "size"),
    Step {
        name: "layers",
        tier: Tier::T0,
        rule: Rule::Always,
        action: Action::Layers,
    },
    check("api style", "api-style"),
    check("exact versions", "versions"),
    check("determinism flags", "determinism-flags"),
    check("format upgrades", "formats"),
    check("extra inputs", "inputs"),
    // The libraries without a documentation example skip rustdoc in `cargo test` (2026-12-01).
    check("doc tests turned off", "doctests"),
    check("quarantine expiry", "quarantine"),
    build("format", Tier::T0, Rule::Always, fmt),
    // The benchmark gate logic (`bench_logic` tests of `atlas-ci`) has no step of its own since
    // 2026-11-29: `tests (f64)` runs those same tests whenever the step ran (it was tied to
    // `atlas-ci`, so `atlas-ci` was in the test scope too), and the separate `-p atlas-ci` build
    // cost up to 38 s of a T2 (build-speed).
    //
    // Every clippy leg runs before the first build of a test (WF-16, 2026-12-19): they cost about
    // a minute warm, and a lint that only the last legs saw cost a whole T2.
    build("clippy (f64)", Tier::T1, Rule::Scoped, clippy_f64),
    build("clippy (f32)", Tier::T1, Rule::Tied(F32_TIED), clippy_f32),
    build(
        "clippy (profiling, controllers)",
        Tier::T1,
        Rule::Tied(FEATURE_TIED),
        feature_clippy,
    ),
    // T1 when the runtime is affected: these legs caught what agents' T1 runs missed (2026-11-29).
    build(
        "clippy (runtime without default features)",
        Tier::T1,
        Rule::Affected(RUNTIME_STEP),
        runtime_clippy,
    ),
    build(
        "clippy (window feature)",
        Tier::T2,
        Rule::Affected(WINDOW_CRATES),
        window_clippy,
    ),
    // The test build has its own step since 2026-12-01 (registry-step): inside `error registry` a
    // T2 that recompiled 27 crates booked 104 s of the tests' compile under that step. Clippy
    // goes first because it fails in seconds.
    build("test build (f64)", Tier::T1, Rule::Scoped, test_build_f64),
    // Left out of every run without `--first`.
    build(FIRST_STEP, Tier::T1, Rule::Scoped, first_tests),
    Step {
        name: "error registry",
        tier: Tier::T1,
        rule: Rule::Tied(&["atlas-explain"]),
        action: Action::Custom(registry::check_error_registry),
    },
    Step {
        name: "settings reference",
        tier: Tier::T1,
        rule: Rule::Tied(&["atlas-explain"]),
        action: Action::Custom(registry::check_settings_reference),
    },
    // Before the tests: the Studio's Gate A test builds the same native project and then finds it
    // built (one target folder, `target/native-template-test`).
    build(
        NATIVE_STEP,
        Tier::T1,
        Rule::Changed(NATIVE_TIED),
        native_build,
    ),
    build("tests (f64)", Tier::T1, Rule::Scoped, tests_f64),
    build(
        "tests (f32)",
        Tier::T1,
        Rule::Tied(F32_TESTS_TIED),
        tests_f32,
    ),
    build(
        "feature runs (profiling, controllers)",
        Tier::T1,
        Rule::Tied(FEATURE_TIED),
        feature_runs,
    ),
    build(
        "render tests on the software adapter",
        Tier::T1,
        Rule::Tied(&["atlas-render", "atlas-rhi"]),
        render_software,
    ),
    build(
        "tier determinism (native CPU)",
        Tier::T1,
        Rule::Tied(&["atlas-math"]),
        tier_determinism,
    ),
    build(
        "runtime without default features",
        Tier::T1,
        Rule::Affected(RUNTIME_STEP),
        runtime_tests,
    ),
    // Every scripts/test_*.py the T0 step does not run (audit F-013); a scripts change selects
    // the whole workspace, so `atlas-ci` is affected then too.
    custom(
        crate::script_tests::SCRIPT_TESTS_STEP,
        Tier::T1,
        Rule::Scripts,
        crate::script_tests::step,
    ),
    build(
        "headless determinism (1, 2, 4, 8 threads)",
        Tier::T2,
        Rule::Always,
        headless_ci,
    ),
    build(GATE_A_STEP, Tier::T2, Rule::Always, gate_a),
    custom(
        "shader check (atlas shader check)",
        Tier::T2,
        Rule::Tied(&["atlas-cli", "atlas-render", "atlas-shader", "atlas-ui-host"]),
        |ctx, out| atlas_ci_checks::shaders::step(ctx.repo, &ctx.plan.target_dir, CI_PROFILE, out),
    ),
    custom(
        "windowed examples (GPU validation clean)",
        Tier::T2,
        Rule::Always,
        windowed_step,
    ),
    build(
        "tests (window feature)",
        Tier::T2,
        Rule::Affected(WINDOW_CRATES),
        window_tests,
    ),
    // Offline licences, bans and sources (10 s, 2026-12-01); skipped without the `.tools/` binary.
    custom(
        crate::deny::DENY_STEP,
        Tier::T2,
        Rule::Always,
        crate::deny::step,
    ),
    build(
        "cross-compilation i686-pc-windows-msvc",
        Tier::T2,
        Rule::Built,
        cross_i686,
    ),
    build(
        "cross-compilation aarch64-pc-windows-msvc",
        Tier::T2,
        Rule::Built,
        cross_aarch64,
    ),
    Step {
        name: MUTANTS_STEP,
        tier: Tier::T3,
        rule: Rule::Always,
        action: Action::Custom(mutants_on_diff),
    },
    build(
        "headless determinism (release, fat LTO)",
        Tier::T3,
        Rule::Always,
        headless_fat,
    ),
    build(
        "feature runs, one at a time",
        Tier::T3,
        Rule::Always,
        feature_runs_alone,
    ),
    // T3, not T2: 93 s on a busy machine and 29 rustdoc warnings in 11 other crates (L-ci-33).
    build(DOC_STEP, Tier::T3, Rule::Always, doc),
    custom(
        release_size::RELEASE_SIZE_STEP,
        Tier::T3,
        Rule::Always,
        release_size::release_size_step,
    ),
    Step {
        name: "nightly gates (benchmarks, build time, coverage)",
        tier: Tier::T3,
        rule: Rule::Always,
        action: Action::Check("nightly"),
    },
];
