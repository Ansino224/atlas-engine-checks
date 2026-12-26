use std::collections::BTreeSet;

use crate::layers::{Dep, Package};
use crate::select::{classify, select, ExtraInput, Selection, Touch, Workspace};

fn pkg(name: &str, dir: &str, deps: &[(&str, Option<&str>)]) -> Package {
    Package {
        name: name.to_string(),
        manifest: format!("{dir}/Cargo.toml"),
        deps: deps
            .iter()
            .map(|(n, k)| Dep {
                name: (*n).to_string(),
                kind: k.map(str::to_string),
            })
            .collect(),
        ..Package::default()
    }
}

/// a is the base; b uses a; c uses b in a dev edge; d uses a in a build edge; e stands alone;
/// f uses c in a dev edge; `serde` is not a workspace member.
fn sample() -> Workspace {
    Workspace::from_packages(&[
        pkg("a", "crates/core/a", &[("serde", None)]),
        pkg("b", "crates/platform/b", &[("a", None)]),
        pkg("c", "crates/services/c", &[("b", Some("dev"))]),
        pkg("d", "crates/framework/d", &[("a", Some("build"))]),
        pkg("e", "crates/framework/e", &[]),
        pkg("f", "examples/f", &[("c", Some("dev"))]),
        pkg("atlas-ci", "crates/tools/atlas-ci", &[]),
    ])
}

fn paths(list: &[&str]) -> Vec<String> {
    list.iter().map(|p| (*p).to_string()).collect()
}

fn set_of(selection: &Selection) -> Vec<String> {
    selection.names().expect("a package set, not a full run")
}

#[test]
fn a_change_to_the_base_selects_everything_downstream_and_nothing_else() {
    let selection = select(&paths(&["crates/core/a/src/lib.rs"]), &sample(), &[], &[]);
    assert_eq!(set_of(&selection), ["a", "b", "c", "d", "f"]);
}

#[test]
fn dev_and_build_edges_count() {
    let ws = sample();
    let c = select(&paths(&["crates/services/c/tests/t.rs"]), &ws, &[], &[]);
    assert_eq!(set_of(&c), ["c", "f"], "f has a dev edge on c");
    let d = select(&paths(&["crates/framework/d/build.rs"]), &ws, &[], &[]);
    assert_eq!(set_of(&d), ["d"]);
    let a = select(&paths(&["crates/core/a/src/lib.rs"]), &ws, &[], &[]);
    assert!(a.contains("d"), "d has a build edge on a");
}

#[test]
fn a_leaf_selects_only_itself() {
    let ws = sample();
    let f = select(&paths(&["examples/f/src/main.rs"]), &ws, &[], &[]);
    assert_eq!(set_of(&f), ["f"]);
    let e = select(&paths(&["crates/framework/e/src/lib.rs"]), &ws, &[], &[]);
    assert_eq!(set_of(&e), ["e"]);
}

#[test]
fn reasons_name_the_nearest_member() {
    let selection = select(&paths(&["crates/core/a/src/lib.rs"]), &sample(), &[], &[]);
    let lines = selection.explain();
    assert_eq!(lines[0], "a: changed (crates/core/a/src/lib.rs)");
    assert_eq!(lines[1], "b: depends on a");
    assert_eq!(lines[2], "c: depends on b");
    assert_eq!(lines[3], "d: depends on a");
    assert_eq!(lines[4], "f: depends on c");
}

#[test]
fn documents_select_nothing_unless_a_package_declares_them() {
    let ws = sample();
    let docs = select(
        &paths(&["docs/modules/a.md", "README.md", "CLAUDE.md"]),
        &ws,
        &[],
        &[],
    );
    assert_eq!(set_of(&docs), Vec::<String>::new());
    let extras = [ExtraInput {
        package: "c".into(),
        glob: "docs/reference/*.md".into(),
        tests_only: false,
    }];
    let read = select(&paths(&["docs/reference/table.md"]), &ws, &extras, &[]);
    assert_eq!(set_of(&read), ["c", "f"]);
    assert!(read.explain()[0].contains("declared extra input"));
    let other = select(&paths(&["docs/modules/a.md"]), &ws, &extras, &[]);
    assert_eq!(set_of(&other), Vec::<String>::new());
}

#[test]
fn an_extra_input_inside_another_package_still_selects_its_reader() {
    let extras = [ExtraInput {
        package: "e".into(),
        glob: "crates/*/*/src/lib.rs".into(),
        tests_only: false,
    }];
    let selection = select(
        &paths(&["crates/core/a/src/lib.rs"]),
        &sample(),
        &extras,
        &[],
    );
    assert!(selection.contains("e"));
    assert!(selection.contains("a"));
}

