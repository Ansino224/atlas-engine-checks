use crate::exact_versions::run;
use crate::test_support::{real_repo, Fixture};

const GOOD_ROOT: &str = "[workspace]\nmembers = [\"crates/*/*\"]\n[workspace.dependencies]\natlas-core = { path = \"crates/core/atlas-core\" }\nglam = \"=0.30.10\"\ntracing-subscriber = { version = \"=0.3.23\", features = [\"fmt\"] }\n";

#[test]
fn pinned_path_and_workspace_entries_pass() {
    let fixture = Fixture::new().with("Cargo.toml", GOOD_ROOT).with(
        "crates/core/a/Cargo.toml",
        "[package]\nname = \"a\"\n[dependencies]\nglam.workspace = true\natlas-core = { workspace = true }\nx = { path = \"../x\" }\n[dev-dependencies]\nglam = { workspace = true }\n",
    );
    let report = run(&fixture.repo(), &[]).unwrap();
    assert!(!report.failed(), "{:?}", report.lines());
}

#[test]
fn a_floating_workspace_dependency_fails() {
    let root = format!("{GOOD_ROOT}serde = \"1.0\"\nrayon = {{ version = \"1\" }}\n");
    let fixture = Fixture::new().with("Cargo.toml", &root);
    let report = run(&fixture.repo(), &[]).unwrap();
    assert!(report.failed());
    assert!(report
        .lines()
        .contains(&"dependency without exact version: serde = \"1.0\"".to_string()));
    assert!(report
        .lines()
        .contains(&"dependency without exact version: rayon = { version = \"1\" }".to_string()));
}

#[test]
fn a_member_with_its_own_version_fails_and_names_the_manifest() {
    let fixture = Fixture::new().with("Cargo.toml", GOOD_ROOT).with(
        "examples/e/Cargo.toml",
        "[package]\nname = \"e\"\n[dependencies]\nglam = \"0.30\"\n[features]\nfoo = []\n",
    );
    let report = run(&fixture.repo(), &[]).unwrap();
    assert!(report.failed());
    assert_eq!(
        report.lines()[0],
        "dependency without exact version: examples/e/Cargo.toml: glam = \"0.30\""
    );
}

#[test]
fn sections_that_are_not_dependencies_are_ignored() {
    let fixture = Fixture::new().with("Cargo.toml", GOOD_ROOT).with(
        "crates/core/a/Cargo.toml",
        "[package]\nname = \"a\"\nversion = \"1\"\n[features]\ndefault = [\"x\"]\n",
    );
    assert!(!run(&fixture.repo(), &[]).unwrap().failed());
}

#[test]
fn manifests_at_the_wrong_depth_are_not_members() {
    let fixture = Fixture::new().with("Cargo.toml", GOOD_ROOT).with(
        "crates/core/a/deep/Cargo.toml",
        "[dependencies]\nx = \"1\"\n",
    );
    assert!(!run(&fixture.repo(), &[]).unwrap().failed());
}

#[test]
fn a_missing_root_manifest_cannot_run() {
    let fixture = Fixture::new();
    assert!(run(&fixture.repo(), &[]).is_err());
}

#[test]
fn the_real_repository_passes() {
    let report = run(&real_repo(), &[]).unwrap();
    assert!(!report.failed(), "{:?}", report.lines());
}
