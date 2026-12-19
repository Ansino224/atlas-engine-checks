//! Tests for the store and the versions.

use std::fs;
use std::path::Path;

use crate::testutil::Scratch;
use crate::{ChangeKind, Hash, Repo, Store, Tree};

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn read(root: &Path, rel: &str) -> Option<String> {
    fs::read_to_string(root.join(rel)).ok()
}

fn count_objects(store_root: &Path) -> usize {
    fn walk(dir: &Path) -> usize {
        fs::read_dir(dir).map_or(0, |entries| {
            entries
                .flatten()
                .map(|e| {
                    if e.path().is_dir() {
                        walk(&e.path())
                    } else {
                        1
                    }
                })
                .sum()
        })
    }
    walk(&store_root.join("objects"))
}

fn code<T: std::fmt::Debug>(result: atlas_core::Result<T>) -> String {
    result.unwrap_err().to_string()
}

#[test]
fn hashes_round_trip_through_hex() {
    let h = Hash::of(b"abc");
    assert_eq!(
        h.to_string(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(Hash::from_hex(&h.to_string()), Some(h));
    assert_eq!(Hash::from_hex("xyz"), None);
    assert_eq!(Hash::from_hex(&"0".repeat(63)), None);
}

#[test]
fn store_round_trips_and_deduplicates() {
    let dir = Scratch::new();
    let store = Store::open(dir.path().join("store")).unwrap();
    let a = store.put(b"hello").unwrap();
    let b = store.put(b"hello").unwrap();
    assert_eq!(a, b);
    assert_eq!(count_objects(&dir.path().join("store")), 1);
    assert_eq!(store.get(&a).unwrap(), b"hello");
    assert!(store.contains(&a));
    assert!(!store.contains(&Hash::of(b"other")));
}

#[test]
fn store_rejects_missing_corrupt_and_oversized_objects() {
    let dir = Scratch::new();
    let store = Store::open(dir.path().join("store")).unwrap();
    assert!(code(store.get(&Hash::of(b"never stored"))).contains("ATL-HIST-0001"));

    let h = store.put(b"precious data").unwrap();
    let hex = h.to_string();
    let object = dir
        .path()
        .join("store")
        .join("objects")
        .join(&hex[..2])
        .join(&hex[2..]);
    fs::write(&object, b"tampered data!").unwrap();
    assert!(
        code(store.get(&h)).contains("ATL-HIST-0002"),
        "a changed object must be refused"
    );

    let small = Store::open(dir.path().join("small"))
        .unwrap()
        .with_max_object_size(4);
    assert!(code(small.put(b"too long")).contains("ATL-HIST-0004"));
}

#[test]
fn putting_whole_repairs_a_damaged_object_and_leaves_a_whole_one() {
    let dir = Scratch::new();
    let store = Store::open(dir.path().join("store")).unwrap();
    let hash = store.put_whole(b"hello").unwrap();
    assert_eq!(hash, Hash::of(b"hello"));
    let hex = hash.to_string();
    let path = store.root().join("objects").join(&hex[..2]).join(&hex[2..]);
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    let file = fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(old).unwrap();
    drop(file);
    store.put_whole(b"hello").unwrap();
    let written = fs::metadata(&path).unwrap().modified().unwrap();
    assert_eq!(written, old, "a whole object is not written again");
    fs::write(&path, b"hullo").unwrap();
    assert_eq!(store.put(b"hello").unwrap(), hash, "put trusts the name");
    assert!(store.get(&hash).is_err());
    assert_eq!(store.put_whole(b"hello").unwrap(), hash);
    assert_eq!(store.get(&hash).unwrap(), b"hello");
    let small = Store::open(dir.path().join("store"))
        .unwrap()
        .with_max_object_size(4);
    assert!(code(small.put_whole(b"hello")).contains("ATL-HIST-0004"));
}

#[test]
fn trees_encode_canonically_and_refuse_unsafe_paths() {
    let mut tree = Tree::default();
    tree.insert("b/z.txt".to_owned(), Hash::of(b"2")).unwrap();
    tree.insert("a.txt".to_owned(), Hash::of(b"1")).unwrap();
    let bytes = tree.encode();
    assert!(
        String::from_utf8(bytes.clone())
            .unwrap()
            .starts_with(&Hash::of(b"1").to_string()),
        "sorted by path"
    );
    assert_eq!(Tree::decode(&bytes).unwrap(), tree);
    for bad in [
        "../x",
        "/abs",
        "a/../../x",
        "",
        "a//b",
        "C:/x",
        "a\\b",
        ".atlas/x",
        "a/./b",
    ] {
        assert!(
            code(Tree::default().insert(bad.to_owned(), Hash::of(b"x"))).contains("ATL-HIST-0003"),
            "{bad}"
        );
    }
    // A tree coming from outside with an unsafe path is also rejected when read.
    let evil = format!("{} ../escape.txt\n", Hash::of(b"x"));
    assert!(code(Tree::decode(evil.as_bytes())).contains("ATL-HIST-0003"));
}

fn project() -> (Scratch, Repo) {
    let dir = Scratch::new();
    let root = dir.path().join("project");
    fs::create_dir_all(&root).unwrap();
    let repo = Repo::open(&root).unwrap();
    (dir, repo)
}

#[test]
fn snapshots_list_newest_first_and_ignore_the_history_folder() {
    let (dir, repo) = project();
    let root = dir.path().join("project");
    write(&root, "scene/main.ron", "v1");
    write(&root, "notes.txt", "hello");
    let first = repo.snapshot("first", "start", 100).unwrap();
    write(&root, "scene/main.ron", "v2");
    let second = repo.snapshot("second", "", 200).unwrap();
    let list = repo.versions().unwrap();
    assert_eq!(
        list.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        [second, first]
    );
    assert_eq!(list[0].1.name, "second");
    assert_eq!(list[1].1.note, "start");
    assert_eq!(list[0].1.parents, [first]);
    assert_eq!(list[0].1.time, 200);
    let tree = repo.tree_of(&first).unwrap();
    assert_eq!(
        tree.paths().collect::<Vec<_>>(),
        ["notes.txt", "scene/main.ron"],
        "the .atlas folder is not versioned"
    );
}

#[test]
fn an_unchanged_project_costs_no_new_file_objects() {
    let (dir, repo) = project();
    let root = dir.path().join("project");
    write(&root, "big.bin", &"x".repeat(10_000));
    write(&root, "small.txt", "a");
    repo.snapshot("one", "", 1).unwrap();
    let before = count_objects(&root.join(".atlas").join("history"));
    repo.snapshot("two", "", 2).unwrap();
    let after = count_objects(&root.join(".atlas").join("history"));
    assert_eq!(
        after - before,
        1,
        "an unchanged project adds only the new version: files and tree are shared"
    );
    write(&root, "small.txt", "b");
    repo.snapshot("three", "", 3).unwrap();
    let third = count_objects(&root.join(".atlas").join("history"));
    assert_eq!(
        third - after,
        3,
        "one changed file + new tree + new version"
    );
}

#[test]
fn diff_reports_added_removed_and_modified_files() {
    let (dir, repo) = project();
    let root = dir.path().join("project");
    write(&root, "keep.txt", "same");
    write(&root, "edit.txt", "old");
    write(&root, "gone.txt", "bye");
    let a = repo.snapshot("a", "", 1).unwrap();
    write(&root, "edit.txt", "new");
    fs::remove_file(root.join("gone.txt")).unwrap();
    write(&root, "fresh.txt", "hi");
    let b = repo.snapshot("b", "", 2).unwrap();
    let changes = repo.diff(&a, &b).unwrap();
    let summary: Vec<(String, ChangeKind)> =
        changes.into_iter().map(|c| (c.path, c.kind)).collect();
    assert_eq!(
        summary,
        [
            ("edit.txt".to_owned(), ChangeKind::Modified),
            ("fresh.txt".to_owned(), ChangeKind::Added),
            ("gone.txt".to_owned(), ChangeKind::Removed),
        ]
    );
}

#[test]
fn restoring_goes_back_without_losing_what_was_there() {
    let (dir, repo) = project();
    let root = dir.path().join("project");
    write(&root, "a.txt", "one");
    write(&root, "dir/b.txt", "two");
    let good = repo.snapshot("good", "", 1).unwrap();
    write(&root, "a.txt", "broken");
    fs::remove_file(root.join("dir/b.txt")).unwrap();
    write(&root, "extra.txt", "unsaved experiment");

    let restored = repo.restore(&good, 2).unwrap();
    assert_eq!(read(&root, "a.txt").as_deref(), Some("one"));
    assert_eq!(read(&root, "dir/b.txt").as_deref(), Some("two"));
    assert_eq!(read(&root, "extra.txt"), None);

    // Nothing was lost: the pre-restore version exists and can be recovered.
    let list = repo.versions().unwrap();
    assert_eq!(list[0].0, restored);
    assert_eq!(
        list.len(),
        3,
        "good + state before restoring + the restoration"
    );
    let before = list[1].0;
    assert_eq!(
        repo.tree_of(&before).unwrap().paths().count(),
        2 + 1 - 1,
        "a.txt, extra.txt, no b.txt"
    );
    repo.restore(&before, 3).unwrap();
    assert_eq!(read(&root, "a.txt").as_deref(), Some("broken"));
    assert_eq!(
        read(&root, "extra.txt").as_deref(),
        Some("unsaved experiment")
    );
    assert_eq!(read(&root, "dir/b.txt"), None);
}

#[test]
fn restoring_some_paths_leaves_the_rest_alone() {
    let (dir, repo) = project();
    let root = dir.path().join("project");
    write(&root, "a.txt", "a1");
    write(&root, "b.txt", "b1");
    let v1 = repo.snapshot("v1", "", 1).unwrap();
    write(&root, "a.txt", "a2");
    write(&root, "b.txt", "b2");
    repo.restore_paths(&v1, &["a.txt"], 2).unwrap();
    assert_eq!(read(&root, "a.txt").as_deref(), Some("a1"));
    assert_eq!(read(&root, "b.txt").as_deref(), Some("b2"));
    assert!(code(repo.restore_paths(&v1, &["missing.txt"], 3)).contains("ATL-HIST-0007"));
}

#[test]
fn a_hostile_tree_cannot_write_outside_the_project() {
    let (dir, repo) = project();
    let root = dir.path().join("project");
    write(&root, "ok.txt", "fine");
    let good = repo.snapshot("good", "", 1).unwrap();
    // A tree with an escaping path is crafted by hand, bypassing `Tree::insert`.
    let store = Store::open(root.join(".atlas").join("history")).unwrap();
    let payload = store.put(b"owned").unwrap();
    let evil_tree = store
        .put(format!("{payload} ../escaped.txt\n").as_bytes())
        .unwrap();
    let evil_version = store
        .put(format!("tree {evil_tree}\nparent {good}\ntime 5\nname evil\nnote \n").as_bytes())
        .unwrap();
    let outcome = repo.restore(&evil_version, 6);
    assert!(code(outcome).contains("ATL-HIST-0003"));
    assert!(!dir.path().join("escaped.txt").exists());
    assert_eq!(read(&root, "ok.txt").as_deref(), Some("fine"));
}

#[test]
fn unknown_versions_are_reported() {
    let (_dir, repo) = project();
    assert!(code(repo.restore(&Hash::of(b"nope"), 1)).contains("ATL-HIST-0001"));
}