#[test]
fn what_can_change_every_build_forces_a_full_run() {
    let ws = sample();
    for path in [
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        ".cargo/config.toml",
        ".github/workflows/ci.yml",
        "scripts/ci.ps1",
        "scripts/bench-baseline.json",
        "clippy.toml",
        "rustfmt.toml",
        "crates/tools/atlas-ci/src/run.rs",
        "brand-new-folder/file.txt",
        "somefile.rs",
    ] {
        let selection = select(&paths(&["crates/core/a/src/lib.rs", path]), &ws, &[], &[]);
        assert!(selection.is_full(), "{path} must force a full run");
        assert!(
            selection.explain().iter().any(|l| l.contains(path)),
            "{path}"
        );
    }
}

#[test]
fn an_extra_input_naming_a_missing_package_fails_closed() {
    let extras = [ExtraInput {
        package: "ghost".into(),
        glob: "docs/**".into(),
        tests_only: false,
    }];
    let selection = select(&paths(&["docs/x.md"]), &sample(), &extras, &[]);
    assert!(selection.is_full());
}

fn tests_read(package: &str, glob: &str) -> ExtraInput {
    ExtraInput {
        package: package.into(),
        glob: glob.into(),
        tests_only: true,
    }
}

/// Only c's own tests read the documents: nothing compiled into c changes, so f (a dependent of c)
/// is not selected for them (a docs edit selected four tool crates through atlas-mcp, 2026-12-01).
#[test]
fn an_input_only_the_tests_read_selects_its_reader_without_its_dependents() {
    let ws = sample();
    let extras = [tests_read("c", "docs/reference/*.md")];
    let read = select(&paths(&["docs/reference/table.md"]), &ws, &extras, &[]);
    assert_eq!(set_of(&read), ["c"]);
    assert_eq!(
        read.explain(),
        ["c: reads docs/reference/table.md (declared extra input of its tests)"]
    );
}

#[test]
fn a_reader_of_tests_only_inputs_still_pulls_its_dependents_when_its_code_changes() {
    let ws = sample();
    let extras = [tests_read("c", "docs/reference/*.md")];
    let both = select(
        &paths(&["docs/reference/table.md", "crates/services/c/src/lib.rs"]),
        &ws,
        &extras,
        &[],
    );
    assert_eq!(set_of(&both), ["c", "f"]);
    // the order of the paths does not matter
    let reversed = select(
        &paths(&["crates/services/c/src/lib.rs", "docs/reference/table.md"]),
        &ws,
        &extras,
        &[],
    );
    assert_eq!(set_of(&reversed), ["c", "f"]);
    // a change below c reaches c and so f
    let below = select(
        &paths(&["docs/reference/table.md", "crates/platform/b/src/lib.rs"]),
        &ws,
        &extras,
        &[],
    );
    assert_eq!(set_of(&below), ["b", "c", "f"]);
}

#[test]
fn a_tests_only_input_and_a_full_input_of_the_same_file_close_over_the_dependents() {
    let ws = sample();
    let extras = [
        tests_read("c", "docs/reference/*.md"),
        ExtraInput {
            package: "c".into(),
            glob: "docs/reference/built.md".into(),
            tests_only: false,
        },
    ];
    let built = select(&paths(&["docs/reference/built.md"]), &ws, &extras, &[]);
    assert_eq!(set_of(&built), ["c", "f"]);
    let other = select(&paths(&["docs/reference/table.md"]), &ws, &extras, &[]);
    assert_eq!(set_of(&other), ["c"]);
}

#[test]
fn a_drafted_package_still_pulls_its_dependents() {
    let ws = sample();
    let extras = [tests_read("c", "docs/reference/*.md")];
    let selection = select(
        &paths(&["docs/reference/table.md"]),
        &ws,
        &extras,
        &paths(&["c"]),
    );
    assert_eq!(set_of(&selection), ["c", "f"]);
}

#[test]
fn a_tests_only_input_of_a_missing_package_fails_closed() {
    let extras = [tests_read("ghost", "docs/**")];
    assert!(select(&paths(&["docs/x.md"]), &sample(), &extras, &[]).is_full());
}

#[test]
fn the_previous_failure_is_drafted_in() {
    let selection = select(
        &paths(&["examples/f/src/main.rs"]),
        &sample(),
        &[],
        &paths(&["e", "no-such-package"]),
    );
    assert_eq!(set_of(&selection), ["e", "f"]);
    assert!(selection
        .explain()
        .contains(&"e: failed in the previous run".to_string()));
}

