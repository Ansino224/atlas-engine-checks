//! Tests of the window steps: clippy and the tests of the crates that declare the `window`
//! feature, with that feature on. They never run a window example: the loop tests use a fake
//! driver, so the steps need a compiler and no display.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use crate::exec::Cmd;
use crate::layers::{Dep, Package};
use crate::plan::{decide, Action, Decision, Mode, Plan, Scope, Step};
use crate::select::{select, Selection, Workspace};
use crate::steps::STEPS;
use crate::tier::Tier;

const WINDOW_STEPS: [&str; 2] = ["clippy (window feature)", "tests (window feature)"];
const WINDOW_CRATES: [&str; 3] = ["atlas-platform", "atlas-runtime", "example-scene-load"];
const WINDOW_FEATURES: &str =
    "atlas-platform/window,atlas-runtime/window,example-scene-load/window";

/// A small package graph shaped like the real one: the window crates sit on top of a core, a
/// math crate and a render layer; two examples and one unrelated crate sit beside them.
const GRAPH: [(&str, &str, &[&str]); 10] = [
    ("atlas-core", "crates/core/atlas-core", &[]),
    ("atlas-math", "crates/core/atlas-math", &["atlas-core"]),
    (
        "atlas-platform",
        "crates/platform/atlas-platform",
        &["atlas-core"],
    ),
    (
        "atlas-render",
        "crates/render/atlas-render",
        &["atlas-math", "atlas-core"],
    ),
    ("atlas-rhi", "crates/render/atlas-rhi", &["atlas-math"]),
    (
        "atlas-scene",
        "crates/framework/atlas-scene",
        &["atlas-math"],
    ),
    (
        "atlas-runtime",
        "crates/runtime/atlas-runtime",
        &[
            "atlas-core",
            "atlas-math",
            "atlas-platform",
            "atlas-render",
            "atlas-scene",
            "atlas-rhi",
        ],
    ),
    (
        "example-scene-load",
        "examples/scene-load",
        &["atlas-runtime", "atlas-math"],
    ),
    (
        "example-spinning-cube",
        "examples/spinning-cube",
        &["atlas-platform", "atlas-rhi"],
    ),
    ("atlas-text", "crates/framework/atlas-text", &[]),
];

fn named(name: &str) -> &'static Step {
    STEPS
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no step {name}"))
}

fn workspace() -> Workspace {
    let packages: Vec<Package> = GRAPH
        .iter()
        .map(|(name, dir, deps)| Package {
            name: (*name).to_string(),
            manifest: format!("{dir}/Cargo.toml"),
            deps: deps
                .iter()
                .map(|d| Dep {
                    name: (*d).to_string(),
                    kind: None,
                })
                .collect(),
            ..Package::default()
        })
        .collect();
    Workspace::from_packages(&packages)
}

/// The selection of a change that touches the source of each named package.
fn selection_of(changed: &[&str]) -> Selection {
    let paths: Vec<String> = changed
        .iter()
        .map(|name| {
            let (_, dir, _) = GRAPH
                .iter()
                .find(|(n, _, _)| n == name)
                .unwrap_or_else(|| panic!("no package {name}"));
            format!("{dir}/src/lib.rs")
        })
        .collect();
    select(&paths, &workspace(), &[], &[])
}

fn window_run(step: &str, tier: Tier, selection: &Selection) -> bool {
    matches!(
        decide(named(step), tier, selection, Mode::Normal),
        Decision::Run(_)
    )
}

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
        _ => panic!("{step} does not build commands"),
    }
}

/// The value that follows `flag` in the arguments of a command.
fn value_after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

#[test]
fn window_steps_exist_and_pass_the_feature_to_the_crates_that_have_it() {
    // The tests leave out atlas-platform: the workspace tests already build it with `window`
    // (the_workspace_run_enables_the_window_and_overlay_features); the runtime stays for the
    // tests that need `window` without the Studio's overlay and live reload (G6, ci-speed-3).
    for (step, crates, features) in [
        (WINDOW_STEPS[0], &WINDOW_CRATES[..], WINDOW_FEATURES),
        (
            WINDOW_STEPS[1],
            &WINDOW_CRATES[1..],
            "atlas-runtime/window,example-scene-load/window",
        ),
    ] {
        let cmds = commands(step);
        assert_eq!(cmds.len(), 1, "{step} runs one cargo command");
        let args = &cmds[0].args;
        assert_eq!(cmds[0].program, "cargo");
        assert_eq!(value_after(args, "--features"), Some(features));
        assert!(args.iter().any(|a| a == "--locked"));
        assert_eq!(
            args.iter().filter(|a| *a == "-p").count(),
            crates.len(),
            "{step}"
        );
        for krate in crates {
            assert_eq!(
                args.windows(2)
                    .filter(|w| w[0] == "-p" && w[1] == *krate)
                    .count(),
                1,
                "{step} selects {krate} once"
            );
        }
    }
    let clippy = &commands(WINDOW_STEPS[0])[0].args;
    assert!(clippy.iter().any(|a| a == "clippy"));
    assert_eq!(clippy.last().map(String::as_str), Some("warnings"));
    assert!(clippy
        .windows(2)
        .any(|w| w[0] == "-D" && w[1] == "warnings"));
    let tests = &commands(WINDOW_STEPS[1])[0].args;
    assert!(tests.iter().any(|a| a == "test"));
}

