use crate::formats::run;
use crate::test_support::{real_repo, Fixture};

const REGISTRY: &str = "docs/reference/formats.toml";
const CRATE: &str = "crates/framework/atlas-thing";

fn entry(extra: &str) -> String {
    format!(
        "[[format]]\nname = \"thing\"\ncrate = \"{CRATE}\"\nversion_file = \"src/lib.rs\"\nversion_const = \"VERSION\"\ntest = \"old_thing_fixtures_load\"\n{extra}"
    )
}

fn fixture(registry: &str, version: &str, fixtures: &[(&str, &str)]) -> Fixture {
    let mut f = Fixture::new()
        .with(REGISTRY, registry)
        .with(
            &format!("{CRATE}/src/lib.rs"),
            &format!("// fixed: a test\n{version}\n"),
        )
        .with(
            &format!("{CRATE}/tests/formats.rs"),
            "#[test]\nfn old_thing_fixtures_load() {}\n",
        );
    for (name, text) in fixtures {
        f = f.with(
            &format!("{CRATE}/tests/fixtures/formats/thing/{name}"),
            text,
        );
    }
    f
}

fn lines(f: &Fixture) -> Vec<String> {
    run(&f.repo(), &[]).unwrap().lines().to_vec()
}

fn failed(f: &Fixture) -> bool {
    run(&f.repo(), &[]).unwrap().failed()
}

#[test]
fn a_registry_with_a_fixture_per_version_passes() {
    let f = fixture(
        &entry("files = [\"v1/a.atl\", \"v2/a.atl\"]\n"),
        "const VERSION: u16 = 2; // fixed: layout",
        &[
            ("v1/a.atl", "//! atlas thing 1\n{}\n"),
            ("v2/a.atl", "//! atlas thing 2\n{}\n"),
        ],
    );
    assert!(!failed(&f), "{:?}", lines(&f));
}

#[test]
fn a_version_bump_without_a_fixture_fails_the_check() {
    let f = fixture(
        &entry("files = [\"v1/a.atl\"]\n"),
        "pub const VERSION: u32 = 2;",
        &[("v1/a.atl", "//! atlas thing 1\n{}\n")],
    );
    let found = lines(&f);
    assert!(failed(&f));
    assert!(
        found
            .iter()
            .any(|l| l.contains("thing") && l.contains("version 2") && l.contains("no fixture")),
        "{found:?}"
    );
}

#[test]
fn a_deleted_fixture_fails_the_check() {
    let f = fixture(
        &entry("files = [\"v1/a.atl\", \"v1/b.atl\"]\n"),
        "const VERSION: u32 = 1;",
        &[("v1/a.atl", "//! atlas thing 1\n{}\n")],
    );
    let found = lines(&f);
    assert!(failed(&f));
    assert!(
        found
            .iter()
            .any(|l| l.contains("v1/b.atl") && l.contains("missing")),
        "{found:?}"
    );
}

#[test]
fn a_fixture_that_is_not_registered_fails() {
    let f = fixture(
        &entry("files = [\"v1/a.atl\"]\n"),
        "const VERSION: u32 = 1;",
        &[
            ("v1/a.atl", "//! atlas thing 1\n{}\n"),
            ("v1/extra.atl", "//! atlas thing 1\n{}\n"),
        ],
    );
    let found = lines(&f);
    assert!(failed(&f));
    assert!(
        found
            .iter()
            .any(|l| l.contains("v1/extra.atl") && l.contains("not in the registry")),
        "{found:?}"
    );
}

#[test]
fn the_loading_test_must_exist() {
    let f = fixture(
        &entry("files = [\"v1/a.atl\"]\n").replace("old_thing_fixtures_load", "old_other_load"),
        "const VERSION: u32 = 1;",
        &[("v1/a.atl", "//! atlas thing 1\n{}\n")],
    );
    let found = lines(&f);
    assert!(failed(&f));
    assert!(
        found
            .iter()
            .any(|l| l.contains("old_other_load") && l.contains("no test")),
        "{found:?}"
    );
}

#[test]
fn a_fixture_header_must_match_its_folder() {
    let f = fixture(
        &entry("files = [\"v1/a.atl\"]\n"),
        "const VERSION: u32 = 1;",
        &[("v1/a.atl", "//! atlas thing 2\n{}\n")],
    );
    let found = lines(&f);
    assert!(failed(&f));
    assert!(
        found
            .iter()
            .any(|l| l.contains("v1/a.atl") && l.contains("header")),
        "{found:?}"
    );
}

#[test]
fn the_header_check_can_be_turned_off_for_binary_and_text_forms() {
    let f = fixture(
        &entry("header = false\nfiles = [\"v1/a.bin\"]\n"),
        "const VERSION: u32 = 1;",
        &[("v1/a.bin", "not a header")],
    );
    assert!(!failed(&f), "{:?}", lines(&f));
}

#[test]
fn only_versions_from_the_oldest_readable_need_a_fixture() {
    let registry = entry("oldest = 4\nfiles = [\"v4/a.atl\", \"v5/a.atl\"]\n");
    let both = [
        ("v4/a.atl", "//! atlas thing 4\n"),
        ("v5/a.atl", "//! atlas thing 5\n"),
    ];
    assert!(!failed(&fixture(
        &registry,
        "pub const VERSION: u32 = 5;",
        &both
    )));
    let registry = entry("oldest = 4\nfiles = [\"v5/a.atl\"]\n");
    assert!(failed(&fixture(
        &registry,
        "pub const VERSION: u32 = 5;",
        &both[1..]
    )));
}

#[test]
fn a_literal_version_is_used_when_the_format_has_no_constant() {
    let registry = "[[format]]\nname = \"thing\"\ncrate = \"crates/framework/atlas-thing\"\nversion = 1\ntest = \"old_thing_fixtures_load\"\nfiles = [\"v1/a.atl\"]\n";
    let f = fixture(registry, "", &[("v1/a.atl", "//! atlas thing 1\n{}\n")]);
    assert!(!failed(&f), "{:?}", lines(&f));
    let registry = registry.replace("version = 1", "version = 2");
    assert!(failed(&fixture(
        &registry,
        "",
        &[("v1/a.atl", "//! atlas thing 1\n{}\n")]
    )));
}

#[test]
fn a_constant_that_cannot_be_found_fails() {
    let f = fixture(
        &entry("files = [\"v1/a.atl\"]\n"),
        "const OTHER: u32 = 1;",
        &[("v1/a.atl", "//! atlas thing 1\n{}\n")],
    );
    let found = lines(&f);
    assert!(failed(&f));
    assert!(
        found
            .iter()
            .any(|l| l.contains("VERSION") && l.contains("not found")),
        "{found:?}"
    );
}

#[test]
fn an_entry_without_a_name_or_a_version_source_fails() {
    let f = fixture("[[format]]\ncrate = \"x\"\n", "", &[]);
    assert!(failed(&f));
}

#[test]
fn a_missing_registry_cannot_run() {
    assert!(run(&Fixture::new().repo(), &[]).is_err());
}

#[test]
fn the_real_registry_passes() {
    let report = run(&real_repo(), &[]).unwrap();
    assert!(!report.failed(), "{:?}", report.lines());
}