#[test]
fn classification_places_each_kind_of_path() {
    let ws = sample();
    assert_eq!(
        classify("crates/core/a/src/x.rs", &ws),
        Touch::Package("a".into())
    );
    assert_eq!(
        classify("crates/core/a/Cargo.toml", &ws),
        Touch::Package("a".into())
    );
    assert_eq!(classify("docs/ROADMAP.md", &ws), Touch::Document);
    assert_eq!(classify("LICENSE.md", &ws), Touch::Document);
    assert!(matches!(classify("LICENSE-MIT", &ws), Touch::Full(_)));
    assert!(matches!(
        classify("crates/core/zz/src/x.rs", &ws),
        Touch::Full(_)
    ));
    // a folder name that only starts like a package folder is not inside it
    assert!(matches!(
        classify("crates/core/a-extra/x.rs", &ws),
        Touch::Full(_)
    ));
}

#[test]
fn a_deleted_package_folder_is_unknown_and_so_full() {
    let ws = Workspace::from_packages(&[pkg("b", "crates/platform/b", &[])]);
    assert!(select(&paths(&["crates/core/a/src/lib.rs"]), &ws, &[], &[]).is_full());
}

#[test]
fn contains_any_and_names() {
    let selection = select(
        &paths(&["crates/framework/e/src/lib.rs"]),
        &sample(),
        &[],
        &[],
    );
    assert!(selection.contains_any(&["x", "e"]));
    assert!(!selection.contains_any(&["a", "b"]));
    let full = Selection::Full(vec!["r".into()]);
    assert!(full.contains("anything") && full.names().is_none());
}

/// The same question answered the slow way, by repeating until nothing is added, on the real
/// workspace: a change to the base crate must select every crate that depends on it, directly or
/// through any chain.
#[test]
fn on_the_real_workspace_a_change_to_atlas_math_selects_everything_downstream() {
    let repo = crate::test_support::real_repo();
    let packages = crate::layers::load_packages(&repo).unwrap();
    let ws = Workspace::from_packages(&packages);
    let selection = select(
        &paths(&["crates/core/atlas-math/src/lib.rs"]),
        &ws,
        &[],
        &[],
    );

    let mut expected: BTreeSet<String> = ["atlas-math".to_string()].into();
    loop {
        let before = expected.len();
        for p in &ws.pkgs {
            if p.deps.iter().any(|d| expected.contains(d)) {
                expected.insert(p.name.clone());
            }
        }
        if expected.len() == before {
            break;
        }
    }
    let selected: BTreeSet<String> = set_of(&selection).into_iter().collect();
    assert_eq!(selected, expected);
    assert!(expected.len() > 5, "the base crate has many dependents");
    // a leaf of the graph does not drag the base along
    let leaf = select(
        &paths(&["examples/headless-sim/src/main.rs"]),
        &ws,
        &[],
        &[],
    );
    assert!(!leaf.contains("atlas-math"));
}

#[test]
fn a_change_to_any_crate_of_the_ci_tool_forces_a_full_run() {
    let ws = Workspace::from_packages(&[
        pkg("a", "crates/core/a", &[]),
        pkg(
            "atlas-ci",
            "crates/tools/atlas-ci",
            &[("atlas-ci-core", None)],
        ),
        pkg("atlas-ci-core", "crates/tools/atlas-ci-core", &[]),
        pkg("atlas-ci-checks", "crates/tools/atlas-ci-checks", &[]),
        pkg("atlas-cli", "crates/tools/atlas-cli", &[]),
    ]);
    for path in [
        "crates/tools/atlas-ci/src/run.rs",
        "crates/tools/atlas-ci-core/src/repo.rs",
        "crates/tools/atlas-ci-checks/src/docs.rs",
    ] {
        match classify(path, &ws) {
            Touch::Full(reason) => assert!(reason.contains("the CI code itself"), "{path}"),
            other => panic!("{path}: {other:?}"),
        }
    }
    assert_eq!(
        classify("crates/tools/atlas-cli/src/lib.rs", &ws),
        Touch::Package("atlas-cli".to_string())
    );
}

#[test]
fn the_ci_folders_are_full_by_their_own_rule_not_only_as_unknown_paths() {
    let ws = sample();
    for path in [
        ".cargo/config.toml",
        ".github/workflows/ci.yml",
        "scripts/ci.ps1",
    ] {
        match classify(path, &ws) {
            Touch::Full(reason) => {
                assert!(reason.contains("affects the whole CI"), "{path}: {reason}");
            }
            other => panic!("{path}: {other:?}"),
        }
    }
}

