use crate::repo::{is_test_file, Repo};
use crate::test_support::Fixture;

#[test]
fn files_come_back_sorted_with_forward_slashes() {
    let fixture = Fixture::new()
        .with("crates/b/src/lib.rs", "")
        .with("crates/a/src/z.rs", "")
        .with("crates/a/src/a.rs", "")
        .with("docs/x.md", "");
    let files = fixture.repo().files(&["crates", "docs"]);
    assert_eq!(
        files,
        [
            "crates/a/src/a.rs",
            "crates/a/src/z.rs",
            "crates/b/src/lib.rs",
            "docs/x.md"
        ]
    );
}

#[test]
fn target_git_and_worktrees_are_skipped_at_any_depth() {
    let fixture = Fixture::new()
        .with("crates/a/target/debug/x.rs", "")
        .with("crates/a/.git/config", "")
        .with("crates/.worktrees/other/lib.rs", "")
        .with("crates/a/src/lib.rs", "");
    assert_eq!(fixture.repo().files(&["crates"]), ["crates/a/src/lib.rs"]);
}

#[test]
fn a_skipped_name_is_only_skipped_as_a_whole_folder_name() {
    let fixture = Fixture::new()
        .with("crates/targets/a.rs", "")
        .with("crates/my-target/b.rs", "");
    assert_eq!(
        fixture.repo().files(&["crates"]),
        ["crates/my-target/b.rs", "crates/targets/a.rs"]
    );
}

#[test]
fn a_single_file_entry_is_returned_and_a_missing_one_is_ignored() {
    let fixture = Fixture::new().with("CLAUDE.md", "x");
    assert_eq!(
        fixture
            .repo()
            .files(&["CLAUDE.md", "CONTRIBUTING.md", "nothing"]),
        ["CLAUDE.md"]
    );
}

#[test]
fn overlapping_entries_do_not_repeat_files() {
    let fixture = Fixture::new().with("docs/a.md", "");
    assert_eq!(fixture.repo().files(&["docs", "docs/a.md"]), ["docs/a.md"]);
}

#[test]
fn extension_filter_keeps_only_listed_extensions() {
    let fixture = Fixture::new()
        .with("d/a.rs", "")
        .with("d/b.md", "")
        .with("d/c.toml", "")
        .with("d/rs", "")
        .with("d/e.rs.bak", "");
    assert_eq!(
        fixture.repo().files_with_extension(&["d"], &["rs", "toml"]),
        ["d/a.rs", "d/c.toml"]
    );
}

#[test]
fn read_text_drops_a_byte_order_mark_and_survives_bad_utf8() {
    let fixture = Fixture::new();
    fixture.write("bom.txt", b"\xEF\xBB\xBFhello");
    fixture.write("bad.txt", b"a\xFFb");
    let repo = fixture.repo();
    assert_eq!(repo.read_text("bom.txt").unwrap(), "hello");
    assert_eq!(repo.read_text("bad.txt").unwrap(), "a\u{fffd}b");
}

#[test]
fn read_text_of_a_missing_file_names_the_path() {
    let fixture = Fixture::new();
    let error = fixture.repo().read_text("nope/x.txt").unwrap_err();
    assert!(error.contains("nope/x.txt"), "{error}");
}

#[test]
fn exists_and_is_file_tell_files_from_folders() {
    let fixture = Fixture::new().with("d/a.txt", "x");
    let repo = fixture.repo();
    assert!(repo.exists("d"));
    assert!(!repo.is_file("d"));
    assert!(repo.is_file("d/a.txt"));
    assert!(!repo.exists("d/b.txt"));
}

#[test]
fn find_root_walks_up_to_the_workspace_manifest() {
    let fixture = Fixture::new()
        .with("Cargo.toml", "[workspace]\nmembers = []\n")
        .with("crates/a/Cargo.toml", "[package]\nname = \"a\"\n")
        .with("crates/a/src/lib.rs", "");
    let found = Repo::find_root(&fixture.root().join("crates").join("a").join("src"));
    assert_eq!(found.as_deref(), Some(fixture.root()));
}

#[test]
fn find_root_skips_a_package_manifest_without_a_workspace_table() {
    let fixture = Fixture::new().with("Cargo.toml", "[package]\nname = \"a\"\n");
    let found = Repo::find_root(fixture.root());
    assert_ne!(found.as_deref(), Some(fixture.root()));
}

#[test]
fn test_files_are_recognised_by_name_and_folder() {
    assert!(is_test_file("crates/a/src/tests.rs"));
    assert!(is_test_file("crates/a/src/x_tests.rs"));
    assert!(is_test_file("crates/a/tests/it.rs"));
    assert!(is_test_file("crates/a/benches/b.rs"));
    assert!(!is_test_file("crates/a/src/lib.rs"));
    assert!(!is_test_file("crates/a/src/contests.rs"));
    assert!(!is_test_file("crates/a/src/tests_helper.rs"));
    assert!(!is_test_file("crates/tests_of_a/src/lib.rs"));
}
