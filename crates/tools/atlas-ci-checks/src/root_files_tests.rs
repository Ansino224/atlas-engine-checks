use std::process::Command;

use crate::root_files::{allowed, check, outside};
use crate::test_support::Fixture;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn the_allowlist_holds_the_manifests_the_policy_files_and_the_project_folders() {
    for name in [
        "Cargo.toml",
        "Cargo.lock",
        "README.md",
        "CHANGELOG.md",
        "CLAUDE.md",
        "CODE_OF_CONDUCT.md",
        "CONTRIBUTING.md",
        "SECURITY.md",
        "LICENSE.md",
        "clippy.toml",
        "deny.toml",
        "rust-toolchain.toml",
        "rustfmt.toml",
        ".gitignore",
        ".graphifyignore",
        "crates",
        "docs",
        "examples",
        "samples",
        "scripts",
        "skills",
        "reference",
        "graphify-out",
        "target",
    ] {
        assert!(allowed(name), "{name} is allowed");
    }
    for name in [
        "shadow_tests.rs",
        "notes.md",
        "LICENSE",
        "LICENSE-",
        "LICENSE-MIT",
        "LICENSE-APACHE",
        "LICENSE.txt",
        "license.md",
        "license-mit",
        "Cargo.toml.bak",
        "src",
        "tmp",
        "",
    ] {
        assert!(!allowed(name), "{name} is not allowed");
    }
}

#[test]
fn only_the_top_level_name_of_a_path_is_judged_and_each_once() {
    let tracked = names(&[
        "Cargo.toml",
        "crates/a/src/lib.rs",
        "crates/a/shadow_tests.rs",
        "shadow_tests.rs",
        "junk/a.txt",
        "junk/b.txt",
        ".github/workflows/ci.yml",
        "docs/x.md",
    ]);
    assert_eq!(outside(&tracked), ["junk/", "shadow_tests.rs"]);
    assert!(outside(&names(&["README.md", ".claude/agents/a.md"])).is_empty());
}

#[test]
fn backslash_paths_are_split_like_slash_paths() {
    assert_eq!(outside(&names(&["stray\\a.txt"])), ["stray/"]);
}

fn git(fixture: &Fixture, args: &[&str]) -> bool {
    Command::new("git")
        .args(args)
        .current_dir(fixture.root())
        .output()
        .is_ok_and(|o| o.status.success())
}

#[test]
fn a_tracked_stray_file_fails_with_its_name_and_an_untracked_one_does_not() {
    let fixture = Fixture::new()
        .with("Cargo.toml", "")
        .with("crates/a.rs", "")
        .with("shadow_tests.rs", "")
        .with("untracked.txt", "");
    if !git(&fixture, &["init", "-q"])
        || !git(
            &fixture,
            &["add", "Cargo.toml", "crates", "shadow_tests.rs"],
        )
    {
        return; // no git on this machine: the pure tests above cover the rule
    }
    let report = check(&fixture.repo()).unwrap();
    assert!(report.failed());
    assert_eq!(
        report.lines(),
        ["not allowed at the repository root: shadow_tests.rs"]
    );
    assert!(git(&fixture, &["rm", "-q", "--cached", "shadow_tests.rs"]));
    let report = check(&fixture.repo()).unwrap();
    assert!(!report.failed());
    assert_eq!(report.lines(), ["root files OK (2 tracked entries)"]);
}

#[test]
fn a_folder_that_is_not_a_git_checkout_is_an_error_not_a_pass() {
    let fixture = Fixture::new().with("Cargo.toml", "");
    // A temporary folder inside another checkout would see that one: only judge a lone folder.
    let inside_git = Command::new("git")
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(fixture.root())
        .output()
        .is_ok_and(|o| o.status.success());
    if !inside_git {
        assert!(check(&fixture.repo()).is_err());
    }
}