#[test]
fn every_window_crate_declares_the_window_feature() {
    let manifests = [
        include_str!("../../../platform/atlas-platform/Cargo.toml"),
        include_str!("../../../runtime/atlas-runtime/Cargo.toml"),
        include_str!("../../../../examples/scene-load/Cargo.toml"),
    ];
    for manifest in manifests {
        assert!(
            manifest.lines().any(|l| l.starts_with("window = ")),
            "a window crate lost its feature"
        );
    }
}

#[test]
fn window_steps_are_t2_steps_and_not_run_at_t1() {
    for step in WINDOW_STEPS {
        assert_eq!(named(step).tier, Tier::T2, "{step} is a T2 step");
        let all_window = selection_of(&WINDOW_CRATES);
        assert!(!window_run(step, Tier::T1, &all_window), "{step} at T1");
        assert!(!window_run(
            step,
            Tier::T1,
            &Selection::Full(vec!["x".into()])
        ));
        assert!(window_run(
            step,
            Tier::T2,
            &Selection::Full(vec!["x".into()])
        ));
    }
}

#[test]
fn window_steps_are_selected_when_a_window_crate_changes() {
    for changed in [
        &["atlas-platform"][..],
        &["atlas-runtime"],
        &["example-scene-load"],
    ] {
        for step in WINDOW_STEPS {
            assert!(
                window_run(step, Tier::T2, &selection_of(changed)),
                "{step} for {changed:?}"
            );
        }
    }
}

#[test]
fn window_steps_are_selected_when_a_dependency_of_a_window_crate_changes() {
    for changed in [
        &["atlas-math"][..],
        &["atlas-core"],
        &["atlas-scene"],
        &["atlas-rhi"],
    ] {
        for step in WINDOW_STEPS {
            assert!(
                window_run(step, Tier::T2, &selection_of(changed)),
                "{step} for {changed:?}"
            );
        }
    }
}

#[test]
fn window_steps_are_skipped_when_unrelated_crates_change() {
    // Unrelated, and a dependent of a window crate: a change to a dependent never reaches it.
    for changed in [&["atlas-text"][..], &["example-spinning-cube"]] {
        let selection = selection_of(changed);
        for step in WINDOW_STEPS {
            assert!(
                !window_run(step, Tier::T2, &selection),
                "{step} for {changed:?}"
            );
        }
    }
}

#[test]
fn a_full_run_includes_the_window_steps() {
    let full = Selection::Full(vec!["lock file changed".to_string()]);
    for step in WINDOW_STEPS {
        assert!(window_run(step, Tier::T2, &full), "{step} in a full run");
    }
}

#[test]
fn no_window_step_needs_a_display() {
    for step in WINDOW_STEPS {
        for cmd in commands(step) {
            assert_eq!(cmd.program, "cargo", "{step} starts no program of its own");
            for forbidden in ["--run", "--window", "--frames", "--stress-window"] {
                assert!(
                    !cmd.args.iter().any(|a| a == forbidden),
                    "{step} passes {forbidden}"
                );
            }
            assert!(
                !cmd.args
                    .iter()
                    .any(|a| a.to_ascii_lowercase().ends_with(".exe")),
                "{step} runs a built program"
            );
        }
    }
}

/// The packages whose change reaches a window crate: the window crates and everything they
/// depend on, through any chain. Computed here from the graph, not with the selection code.
fn reaching_a_window_crate(name: &str) -> bool {
    fn closure(name: &str, out: &mut Vec<String>) {
        if out.iter().any(|o| o == name) {
            return;
        }
        out.push(name.to_string());
        if let Some((_, _, deps)) = GRAPH.iter().find(|(n, _, _)| *n == name) {
            for dep in *deps {
                closure(dep, out);
            }
        }
    }
    WINDOW_CRATES.iter().any(|window| {
        let mut reached = Vec::new();
        closure(window, &mut reached);
        reached.iter().any(|r| r == name)
    })
}

