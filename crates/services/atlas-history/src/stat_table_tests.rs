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

/// A file no save takes for settled, however slow the machine: its time is an hour ahead.
fn put_fresh(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::write(&path, text).unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(SystemTime::now() + Duration::from_secs(3_600))
        .unwrap();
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
    put_fresh(dir.path(), "a.txt", "alpha");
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
        put_fresh(root, "fresh.txt", "now");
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

/// Writes other bytes in a file and gives it back the modification time it had.
fn rewrite_keeping_time(path: &Path, text: &str) {
    let time = fs::metadata(path).unwrap().modified().unwrap();
    fs::write(path, text).unwrap();
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(time).unwrap();
}

fn object_path(repo: &Repo, hash: &Hash) -> PathBuf {
    let hex = hash.to_string();
    let objects = repo.store().root().join("objects");
    objects.join(&hex[..2]).join(&hex[2..])
}

/// The hash of `path` in a version.
fn saved(repo: &Repo, version: &Hash, path: &str) -> Option<Hash> {
    repo.tree_of(version).unwrap().get(path).copied()
}

/// The rule of the shortcut: size and time decide, as in Git. A program that writes other bytes
/// of the same length and then puts the old time back is not seen by a save.
#[test]
fn an_edit_that_keeps_size_and_time_is_not_seen_by_a_save() {
    let dir = Scratch::new();
    put(dir.path(), "a.txt", "alpha", 100);
    let repo = Repo::open(dir.path()).unwrap();
    repo.snapshot("one", "", 1).unwrap();
    let path = dir.path().join("a.txt");
    rewrite_keeping_time(&path, "ALPHA");
    let second = repo.snapshot("two", "", 2).unwrap();
    assert_eq!(saved(&repo, &second, "a.txt"), Some(Hash::of(b"alpha")));
    set_age(&path, 50);
    let third = repo.snapshot("three", "", 3).unwrap();
    assert_eq!(
        saved(&repo, &third, "a.txt"),
        Some(Hash::of(b"ALPHA")),
        "any new time is enough to see it"
    );
}

/// What a save may miss, a restore may not: it is about to write over that file.
#[test]
fn restoring_first_saves_an_edit_that_kept_its_size_and_time() {
    let dir = Scratch::new();
    put(dir.path(), "a.txt", "one", 300);
    let repo = Repo::open(dir.path()).unwrap();
    let first = repo.snapshot("first", "", 1).unwrap();
    put(dir.path(), "a.txt", "two", 200);
    repo.snapshot("second", "", 2).unwrap();
    rewrite_keeping_time(&dir.path().join("a.txt"), "six");
    repo.restore(&first, 3).unwrap();
    let before = repo.versions().unwrap()[1].0;
    assert_eq!(saved(&repo, &before, "a.txt"), Some(Hash::of(b"six")));
    assert_eq!(repo.store().get(&Hash::of(b"six")).unwrap(), b"six");
}

#[test]
fn restoring_one_file_first_saves_an_edit_that_kept_its_size_and_time() {
    let dir = Scratch::new();
    put(dir.path(), "a.txt", "one", 300);
    put(dir.path(), "b.txt", "bee", 300);
    let repo = Repo::open(dir.path()).unwrap();
    let first = repo.snapshot("first", "", 1).unwrap();
    put(dir.path(), "a.txt", "two", 200);
    repo.snapshot("second", "", 2).unwrap();
    rewrite_keeping_time(&dir.path().join("a.txt"), "six");
    let reads = repo.reads();
    repo.restore_paths(&first, &["a.txt"], 3).unwrap();
    let before = repo.versions().unwrap()[1].0;
    assert_eq!(saved(&repo, &before, "a.txt"), Some(Hash::of(b"six")));
    assert_eq!(
        repo.reads(),
        reads + 2,
        "a.txt before and after; b.txt is never read"
    );
}

/// A power cut may leave an object with its name and not its bytes.
#[test]
fn an_object_cut_short_is_stored_again_by_the_next_save() {
    let dir = Scratch::new();
    put(dir.path(), "a.txt", "alpha", 100);
    let repo = Repo::open(dir.path()).unwrap();
    repo.snapshot("one", "", 1).unwrap();
    let hash = Hash::of(b"alpha");
    for left in ["", "alp"] {
        fs::write(object_path(&repo, &hash), left).unwrap();
        repo.snapshot("again", "", 2).unwrap();
        assert_eq!(repo.store().get(&hash).unwrap(), b"alpha");
    }
}

#[test]
fn a_row_that_names_the_object_of_another_file_is_not_trusted() {
    let dir = Scratch::new();
    put(dir.path(), "a.txt", "alpha", 100);
    put(dir.path(), "b.txt", "beta", 100);
    let repo = Repo::open(dir.path()).unwrap();
    repo.snapshot("one", "", 1).unwrap();
    let (a, b) = (Hash::of(b"alpha"), Hash::of(b"beta"));
    let text = fs::read_to_string(table_path(&repo)).unwrap();
    let lie = text.replace(&a.to_string(), &b.to_string());
    assert_ne!(lie, text);
    fs::write(table_path(&repo), lie).unwrap();
    let second = repo.snapshot("two", "", 2).unwrap();
    assert_eq!(saved(&repo, &second, "a.txt"), Some(a));
    assert_eq!(saved(&repo, &second, "b.txt"), Some(b));
}

#[test]
fn a_table_with_two_rows_for_one_file_is_discarded() {
    let hash = Hash::of(b"x");
    let row = format!("a.txt\t4\t5\t{hash}\n");
    let text = format!("atlas-history-stat 1 99\n{row}");
    assert!(StatTable::parse(&text, 99).is_some());
    assert!(StatTable::parse(&format!("{text}{row}"), 99).is_none());
}

/// A crash after the objects and before the table and `HEAD`: both are the old ones.
#[test]
fn a_crash_between_the_objects_and_the_table_loses_nothing() {
    let dir = Scratch::new();
    put(dir.path(), "a.txt", "alpha", 100);
    put(dir.path(), "b.txt", "beta", 100);
    let repo = Repo::open(dir.path()).unwrap();
    let first = repo.snapshot("one", "", 1).unwrap();
    let head = repo.store().root().join("HEAD");
    let old_table = fs::read(table_path(&repo)).unwrap();
    let old_head = fs::read(&head).unwrap();
    put(dir.path(), "a.txt", "ALPHA", 50);
    repo.snapshot("cut", "", 2).unwrap();
    fs::write(table_path(&repo), &old_table).unwrap();
    fs::write(&head, &old_head).unwrap();
    let half = object_path(&repo, &Hash::of(b"ALPHA")).with_file_name(".x.tmp-1-1");
    fs::write(half, "AL").unwrap();

    let repo = Repo::open(dir.path()).unwrap();
    let second = repo.snapshot("two", "", 3).unwrap();
    assert_eq!(saved(&repo, &second, "a.txt"), Some(Hash::of(b"ALPHA")));
    assert_eq!(saved(&repo, &second, "b.txt"), Some(Hash::of(b"beta")));
    assert_eq!(repo.version(&second).unwrap().parents, [first]);
    for hash in [Hash::of(b"ALPHA"), Hash::of(b"beta")] {
        repo.store().get(&hash).unwrap();
    }
}

/// The table is only a cache: a save that cannot write it is still a whole save.
#[test]
fn a_save_that_cannot_write_its_table_is_whole() {
    let dir = Scratch::new();
    put(dir.path(), "a.txt", "alpha", 100);
    let repo = Repo::open(dir.path()).unwrap();
    fs::create_dir_all(table_path(&repo).join("inside")).unwrap();
    for (time, text) in [(1, "alpha"), (2, "ALPHA")] {
        put(dir.path(), "a.txt", text, 100 - time);
        let version = repo.snapshot("s", "", time).unwrap();
        let hash = Hash::of(text.as_bytes());
        assert_eq!(saved(&repo, &version, "a.txt"), Some(hash));
    }
}

/// A file no program may open: a save that needs its bytes fails whole, one that does not goes on.
#[cfg(windows)]
#[test]
fn a_locked_file_stops_only_a_save_that_must_read_it() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let dir = Scratch::new();
    put(dir.path(), "a.txt", "alpha", 100);
    put(dir.path(), "b.txt", "beta", 100);
    let repo = Repo::open(dir.path()).unwrap();
    repo.snapshot("one", "", 1).unwrap();
    let path = dir.path().join("a.txt");
    let lock = || {
        let mut options = fs::OpenOptions::new();
        options.read(true).share_mode(0).open(&path).unwrap()
    };
    let held = lock();
    put(dir.path(), "b.txt", "BETA", 50);
    let second = repo.snapshot("two", "", 2).unwrap();
    assert_eq!(saved(&repo, &second, "a.txt"), Some(Hash::of(b"alpha")));
    assert_eq!(saved(&repo, &second, "b.txt"), Some(Hash::of(b"BETA")));
    drop(held);

    put(dir.path(), "a.txt", "ALPHA", 40);
    let held = lock();
    let error = repo.snapshot("three", "", 3).unwrap_err().to_string();
    assert!(error.contains("ATL-HIST-0006"), "{error}");
    assert_eq!(repo.head().unwrap(), Some(second), "no half version");
    drop(held);
    let third = repo.snapshot("three", "", 4).unwrap();
    assert_eq!(saved(&repo, &third, "a.txt"), Some(Hash::of(b"ALPHA")));
}

