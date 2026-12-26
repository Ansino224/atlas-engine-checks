use crate::changes::{changed_paths, merge_base, parse_names};
use crate::test_support::{git, Fixture};

#[test]
fn names_are_split_on_nul_sorted_and_made_distinct() {
    let bytes = b"b/x.rs\0a\\y.rs\0b/x.rs\0\0";
    assert_eq!(parse_names(bytes), ["a/y.rs", "b/x.rs"]);
    assert!(parse_names(b"").is_empty());
}

#[test]
fn non_ascii_names_survive() {
    let names = parse_names("docs/caf\u{e9}.md\0".as_bytes()); // lang-ignore
    assert_eq!(names, ["docs/caf\u{e9}.md"]); // lang-ignore
}

fn repository() -> Fixture {
    Fixture::git_copy(
        "changes",
        &[
            ("keep.rs", "one\n"),
            ("old/name.rs", "moved\n"),
            ("gone.rs", "bye\n"),
        ],
        Some("work"),
    )
}

#[test]
fn committed_staged_unstaged_and_untracked_changes_all_count() {
    let dir = repository();
    let root = dir.root();
    dir.write("committed.rs", b"c\n");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "c"]);
    dir.write("keep.rs", b"two\n"); // unstaged edit of a tracked file
    dir.write("staged.rs", b"s\n");
    git(root, &["add", "staged.rs"]);
    dir.write("untracked.rs", b"u\n");
    let paths = changed_paths(root, None).unwrap();
    assert_eq!(
        paths,
        ["committed.rs", "keep.rs", "staged.rs", "untracked.rs"]
    );
}

#[test]
fn a_move_counts_as_the_old_and_the_new_path_and_a_deletion_counts() {
    let dir = repository();
    let root = dir.root();
    std::fs::create_dir_all(root.join("new")).unwrap();
    std::fs::rename(root.join("old/name.rs"), root.join("new/name.rs")).unwrap();
    std::fs::remove_file(root.join("gone.rs")).unwrap();
    git(root, &["add", "-A"]);
    let paths = changed_paths(root, None).unwrap();
    assert_eq!(paths, ["gone.rs", "new/name.rs", "old/name.rs"]);
}

#[test]
fn a_clean_branch_has_no_changes() {
    let dir = repository();
    assert!(changed_paths(dir.root(), None).unwrap().is_empty());
}

#[test]
fn the_base_can_be_named() {
    let dir = repository();
    let root = dir.root();
    dir.write("late.rs", b"l\n");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "late"]);
    let paths = changed_paths(root, Some("HEAD~1")).unwrap();
    assert_eq!(paths, ["late.rs"]);
    assert!(merge_base(root, Some("no-such-branch")).is_err());
}

#[test]
fn without_a_repository_or_a_base_the_answer_is_an_error_not_an_empty_set() {
    let dir = Fixture::new().with("a.rs", "x\n");
    assert!(changed_paths(dir.root(), None).is_err());
    let lonely = Fixture::new().with("a.rs", "x\n");
    git(lonely.root(), &["init", "-q", "-b", "side"]);
    git(lonely.root(), &["add", "-A"]);
    git(lonely.root(), &["commit", "-q", "-m", "x"]);
    assert!(
        changed_paths(lonely.root(), None).is_err(),
        "no main branch"
    );
}