#[test]
fn window_steps_are_selected_exactly_when_the_change_reaches_a_window_crate() {
    // Every subset of the graph's packages: 2^10 changes.
    let names: Vec<&str> = GRAPH.iter().map(|(n, _, _)| *n).collect();
    for mask in 0_u32..(1 << names.len()) {
        let changed: Vec<&str> = names
            .iter()
            .enumerate()
            .filter(|&(i, _)| mask & (1 << i) != 0)
            .map(|(_, n)| *n)
            .collect();
        let expected = changed.iter().any(|n| reaching_a_window_crate(n));
        let selection = selection_of(&changed);
        for step in WINDOW_STEPS {
            assert_eq!(
                window_run(step, Tier::T2, &selection),
                expected,
                "{step} for {changed:?}"
            );
        }
    }
}

#[test]
fn the_window_steps_are_in_the_real_table_once_each() {
    for step in WINDOW_STEPS {
        assert_eq!(STEPS.iter().filter(|s| s.name == step).count(), 1);
    }
    // Scope is not used by these steps; a full plan keeps the same commands.
    assert!(matches!(
        decide(
            named(WINDOW_STEPS[0]),
            Tier::T2,
            &Selection::Full(vec![]),
            Mode::Normal
        ),
        Decision::Run(Scope::Full)
    ));
}

const RUNTIME_STEP: &str = "runtime without default features";
const RUNTIME_LINTS: &str = "clippy (runtime without default features)";

#[test]
fn the_runtime_without_default_features_step_is_registered_at_t1_and_selected_by_its_crate() {
    // T1 since 2026-11-29: these legs caught what agents' T1 runs missed.
    assert_eq!(named(RUNTIME_STEP).tier, Tier::T1);
    assert!(window_run(
        RUNTIME_STEP,
        Tier::T1,
        &selection_of(&["atlas-runtime"])
    ));
    assert!(!window_run(
        RUNTIME_STEP,
        Tier::T1,
        &selection_of(&["atlas-text"])
    ));
    for changed in [
        &["atlas-runtime"][..],
        &["atlas-core"],
        &["atlas-math"],
        &["atlas-platform"],
        &["atlas-render"],
    ] {
        assert!(
            window_run(RUNTIME_STEP, Tier::T2, &selection_of(changed)),
            "for {changed:?}"
        );
    }
    assert!(!window_run(
        RUNTIME_STEP,
        Tier::T2,
        &selection_of(&["atlas-text"])
    ));
    assert!(window_run(
        RUNTIME_STEP,
        Tier::T2,
        &Selection::Full(vec!["x".into()])
    ));
    // The overlay and live reload leg is gone: whenever this step runs, the tests step builds the
    // runtime with the Studio's features (G6, ci-speed-3).
    assert_eq!(named(RUNTIME_LINTS).tier, Tier::T1);
    assert_eq!(named(RUNTIME_LINTS).rule, named(RUNTIME_STEP).rule);
    let mut cmds = commands(RUNTIME_LINTS);
    cmds.extend(commands(RUNTIME_STEP));
    assert_eq!(cmds.len(), 4);
    for (cmd, verb) in cmds.iter().zip(["clippy", "clippy", "clippy", "test"]) {
        assert_eq!(cmd.program, "cargo");
        assert_eq!(cmd.args[0], verb);
        assert_eq!(value_after(&cmd.args, "-p"), Some("atlas-runtime"));
        assert!(cmd.args.iter().any(|a| a == "--no-default-features"));
    }
    let clippy = &cmds[0].args;
    assert!(clippy.iter().any(|a| a == "--all-targets"));
    assert_eq!(value_after(clippy, "-D"), Some("warnings"));
    let template = &cmds[1].args;
    assert_eq!(value_after(template, "--features"), Some("project,window"));
    assert_eq!(value_after(template, "-D"), Some("warnings"));
}

#[test]
fn it_is_not_selected_by_a_docs_only_change() {
    let docs = select(
        &["docs/modules/atlas-ci.md".to_string()],
        &workspace(),
        &[],
        &[],
    );
    assert!(!window_run(RUNTIME_STEP, Tier::T2, &docs));
}

/// A workspace dependency edge: the package, optional, default features on, features asked.
type Edge = (String, bool, bool, Vec<String>);
/// A package's feature table and its workspace dependencies by local name.
type Table = (BTreeMap<String, Vec<String>>, BTreeMap<String, Edge>);

