//! Tests of the modification-time fast path of a snapshot.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::stat_table::{stat, StatTable};
use crate::testutil::Scratch;
use crate::{Hash, Repo};

fn set_age(path: &Path, seconds: u64) {
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(seconds))
        .unwrap();
}

/// Writes a file and gives it a settled modification time.
fn put(root: &Path, rel: &str, text: &str, age: u64) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    set_age(&path, age);
}

fn table_path(repo: &Repo) -> PathBuf {
    repo.store().root().join("stat.txt")
}

fn tree_hash(repo: &Repo, version: &Hash) -> Hash {
    repo.version(version).unwrap().tree
}

#[test]
fn a_second_snapshot_does_not_read_an_unchanged_settled_file() {
    let dir = Scratch::new();
    put(dir.path(), "a.txt", "alpha", 100);
    put(dir.path(), "sub/b.txt", "beta", 100);
    let repo = Repo::open(dir.path()).unwrap();
    repo.snapshot("one", "", 1).unwrap();
    assert_eq!(repo.reads(), 2, "the first snapshot reads everything");
    repo.snapshot("two", "", 2).unwrap();
    assert_eq!(repo.reads(), 2, "the second reads nothing");
}

#[test]
fn an_edited_file_with_a_new_time_is_read_again() {
    let dir = Scratch::new();
    put(dir.path(), "a.txt", "alpha", 100);
    put(dir.path(), "b.txt", "beta", 100);
    let repo = Repo::open(dir.path()).unwrap();
    let first = repo.snapshot("one", "", 1).unwrap();
    put(dir.path(), "a.txt", "ALPHA", 50);
    let second = repo.snapshot("two", "", 2).unwrap();
    assert_eq!(repo.reads(), 3, "only the edited file is read again");
    assert_eq!(repo.diff(&first, &second).unwrap().len(), 1);
    assert_eq!(
        repo.tree_of(&second).unwrap().get("a.txt"),
        Some(&Hash::of(b"ALPHA"))
    );
}

#[test]
fn a_file_modified_just_now_is_never_trusted() {
    let dir = Scratch::new();
    fs::write(dir.path().join("a.txt"), "alpha").unwrap();
    let repo = Repo::open(dir.path()).unwrap();
    repo.snapshot("one", "", 1).unwrap();
    repo.snapshot("two", "", 2).unwrap();
    assert_eq!(repo.reads(), 2, "a fresh file is read on every snapshot");
    let text = fs::read_to_string(table_path(&repo)).unwrap_or_default();
    assert!(!text.contains("a.txt"), "no row for an unsettled file");
}

#[test]
fn a_file_that_changes_size_is_read_again_even_with_the_old_time() {
    let dir = Scratch::new();
    put(dir.path(), "a.txt", "alpha", 100);
    let repo = Repo::open(dir.path()).unwrap();
    repo.snapshot("one", "", 1).unwrap();
    let path = dir.path().join("a.txt");
    let before = fs::metadata(&path).unwrap().modified().unwrap();
    fs::write(&path, "alpha and more").unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(before)
        .unwrap();
    let second = repo.snapshot("two", "", 2).unwrap();
    assert_eq!(repo.reads(), 2);
    assert_eq!(
        repo.tree_of(&second).unwrap().get("a.txt"),
        Some(&Hash::of(b"alpha and more"))
    );
}

#[test]
fn a_missing_object_forces_a_read() {
    let dir = Scratch::new();
    put(dir.path(), "a.txt", "alpha", 100);
    let repo = Repo::open(dir.path()).unwrap();
    repo.snapshot("one", "", 1).unwrap();
    let hash = Hash::of(b"alpha");
    repo.store().remove(&hash).unwrap();
    repo.snapshot("two", "", 2).unwrap();
    assert_eq!(repo.reads(), 2, "the file is read to store it again");
    assert!(repo.store().contains(&hash));
}