/// Another program at work between the listing of the folders and the reading of the files.
mod during_the_walk {
    use super::*;

    fn one_file() -> (Scratch, Repo, PathBuf) {
        let dir = Scratch::new();
        put(dir.path(), "a.txt", "alpha", 100);
        let repo = Repo::open(dir.path()).unwrap();
        let path = dir.path().join("a.txt");
        (dir, repo, path)
    }

    #[test]
    fn a_file_changed_is_saved_as_read_and_never_trusted() {
        let (dir, repo, path) = one_file();
        let time = fs::metadata(&path).unwrap().modified().unwrap();
        let listed = repo.walk().unwrap();
        put(dir.path(), "a.txt", "BRAVO", 50);
        let now = SystemTime::now();
        let tree = repo.store_files(&listed, now, |_, _| true).unwrap();
        assert_eq!(tree.get("a.txt"), Some(&Hash::of(b"BRAVO")));
        assert!(!table_path(&repo).exists(), "no row for a moving file");
        // The other program puts the first file back, time and all (a backup renamed back).
        fs::write(&path, "alpha").unwrap();
        let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
        file.set_modified(time).unwrap();
        drop(file);
        let version = repo.snapshot("one", "", 1).unwrap();
        assert_eq!(saved(&repo, &version, "a.txt"), Some(Hash::of(b"alpha")));
    }