/// The feature tables and workspace dependency edges of `cargo metadata --no-deps` output.
fn feature_tables(metadata: &str) -> BTreeMap<String, Table> {
    use atlas_mcp::Json;
    let root = atlas_mcp::parse(metadata).unwrap();
    let Some(Json::Array(packages)) = root.get("packages") else {
        panic!("cargo metadata has no packages");
    };
    let text = |v: Option<&Json>| match v {
        Some(Json::Str(s)) => s.clone(),
        _ => String::new(),
    };
    let strings = |v: Option<&Json>| match v {
        Some(Json::Array(items)) => items.iter().map(|i| text(Some(i))).collect(),
        _ => Vec::new(),
    };
    // package -> (feature table, local dependency name -> (package, optional, default, features))
    let mut tables: BTreeMap<String, Table> = BTreeMap::new();
    let members: BTreeSet<String> = packages.iter().map(|p| text(p.get("name"))).collect();
    for package in packages {
        let mut features = BTreeMap::new();
        if let Some(Json::Object(fields)) = package.get("features") {
            for (name, list) in fields {
                features.insert(name.clone(), strings(Some(list)));
            }
        }
        let mut deps = BTreeMap::new();
        if let Some(Json::Array(list)) = package.get("dependencies") {
            for dep in list {
                let name = text(dep.get("name"));
                if !members.contains(&name) {
                    continue;
                }
                let local = match dep.get("rename") {
                    Some(Json::Str(r)) => r.clone(),
                    _ => name.clone(),
                };
                let flag = |key: &str| matches!(dep.get(key), Some(Json::Bool(true)));
                deps.insert(
                    local,
                    (
                        name,
                        flag("optional"),
                        flag("uses_default_features"),
                        strings(dep.get("features")),
                    ),
                );
            }
        }
        tables.insert(text(package.get("name")), (features, deps));
    }
    tables
}

/// The features `cargo test --workspace` turns on for each workspace package: every member with
/// its default features, then what the members' dependency edges and features ask of each other,
/// to a fixed point (cargo's feature unification, restricted to the workspace's own packages).
fn workspace_features(metadata: &str) -> BTreeMap<String, BTreeSet<String>> {
    let tables = feature_tables(metadata);
    let mut on: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut active: BTreeSet<(String, String)> = BTreeSet::new();
    let mut queue: Vec<(String, String)> = Vec::new();
    for (name, (features, deps)) in &tables {
        if features.contains_key("default") {
            queue.push((name.clone(), "default".into()));
        }
        for local in deps.iter().filter(|(_, e)| !e.1).map(|(l, _)| l) {
            active.insert((name.clone(), local.clone()));
        }
    }
    loop {
        // the edges of active dependencies ask for their features
        for (from, local) in &active {
            let (to, _, default, wanted) = &tables[from].1[local];
            if *default && tables[to].0.contains_key("default") {
                queue.push((to.clone(), "default".into()));
            }
            queue.extend(wanted.iter().map(|f| (to.clone(), f.clone())));
        }
        let before = (on.values().map(BTreeSet::len).sum::<usize>(), active.len());
        while let Some((package, feature)) = queue.pop() {
            if !on
                .entry(package.clone())
                .or_default()
                .insert(feature.clone())
            {
                continue;
            }
            let (features, deps) = &tables[&package];
            for item in features.get(&feature).cloned().unwrap_or_default() {
                if let Some(dep) = item.strip_prefix("dep:") {
                    if deps.contains_key(dep) {
                        active.insert((package.clone(), dep.to_string()));
                    }
                } else if let Some((dep, wanted)) = item.split_once('/') {
                    let weak = dep.ends_with('?');
                    let dep = dep.trim_end_matches('?');
                    let Some((to, optional, _, _)) = deps.get(dep) else {
                        continue;
                    };
                    let key = (package.clone(), dep.to_string());
                    if !weak && *optional {
                        active.insert(key.clone());
                    }
                    if active.contains(&key) {
                        queue.push((to.clone(), wanted.to_string()));
                    }
                } else if features.contains_key(&item) {
                    queue.push((package.clone(), item));
                } else if deps.contains_key(&item) {
                    active.insert((package.clone(), item));
                }
            }
        }
        let after = (on.values().map(BTreeSet::len).sum::<usize>(), active.len());
        if after == before {
            return on;
        }
    }
}