#[test]
fn scripts_data_files_select_t0_only() {
    let ws = sample();
    for path in [
        "scripts/content-loss-allowed.txt",
        "scripts/ci-extra-inputs.txt",
        "scripts/README.md",
        "scripts/merge.py",
        "scripts/test_merge.py",
    ] {
        let selection = select(&paths(&[path]), &ws, &[], &[]);
        assert_eq!(set_of(&selection), Vec::<String>::new(), "{path}");
    }
    // Other script files still change the CI itself.
    for path in [
        "scripts/ci.sh",
        "scripts/res.py.bak",
        "scripts/fixtures/x.txt",
    ] {
        assert!(select(&paths(&[path]), &ws, &[], &[]).is_full(), "{path}");
    }
}

#[test]
fn a_sample_change_selects_its_readers() {
    let ws = sample();
    let extras = [
        ExtraInput {
            package: "c".into(),
            glob: "samples/lab/**".into(),
            tests_only: true,
        },
        ExtraInput {
            package: "e".into(),
            glob: "samples/lab/scenes/*.atl".into(),
            tests_only: true,
        },
    ];
    let scene = select(&paths(&["samples/lab/scenes/a.atl"]), &ws, &extras, &[]);
    assert_eq!(set_of(&scene), ["c", "e"]);
    let model = select(&paths(&["samples/lab/models/m.glb"]), &ws, &extras, &[]);
    assert_eq!(set_of(&model), ["c"]);
    // A sample nobody declares stays a full run, and the reason says how to place it.
    let other = select(&paths(&["samples/other/x.atl"]), &ws, &extras, &[]);
    assert!(other.is_full());
    assert!(
        other.explain()[0].contains("scripts/ci-extra-inputs.txt"),
        "{:?}",
        other.explain()
    );
}

/// The shape of the real graph: the CI tool depends on an engine crate through its JSON reader,
/// and that crate on a base crate.
fn with_the_ci() -> Workspace {
    let ci = |name: &str, deps| pkg(name, &format!("crates/tools/{name}"), deps);
    Workspace::from_packages(&[
        pkg("atlas-core", "crates/core/atlas-core", &[]),
        pkg("atlas-ecs", "crates/core/atlas-ecs", &[]),
        pkg("atlas-format", "crates/framework/atlas-format", &[]),
        pkg("atlas-scene", "crates/framework/atlas-scene", &[]),
        pkg(
            "atlas-save",
            "crates/services/atlas-save",
            &[
                ("atlas-core", None),
                ("atlas-ecs", None),
                ("atlas-format", None),
                ("atlas-scene", None),
            ],
        ),
        ci("atlas-mcp", &[("atlas-save", None)]),
        ci("atlas-ci-core", &[("atlas-mcp", None)]),
        ci("atlas-ci-checks", &[("atlas-ci-core", None)]),
        ci("atlas-ci", &[("atlas-ci-checks", None)]),
    ])
}

const CI: [&str; 3] = ["atlas-ci", "atlas-ci-checks", "atlas-ci-core"];

/// The CI crates among the packages to test.
fn tested_ci(selection: &Selection) -> Vec<String> {
    let mut names = set_of(&selection.tested());
    names.retain(|n| CI.contains(&n.as_str()));
    names
}

const SAVE: &str = "crates/services/atlas-save/src/lib.rs";

/// WF-24: 29 of 32 targeted T1 runs tested the CI tool only because it depends on `atlas-mcp`.
#[test]
fn an_engine_change_leaves_the_ci_tests_to_t2() {
    let selection = select(&paths(&[SAVE]), &with_the_ci(), &[], &[]);
    assert!(CI.iter().all(|n| selection.contains(n)), "still selected");
    assert_eq!(set_of(&selection.tested()), ["atlas-mcp", "atlas-save"]);
    let lines = selection.explain();
    assert_eq!(
        lines[0],
        "atlas-ci: depends on atlas-ci-checks (its tests are left to T2)"
    );
    assert_eq!(lines[3], "atlas-mcp: depends on atlas-save");
}

