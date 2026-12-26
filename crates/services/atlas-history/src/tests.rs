//! Tests for the store and the versions.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Barrier;
use std::time::{Duration, SystemTime};

use atlas_core::err;

use crate::errors::NOT_IN_VERSION;
use crate::repo::one_at_a_time;
use crate::store::in_parallel;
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

/// A small generator with a seed, so a failing tree can be built again.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % n as u64).unwrap()
    }
}

/// Files by path: what a version must hold.
type Files = BTreeMap<String, String>;

fn write_aged(root: &Path, rel: &str, text: &str, age: u64) {
    write(root, rel, text);
    let options = fs::OpenOptions::new().write(true).open(root.join(rel));
    let time = SystemTime::now() - Duration::from_secs(age);
    options.unwrap().set_modified(time).unwrap();
}

/// Some random edits of a project: files written (some too new for the table), deleted and
/// renamed, with folders of many depths, empty folders and equal contents.
fn edit(rng: &mut Rng, root: &Path, files: &mut Files, age: u64) {
    for _ in 0..30 {
        let old = files.keys().nth(rng.below(files.len().max(1))).cloned();
        match (rng.below(6), old) {
            (0, Some(path)) => {
                fs::remove_file(root.join(&path)).unwrap();
                files.remove(&path);
            }
            (1, Some(path)) => {
                let to = format!("moved{}/{}.txt", rng.below(3), rng.below(40));
                fs::create_dir_all(root.join(&to).parent().unwrap()).unwrap();
                fs::rename(root.join(&path), root.join(&to)).unwrap();
                let text = files.remove(&path).unwrap();
                files.insert(to, text);
            }
            (2, _) => {
                let empty = format!("d{}/empty{}", rng.below(4), rng.below(4));
                fs::create_dir_all(root.join(empty)).unwrap();
            }
            _ => {
                let depth = rng.below(5);
                let mut path: String = (0..depth)
                    .map(|_| ["a/", "b/", "c/"][rng.below(3)])
                    .collect();
                path.push_str(["one.txt", "two.txt", "three.txt"][rng.below(3)]);
                let text = format!("text {}", rng.below(50)).repeat(rng.below(4));
                let age = if rng.below(5) == 0 { 0 } else { age };
                write_aged(root, &path, &text, age);
                files.insert(path, text);
            }
        }
    }
}

/// The versions a seed makes with that many threads; each is checked against the files written.
fn versions_of(seed: u64, threads: usize) -> Vec<Hash> {
    let dir = Scratch::new();
    let repo = Repo::open(dir.path()).unwrap().with_threads(threads);
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let mut files = Files::new();
    let mut ids = Vec::new();
    for step in 0..4_u64 {
        edit(&mut rng, dir.path(), &mut files, 1_000 - 10 * step);
        let id = repo.snapshot("step", "", step).unwrap();
        let tree = repo.tree_of(&id).unwrap();
        assert!(
            tree.paths().eq(files.keys().map(String::as_str)),
            "seed {seed}, {threads} threads: other files"
        );
        for (path, hash) in tree.iter() {
            let bytes = repo.store().get(hash).unwrap();
            assert_eq!(bytes, files[path].as_bytes(), "seed {seed}: {path}");
        }
        ids.push(id);
    }
    ids.push(repo.restore(&ids[1], 9).unwrap());
    assert_eq!(repo.scan_hashes().unwrap(), repo.tree_of(&ids[1]).unwrap());
    ids
}

#[test]
fn parallel_walk_gives_the_same_tree_as_the_serial_walk() {
    for seed in 1..=8 {
        let serial = versions_of(seed, 1);
        assert_eq!(versions_of(seed, 8), serial, "seed {seed}");
    }
}

#[test]
fn work_in_parallel_keeps_the_order_and_gives_the_first_error() {
    let items: Vec<u32> = (0..200).collect();
    for threads in [0, 1, 3, 8, 500] {
        let doubled = in_parallel(&items, threads, |x| Ok(x * 2)).unwrap();
        assert!(doubled.iter().copied().eq((0..200).map(|x| x * 2)));
        let failed = in_parallel(&items, threads, |&x| {
            if x % 70 == 69 {
                return Err(err!(NOT_IN_VERSION, path = x));
            }
            Ok(x)
        });
        let error = code(failed);
        assert!(error.contains("'69'"), "{threads} threads: {error}");
        let none = in_parallel(&[], threads, |x: &u32| Ok(*x)).unwrap();
        assert!(none.is_empty());
    }
}

#[test]
fn work_in_parallel_uses_the_threads_it_was_given_and_no_more() {
    let id = || Ok(std::thread::current().id());
    let ids = in_parallel(&[1, 2, 3], 1, |_| id()).unwrap();
    assert_eq!(ids, [id().unwrap(); 3], "one thread is the caller's");
    // Three items that wait for each other: only three threads can finish them.
    let all = Barrier::new(3);
    let ids = in_parallel(&[1, 2, 3], 3, |_| {
        all.wait();
        id()
    })
    .unwrap();
    assert!(ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2]);
}