#[test]
fn the_workspace_run_enables_the_window_and_overlay_features() {
    // `tests (window feature)` no longer tests atlas-platform, and the runtime legs no longer
    // test the overlay and live reload, because the workspace tests build those crates with the
    // features on (G6, ci-speed-3). If a manifest stops turning one on, this fails.
    let repo = crate::test_support::real_repo();
    let on = workspace_features(&crate::layers::metadata_text(&repo).unwrap());
    let has = |package: &str, feature: &str| on.get(package).is_some_and(|f| f.contains(feature));
    for (package, feature) in [
        ("atlas-platform", "window"),
        ("atlas-runtime", "window"),
        ("atlas-runtime", "debug-overlay"),
        ("atlas-runtime", "live-reload"),
    ] {
        assert!(
            has(package, feature),
            "{package}/{feature}: {:?}",
            on.get(package)
        );
    }
    // the runtime's tests that need the features off, and the example's window, are not covered
    // there: `tests (window feature)` keeps them
    assert!(!has("example-scene-load", "window"));
    // the resolver itself: a default feature that forwards to a dependency's feature
    let tiny = r#"{"packages":[
        {"name":"a","features":{"default":["b/x"]},"dependencies":[{"name":"b","optional":false,"uses_default_features":false,"features":[]}]},
        {"name":"b","features":{"default":["y"],"x":["dep:c"],"y":[]},"dependencies":[{"name":"c","optional":true,"uses_default_features":true,"features":["z"]}]},
        {"name":"c","features":{"z":[],"w":[]},"dependencies":[]}]}"#;
    let on = workspace_features(tiny);
    assert_eq!(on["a"], BTreeSet::from(["default".to_string()]));
    // b's default comes from b being a member, x from a; c is pulled in by x and asks for z
    assert_eq!(
        on["b"],
        BTreeSet::from(["default".into(), "x".into(), "y".into()])
    );
    assert_eq!(on["c"], BTreeSet::from(["z".to_string()]));
}

const CROSS_STEPS: [&str; 2] = [
    "cross-compilation i686-pc-windows-msvc",
    "cross-compilation aarch64-pc-windows-msvc",
];

fn cross_decision(selection: &Selection) -> Vec<Decision> {
    CROSS_STEPS
        .iter()
        .map(|s| decide(named(s), Tier::T2, selection, Mode::Normal))
        .collect()
}

#[test]
fn cross_checks_run_on_manifest_and_toolchain_changes() {
    let ws = workspace();
    let full_run = vec![Decision::Run(Scope::Full); 2];
    // a change that can alter every build checks the whole workspace for both targets
    for path in [
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        ".cargo/config.toml",
    ] {
        let selection = select(&[path.to_string()], &ws, &[], &[]);
        assert_eq!(cross_decision(&selection), full_run, "{path}");
    }
    // a root manifest or lock change that `narrow` places on a few packages still checks all
    let narrowed: crate::select::RootNarrow = Ok(BTreeMap::from([(
        "atlas-text".to_string(),
        "a dependency moved".to_string(),
    )]));
    for changed in [
        vec!["Cargo.lock".to_string()],
        vec![
            "Cargo.lock".to_string(),
            "crates/framework/atlas-text/src/lib.rs".to_string(),
        ],
        vec![
            "crates/framework/atlas-text/src/lib.rs".to_string(),
            "Cargo.toml".to_string(),
        ],
    ] {
        let selection = crate::select::select_with(&changed, &ws, &[], &[], Some(&narrowed));
        assert!(!selection.is_full(), "{changed:?}");
        assert_eq!(cross_decision(&selection), full_run, "{changed:?}");
    }
    // one area changed: only its packages and their dependents, with the same flags
    let text = selection_of(&["atlas-text"]);
    for decision in cross_decision(&text) {
        assert_eq!(
            decision,
            Decision::Run(Scope::Packages(vec!["atlas-text".to_string()]))
        );
    }
    for (step, target) in CROSS_STEPS
        .iter()
        .zip(["i686-pc-windows-msvc", "aarch64-pc-windows-msvc"])
    {
        let plan = Plan {
            tier: Tier::T2,
            scope: Scope::Packages(vec!["atlas-text".to_string()]),
            target_dir: PathBuf::from("/t"),
            base: None,
            windows: false,
            hosted_ci: false,
            features: Vec::new(),
            first: Vec::new(),
        };
        let Action::Build(f) = named(step).action else {
            panic!("{step} builds commands");
        };
        assert_eq!(
            f(&plan)[0].args,
            ["check", "--locked", "-p", "atlas-text", "--target", target]
        );
    }
    // nothing built changed (a document): nothing to cross-compile
    let docs = select(&["docs/modules/atlas-ci.md".to_string()], &ws, &[], &[]);
    for decision in cross_decision(&docs) {
        assert!(matches!(decision, Decision::Skip(_)), "{decision:?}");
    }
    // T1 never runs them
    for step in CROSS_STEPS {
        assert!(!window_run(
            step,
            Tier::T1,
            &Selection::Full(vec!["x".into()])
        ));
    }
}
