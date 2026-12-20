//! Tests of `fs`: atomic writes.

use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::fs::{write_atomically, write_atomically_verified, write_until, Step};

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A temporary folder removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("atlas-core-fs-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_new_file_gets_exactly_the_bytes() {
    let dir = Scratch::new();
    let path = dir.file("a.bin");
    write_atomically(&path, b"hello").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"hello");
    assert_eq!(dir.names(), ["a.bin"], "no temporary file is left");
}

#[test]
fn an_existing_file_is_replaced_completely() {
    let dir = Scratch::new();
    let path = dir.file("a.bin");
    write_atomically(&path, b"a long first version").unwrap();
    write_atomically(&path, b"short").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"short");
    assert_eq!(dir.names(), ["a.bin"]);
}

#[test]
fn an_empty_file_can_be_written() {
    let dir = Scratch::new();
    let path = dir.file("empty.bin");
    write_atomically(&path, b"").unwrap();
    assert_eq!(fs::read(&path).unwrap().len(), 0);
}

#[test]
fn a_missing_folder_is_an_error_and_creates_nothing() {
    let dir = Scratch::new();
    let path = dir.file("no-such-folder").join("a.bin");
    let error = write_atomically(&path, b"x").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::NotFound);
    assert_eq!(dir.names(), Vec::<String>::new());
}

#[test]
fn a_failed_rename_keeps_the_old_target_and_removes_the_temporary_file() {
    // The target is a non-empty folder, so replacing it by a file fails at the rename step.
    let dir = Scratch::new();
    let target = dir.file("slot");
    fs::create_dir_all(target.join("inside")).unwrap();
    assert!(write_atomically(&target, b"x").is_err());
    assert!(target.join("inside").is_dir(), "the old target is intact");
    assert_eq!(dir.names(), ["slot"], "the temporary file was removed");
}

#[test]
fn concurrent_writers_never_mix_their_bytes() {
    let dir = Scratch::new();
    let path = dir.file("shared.bin");
    std::thread::scope(|scope| {
        for id in 0..8_u8 {
            let path = path.clone();
            scope.spawn(move || {
                for _ in 0..25 {
                    write_atomically(&path, &[id; 4096]).unwrap();
                }
            });
        }
    });
    let bytes = fs::read(&path).unwrap();
    assert_eq!(bytes.len(), 4096);
    assert!(
        bytes.iter().all(|b| *b == bytes[0]),
        "one writer won completely"
    );
    assert_eq!(dir.names(), ["shared.bin"]);
}

#[test]
fn verification_reads_the_file_back_and_a_refusal_restores_nothing_new() {
    let dir = Scratch::new();
    let path = dir.file("a.bin");
    write_atomically(&path, b"good").unwrap();
    let error = write_atomically_verified(&path, b"bad", |bytes| bytes == b"expected").unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert_eq!(
        fs::read(&path).unwrap(),
        b"good",
        "a write that fails verification never replaces the old file"
    );
    assert_eq!(dir.names(), ["a.bin"]);
}

#[test]
fn a_verified_write_that_passes_is_in_place() {
    let dir = Scratch::new();
    let path = dir.file("a.bin");
    write_atomically_verified(&path, b"data", |bytes| bytes == b"data").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"data");
}

/// The names in the folder other than `keep`: what a crash left behind.
fn leftovers(dir: &Scratch, keep: &str) -> Vec<String> {
    dir.names().into_iter().filter(|n| n != keep).collect()
}

#[test]
fn atomic_write_leaves_old_or_new_at_every_crash_point() {
    let old = b"the old save, a little longer than the new one".to_vec();
    let new = b"the new save".to_vec();
    for step in Step::ALL {
        let dir = Scratch::new();
        let path = dir.file("slot.bin");
        write_atomically(&path, &old).unwrap();
        // A crash: the write stops after `step` and nothing cleans up.
        let crashed = write_until(&path, &new, |_| true, Some(step));
        assert!(crashed.is_err(), "{step:?}: a crash is reported");
        let now = fs::read(&path).unwrap();
        let renamed = step >= Step::Rename;
        let expected = if renamed { &new } else { &old };
        assert_eq!(
            &now, expected,
            "{step:?}: the target is the old or the new file"
        );
        let left = leftovers(&dir, "slot.bin");
        if renamed {
            assert!(
                left.is_empty(),
                "{step:?}: the rename consumed the temporary file"
            );
        } else {
            assert_eq!(
                left.len(),
                1,
                "{step:?}: the torn temporary file is the only leftover"
            );
            assert!(left[0].starts_with(".slot.bin.tmp-"), "{left:?}");
        }
        // The next write after the crash works and leaves exactly the new bytes.
        write_atomically(&path, &new).unwrap();
        assert_eq!(fs::read(&path).unwrap(), new, "{step:?}");
    }
}

#[test]
fn a_crash_while_writing_leaves_a_partial_temporary_file_and_the_old_target() {
    let dir = Scratch::new();
    let path = dir.file("a.bin");
    write_atomically(&path, b"old").unwrap();
    let new = vec![7_u8; 64];
    assert!(write_until(&path, &new, |_| true, Some(Step::Write)).is_err());
    let left = leftovers(&dir, "a.bin");
    assert_eq!(left.len(), 1);
    assert_eq!(
        fs::read(dir.file(&left[0])).unwrap().len(),
        32,
        "the crash cut the data in half"
    );
    assert_eq!(fs::read(&path).unwrap(), b"old");
}

#[test]
fn a_write_without_a_crash_point_runs_every_step() {
    let dir = Scratch::new();
    let path = dir.file("a.bin");
    write_until(&path, b"whole", |_| true, None).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"whole");
    assert_eq!(dir.names(), ["a.bin"]);
    assert_eq!(Step::ALL.len(), 6);
    assert!(
        Step::ALL.windows(2).all(|w| w[0] < w[1]),
        "steps are in order"
    );
}