#[test]
fn a_base_crate_change_tests_the_ci_crates() {
    let ws = with_the_ci();
    for path in [
        "crates/core/atlas-core/src/lib.rs",
        "crates/core/atlas-ecs/src/lib.rs",
        "crates/framework/atlas-format/src/lib.rs",
        "crates/framework/atlas-scene/src/lib.rs",
    ] {
        let selection = select(&paths(&[SAVE, path]), &ws, &[], &[]);
        assert_eq!(tested_ci(&selection), CI, "{path}");
        assert!(!selection.explain()[0].contains("left to T2"));
    }
    // A base crate that is only reached by the change is not a change to it.
    let mut above = ws;
    let pkgs = &mut above.pkgs;
    let core = pkgs.iter_mut().find(|p| p.name == "atlas-core").unwrap();
    core.deps.insert("atlas-math".to_string());
    pkgs.push(crate::select::Pkg {
        name: "atlas-math".to_string(),
        dir: "crates/core/atlas-math".to_string(),
        deps: BTreeSet::new(),
    });
    let math = paths(&["crates/core/atlas-math/src/lib.rs"]);
    let reached = select(&math, &above, &[], &[]);
    assert!(reached.contains("atlas-core") && reached.contains("atlas-ci"));
    assert_eq!(tested_ci(&reached), Vec::<String>::new());
}

/// Everything the CI is made of or runs with gives a full run, whose tests are of every package.
#[test]
fn a_ci_change_a_workflow_or_a_build_file_tests_the_ci_crates() {
    for path in [
        "crates/tools/atlas-ci/src/run.rs",
        "crates/tools/atlas-ci-core/src/select.rs",
        "crates/tools/atlas-ci-checks/Cargo.toml",
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        "clippy.toml",
        "rustfmt.toml",
        "deny.toml",
        ".cargo/config.toml",
        ".github/workflows/ci.yml",
        ".githooks/pre-push",
        "scripts/ci.sh",
        "scripts/tools.toml",
        "scripts/bench-baseline.json",
        "a-new-folder/x.txt",
    ] {
        let selection = select(&paths(&[SAVE, path]), &with_the_ci(), &[], &[]);
        assert!(selection.tested().is_full(), "{path}");
    }
}

#[test]
fn a_lock_change_placed_on_packages_tests_the_ci_crates_it_reaches() {
    let found = [("atlas-save".to_string(), "serde".to_string())];
    let selection = crate::select::select_with(
        &paths(&["Cargo.lock"]),
        &with_the_ci(),
        &[],
        &[],
        Some(&Ok(found.into())),
    );
    assert_eq!(tested_ci(&selection), CI);
}

#[test]
fn a_file_the_ci_tests_read_tests_them() {
    let extras = [tests_read("atlas-ci", "docs/reference/formats.toml")];
    let read = "docs/reference/formats.toml";
    // Alone, and with a change the CI also depends on: its own reason wins.
    for changed in [paths(&[read]), paths(&[SAVE, read])] {
        let selection = select(&changed, &with_the_ci(), &extras, &[]);
        assert_eq!(tested_ci(&selection), ["atlas-ci"], "{changed:?}");
    }
}

/// A failed run drafts every package it selected, not the failing ones (8 of the 32 runs).
#[test]
fn a_failed_run_does_not_draft_the_ci_tests() {
    let drafted = paths(&["atlas-ci", "atlas-ci-core", "atlas-mcp", "atlas-scene"]);
    let selection = select(&paths(&[SAVE]), &with_the_ci(), &[], &drafted);
    assert!(CI.iter().all(|n| selection.contains(n)));
    assert_eq!(tested_ci(&selection), Vec::<String>::new());
    assert!(selection.tested().contains("atlas-scene"));
}

/// The declarations of the real tree: a file outside the CI crates that one of their tests reads
/// is declared, or gives a full run.
#[test]
fn the_files_the_ci_tests_read_are_declared_in_the_real_tree() {
    let repo = crate::test_support::real_repo();
    let ws = Workspace::from_packages(&crate::layers::load_packages(&repo).unwrap());
    let extras = crate::inputs::load(&repo).unwrap();
    let manifest = "crates/services/atlas-audio/Cargo.toml";
    for (path, reader) in [
        ("docs/plans/worker-brief.md", "atlas-ci"),
        ("docs/reference/formats.toml", "atlas-ci-checks"),
        ("crates/tools/atlas-explain/tests/pages_cli.rs", "atlas-ci"),
        (manifest, "atlas-ci"),
        (manifest, "atlas-ci-core"),
        (manifest, "atlas-ci-checks"),
    ] {
        let selection = select(&paths(&[path]), &ws, &extras, &[]);
        assert!(selection.tested().contains(reader), "{path}: {reader}");
    }
    let physics = paths(&["crates/services/atlas-physics/src/lib.rs"]);
    let selection = select(&physics, &ws, &extras, &[]);
    assert!(selection.contains("atlas-ci"), "the CI depends on it");
    assert_eq!(tested_ci(&selection), Vec::<String>::new());
}