#[test]
fn a_damaged_table_is_ignored_and_the_snapshot_is_still_correct() {
    let dir = Scratch::new();
    put(dir.path(), "a.txt", "alpha", 100);
    let repo = Repo::open(dir.path()).unwrap();
    repo.snapshot("one", "", 1).unwrap();
    let path = table_path(&repo);
    let mut text = fs::read_to_string(&path).unwrap();
    text.push_str("broken line\n");
    fs::write(&path, text).unwrap();
    let second = repo.snapshot("two", "", 2).unwrap();
    assert_eq!(repo.reads(), 2, "the damaged table is discarded");
    assert_eq!(
        repo.tree_of(&second).unwrap().get("a.txt"),
        Some(&Hash::of(b"alpha"))
    );
    repo.snapshot("three", "", 3).unwrap();
    assert_eq!(repo.reads(), 2, "the table is rewritten whole");
}

#[test]
fn a_link_is_never_trusted() {
    let dir = Scratch::new();
    put(dir.path(), "a.txt", "alpha", 100);
    let link = dir.path().join("link.txt");
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(dir.path().join("a.txt"), &link).is_ok();
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(dir.path().join("a.txt"), &link).is_ok();
    #[cfg(not(any(unix, windows)))]
    let made = false;
    if made {
        let meta = fs::symlink_metadata(&link).unwrap();
        assert_eq!(stat(&meta), None, "a link has no trusted stat");
    }
    let meta = fs::symlink_metadata(dir.path().join("a.txt")).unwrap();
    assert!(stat(&meta).is_some(), "a regular file has one");
    let dir_meta = fs::symlink_metadata(dir.path()).unwrap();
    assert_eq!(stat(&dir_meta), None, "a folder has none");
}

#[test]
fn snapshot_hashes_are_identical_with_and_without_the_table() {
    let mine = Scratch::new();
    let other = Scratch::new();
    for root in [mine.path(), other.path()] {
        put(root, "a.txt", "alpha", 100);
        put(root, "deep/er/b.txt", "beta", 100);
        put(root, "c.txt", "", 100);
        fs::write(root.join("fresh.txt"), "now").unwrap();
    }
    let plain = Repo::open(other.path()).unwrap();
    let expected = plain.snapshot("s", "n", 7).unwrap();
    let repo = Repo::open(mine.path()).unwrap();
    repo.snapshot("warm", "", 1).unwrap();
    fs::remove_file(repo.store().root().join("HEAD")).unwrap();
    let reads = repo.reads();
    let with_table = repo.snapshot("s", "n", 7).unwrap();
    assert_eq!(repo.reads(), reads + 1, "only the fresh file is read");
    assert_eq!(with_table, expected, "same commit hash");
    assert_eq!(tree_hash(&repo, &with_table), tree_hash(&plain, &expected));
}

#[test]
fn deleted_files_leave_the_table() {
    let dir = Scratch::new();
    put(dir.path(), "a.txt", "alpha", 100);
    put(dir.path(), "b.txt", "beta", 100);
    let repo = Repo::open(dir.path()).unwrap();
    repo.snapshot("one", "", 1).unwrap();
    fs::remove_file(dir.path().join("b.txt")).unwrap();
    repo.snapshot("two", "", 2).unwrap();
    let text = fs::read_to_string(table_path(&repo)).unwrap();
    assert!(text.contains("a.txt") && !text.contains("b.txt"));
}

#[test]
fn an_empty_folder_leaves_no_table() {
    let dir = Scratch::new();
    let repo = Repo::open(dir.path()).unwrap();
    repo.snapshot("one", "", 1).unwrap();
    assert!(!table_path(&repo).exists());
}

#[test]
fn the_table_text_round_trips_and_rejects_other_limits() {
    let hash = Hash::of(b"x");
    let text = format!("atlas-history-stat 1 99\na.txt\t4\t5\t{hash}\n");
    let table = StatTable::parse(&text, 99).unwrap();
    assert_eq!(table.lookup("a.txt", 4, 5), Some(hash));
    assert_eq!(table.lookup("a.txt", 4, 6), None);
    assert_eq!(table.lookup("a.txt", 5, 5), None);
    assert_eq!(table.to_text(), text);
    assert!(StatTable::parse(&text, 100).is_none());
    assert!(StatTable::parse("atlas-history-stat 1 99\nbad\n", 99).is_none());
    assert!(StatTable::parse(&format!("{text}a\t1\t2\t{hash}\textra\n"), 99).is_none());
}