    /// The bytes of a deleted or renamed file are gone from where the listing saw them: the save
    /// fails whole instead of leaving the file out, and the next one has it.
    #[test]
    fn a_file_deleted_or_renamed_fails_the_save_whole() {
        let (dir, repo, path) = one_file();
        let first = repo.snapshot("one", "", 1).unwrap();
        put(dir.path(), "b.txt", "beta", 50);
        let listed = repo.walk().unwrap();
        fs::rename(dir.path().join("b.txt"), dir.path().join("c.txt")).unwrap();
        fs::remove_file(&path).unwrap();
        let failed = repo.store_files(&listed, SystemTime::now(), |_, _| true);
        let error = failed.unwrap_err().to_string();
        assert!(error.contains("ATL-HIST-0006"), "{error}");
        assert_eq!(repo.head().unwrap(), Some(first));
        let second = repo.snapshot("two", "", 2).unwrap();
        let tree = repo.tree_of(&second).unwrap();
        assert_eq!(tree.paths().collect::<Vec<_>>(), ["c.txt"]);
        assert_eq!(tree.get("c.txt"), Some(&Hash::of(b"beta")));
    }

    /// A long save must not call a file settled because the save itself took long: it may have
    /// been written again, in the same tick of a coarse clock, right after it was read.
    #[test]
    fn a_file_is_settled_by_the_clock_at_the_start_of_the_save() {
        let (_dir, repo, path) = one_file();
        let time = fs::metadata(&path).unwrap().modified().unwrap();
        let listed = repo.walk().unwrap();
        let save = |started| repo.store_files(&listed, started, |_, _| true).unwrap();
        save(time + Duration::from_millis(1_999));
        assert!(!table_path(&repo).exists());
        save(time + Duration::from_secs(2));
        assert!(table_path(&repo).exists());
    }
}

#[test]
fn a_stat_table_entry_implies_a_stored_object() {
    let dir = Scratch::new();
    let repo = Repo::open(dir.path()).unwrap();
    for step in 0..3 {
        for i in 0..40 {
            let text = format!("{i}").repeat(i + step);
            put(dir.path(), &format!("d{}/{i}.txt", i % 5), &text, 100);
        }
        repo.snapshot("s", "", 1).unwrap();
        let text = fs::read_to_string(table_path(&repo)).unwrap();
        assert_eq!(text.lines().count(), 41);
        for line in text.lines().skip(1) {
            let parts: Vec<&str> = line.split('\t').collect();
            let object = repo.store().get(&Hash::from_hex(parts[3]).unwrap());
            assert_eq!(object.unwrap().len(), parts[1].parse::<usize>().unwrap());
        }
    }
}

/// Windows keeps size and time in the folder and writes them there when the writer closes the
/// file, and only for the name it was opened by (L-history-08). A restore opens the file and sees
/// the bytes.
#[cfg(windows)]
#[test]
fn windows_shows_an_edit_when_the_writer_closes_and_not_through_another_hard_link() {
    use std::io::Write as _;
    let (dir, outside) = (Scratch::new(), Scratch::new());
    put(dir.path(), "a.txt", "alpha", 100);
    put(dir.path(), "b.txt", "beta", 100);
    let repo = Repo::open(dir.path()).unwrap();
    let first = repo.snapshot("one", "", 1).unwrap();

    let mut options = fs::OpenOptions::new();
    let mut writer = options.append(true).open(dir.path().join("b.txt")).unwrap();
    writer.write_all(b" more").unwrap();
    let second = repo.snapshot("two", "", 2).unwrap();
    assert_eq!(saved(&repo, &second, "b.txt"), Some(Hash::of(b"beta")));
    drop(writer);
    let third = repo.snapshot("three", "", 3).unwrap();
    assert_eq!(saved(&repo, &third, "b.txt"), Some(Hash::of(b"beta more")));

    let other = outside.path().join("link.txt");
    fs::hard_link(dir.path().join("a.txt"), &other).unwrap();
    fs::write(&other, "through the link").unwrap();
    let fourth = repo.snapshot("four", "", 4).unwrap();
    assert_eq!(saved(&repo, &fourth, "a.txt"), Some(Hash::of(b"alpha")));
    repo.restore(&first, 5).unwrap();
    let before = repo.versions().unwrap()[1].0;
    let hash = Hash::of(b"through the link");
    assert_eq!(saved(&repo, &before, "a.txt"), Some(hash));
}