#[test]
fn an_error_stops_the_work_that_is_left() {
    let done = AtomicUsize::new(0);
    let result = in_parallel(&[0; 100], 1, |_| {
        done.fetch_add(1, Ordering::Relaxed);
        Err::<(), _>(err!(NOT_IN_VERSION, path = "x"))
    });
    assert!(result.is_err());
    assert_eq!(done.into_inner(), 1);
}

/// Several large files at once could fill the memory.
#[test]
fn a_file_is_read_alone_when_it_is_large_or_its_size_is_unknown() {
    let limit = 67_108_864;
    assert!(!one_at_a_time(Some((limit, 0))));
    assert!(one_at_a_time(Some((limit + 1, 0))));
    assert!(one_at_a_time(None));
}

#[test]
fn putting_replaces_an_object_cut_short() {
    let dir = Scratch::new();
    let store = Store::open(dir.path().join("store")).unwrap();
    let hash = store.put(b"hello").unwrap();
    let hex = hash.to_string();
    let path = store.root().join("objects").join(&hex[..2]).join(&hex[2..]);
    fs::write(&path, b"hel").unwrap();
    assert_eq!(store.put(b"hello").unwrap(), hash);
    assert_eq!(store.get(&hash).unwrap(), b"hello");
    // An object that cannot be written is an error, not a hash without its content.
    fs::remove_file(&path).unwrap();
    fs::create_dir_all(path.join("inside")).unwrap();
    assert!(code(store.put(b"hello")).contains("ATL-HIST-0006"));
}

#[test]
fn the_store_lists_the_sizes_of_its_objects_and_nothing_else() {
    let dir = Scratch::new();
    let store = Store::open(dir.path().join("store")).unwrap();
    let mut expected = BTreeMap::new();
    for i in 0..300_usize {
        let hash = store.put("x".repeat(i).as_bytes()).unwrap();
        expected.insert(hash, i as u64);
    }
    let one = *expected.keys().next().unwrap();
    let folder = store.root().join("objects").join(&one.to_string()[..2]);
    fs::write(folder.join(".half.tmp-1-1"), "x").unwrap();
    fs::create_dir(folder.join("0".repeat(62))).unwrap();
    let gone = Hash::of(b"never stored");
    let wanted: Vec<Hash> = expected.keys().copied().chain([gone]).collect();
    assert_eq!(store.sizes(&wanted, 4), expected);
    let same_folder: BTreeMap<Hash, u64> = expected
        .iter()
        .filter(|(hash, _)| hash.as_bytes()[0] == one.as_bytes()[0])
        .map(|(hash, size)| (*hash, *size))
        .collect();
    assert_eq!(
        store.sizes(&[one], 4),
        same_folder,
        "only the folders asked"
    );
    assert!(store.sizes(&[], 4).is_empty());
}

#[test]
fn an_object_of_exactly_the_limit_is_stored_and_read() {
    let dir = Scratch::new();
    let open = |limit| {
        let store = Store::open(dir.path().join("store")).unwrap();
        store.with_max_object_size(limit)
    };
    let hash = open(5).put(b"hello").unwrap();
    assert_eq!(open(5).get(&hash).unwrap(), b"hello");
    assert!(code(open(4).put(b"hello")).contains("ATL-HIST-0004"));
    assert!(code(open(4).get(&hash)).contains("ATL-HIST-0004"));
}

#[test]
fn the_store_lists_and_removes_its_objects() {
    let dir = Scratch::new();
    let store = Store::open(dir.path().join("store")).unwrap();
    let mut stored = vec![store.put(b"one").unwrap(), store.put(b"two").unwrap()];
    stored.sort();
    let mut listed = store.hashes().unwrap();
    listed.sort();
    assert_eq!(listed, stored);
    store.remove(&stored[0]).unwrap();
    assert_eq!(store.hashes().unwrap(), [stored[1]]);
    assert!(store.remove(&stored[0]).is_ok(), "already gone");
    // A folder in the place of the object cannot be removed as one: an error, not silence.
    let hex = stored[0].to_string();
    let objects = store.root().join("objects");
    fs::create_dir_all(objects.join(&hex[..2]).join(&hex[2..])).unwrap();
    assert!(code(store.remove(&stored[0])).contains("ATL-HIST-0006"));
}

/// A `HEAD` that cannot be read is not a project without versions: the next save would start a
/// new line and leave the old versions out of reach.
#[test]
fn a_head_that_cannot_be_read_is_an_error() {
    let (_dir, repo) = project();
    assert_eq!(repo.head().unwrap(), None);
    fs::create_dir(repo.store().root().join("HEAD")).unwrap();
    assert!(code(repo.head()).contains("ATL-HIST-0006"));
    assert!(code(repo.snapshot("s", "", 1)).contains("ATL-HIST-0006"));
}

#[test]
fn restoring_removes_the_folders_it_leaves_empty_and_no_other() {
    let (dir, repo) = project();
    let root = dir.path().join("project");
    write(&root, "keep/a.txt", "a");
    let first = repo.snapshot("first", "", 1).unwrap();
    write(&root, "new/deep/b.txt", "b");
    write(&root, "keep/deep/c.txt", "c");
    repo.restore(&first, 2).unwrap();
    assert!(!root.join("new").exists());
    assert!(!root.join("keep/deep").exists());
    assert_eq!(read(&root, "keep/a.txt").as_deref(), Some("a"));
}
