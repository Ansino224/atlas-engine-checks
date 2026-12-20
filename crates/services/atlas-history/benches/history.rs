//! Cost of project versions: the first save of N files, a save after a one-file change, and a
//! restore, plus the SHA-256 throughput that bounds them (documented target T-08: a small change
//! in a project of up to 100 000 files saved in under 1 s; data loss after a crash under 2 s).
//!
//! ```text
//! cargo bench -p atlas-history --bench history
//! cargo bench -p atlas-history --bench history -- snapshot_one_change   (the numbers of T-08)
//! ```
//!
//! Every file is 4 KiB of distinct content in a folder of the system temporary directory (so the
//! numbers include that disk and its antivirus). `first_snapshot` stores all N files;
//! `snapshot_one_change` and `restore_one_change` start from a project already saved once, which
//! is what the target describes (setup is not timed). Since TG-5 `snapshot_one_change` times the
//! save alone (it also timed the check that one file differs) and makes its project once: each
//! sample changes the same file again; `snapshot_one_change_one_thread` is the same on one
//! thread. Making the project of 100 000 files takes minutes. Files get a modification time one hour old (setup, not
//! timed), like a project not edited today, so the stat fast path of `Repo::snapshot` can trust
//! them: a save after one change then costs a stat per file, not a read of every byte (before
//! the fast path it read and hashed every file, 1.52 s for 10 000). `restore_one_change` still
//! hashes every file to find what differs.
//! Not gated by `atlas-ci bench`. The crash-loss bound (autosave and journal) is not measured here.
#![expect(clippy::unwrap_used, reason = "a benchmark may unwrap its own setup")]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

use atlas_history::{sha256, Repo};

fn main() {
    divan::main();
}

const FILE_BYTES: usize = 4096; // fixed: "a few KB" per object
const OLD: Duration = Duration::from_hours(1); // fixed: well past the 2 s settle time of the stat table
const SIZES: [usize; 2] = [1_000, 10_000];
const SAVE_SIZES: [usize; 3] = [1_000, 10_000, 100_000]; // fixed: the last is the size of T-08

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A project folder that is deleted when dropped.
struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn content(i: usize, salt: u8) -> Vec<u8> {
    let mut x = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..FILE_BYTES)
        .map(|k| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> (k % 8)) as u8 ^ salt
        })
        .collect()
}

fn file(root: &Path, i: usize) -> PathBuf {
    root.join(format!("assets/{}/{i}.bin", i / 500))
}

fn project(n: usize) -> Project {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let root =
        std::env::temp_dir().join(format!("atlas-history-bench-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for i in 0..n {
        let path = file(&root, i);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        write_old(&path, &content(i, 0));
    }
    Project(root)
}

/// Writes a file old enough for the stat fast path to trust, like one not edited today.
fn write_old(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).unwrap();
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() - OLD).unwrap();
}

/// A project saved once.
fn saved(n: usize) -> (Project, Repo, atlas_history::Hash) {
    let project = project(n);
    let repo = Repo::open(&project.0).unwrap();
    let first = repo.snapshot("first", "", 1).unwrap();
    assert_eq!(
        repo.tree_of(&first).unwrap().len(),
        n,
        "every file is stored"
    );
    (project, repo, first)
}

#[divan::bench(args = SIZES, sample_count = 5, sample_size = 1)]
fn first_snapshot(bencher: divan::Bencher<'_, '_>, n: usize) {
    bencher
        .with_inputs(|| {
            let project = project(n);
            let repo = Repo::open(&project.0).unwrap();
            (project, repo)
        })
        .bench_local_refs(|(_, repo)| {
            let id = repo.snapshot("first", "", 1).unwrap();
            assert_eq!(repo.tree_of(&id).unwrap().len(), n);
        });
}

/// Saves a project already saved once after a change of one file; `repo` may change its settings.
fn one_change(bencher: divan::Bencher<'_, '_>, n: usize, repo: impl FnOnce(Repo) -> Repo) {
    let (project, saved, _) = saved(n);
    let repo = repo(saved);
    let mut salt = 0;
    bencher
        .with_inputs(|| {
            salt += 1;
            write_old(&file(&project.0, n / 2), &content(n / 2, salt));
        })
        .bench_local_values(|()| repo.snapshot("next", "", 2).unwrap());
    for pair in repo.versions().unwrap().windows(2) {
        let changes = repo.diff(&pair[1].0, &pair[0].0).unwrap();
        assert_eq!(changes.len(), 1, "exactly the changed file differs");
    }
}

#[divan::bench(args = SAVE_SIZES, sample_count = 5, sample_size = 1)]
fn snapshot_one_change(bencher: divan::Bencher<'_, '_>, n: usize) {
    one_change(bencher, n, |repo| repo);
}

#[divan::bench(args = SIZES, sample_count = 5, sample_size = 1)]
fn snapshot_one_change_one_thread(bencher: divan::Bencher<'_, '_>, n: usize) {
    one_change(bencher, n, |repo| repo.with_threads(1));
}

#[divan::bench(args = SIZES, sample_count = 5, sample_size = 1)]
fn restore_one_change(bencher: divan::Bencher<'_, '_>, n: usize) {
    bencher
        .with_inputs(|| {
            let (project, repo, first) = saved(n);
            fs::write(file(&project.0, n / 2), content(n / 2, 1)).unwrap();
            repo.snapshot("second", "", 2).unwrap();
            (project, repo, first)
        })
        .bench_local_refs(|(project, repo, first)| {
            repo.restore(first, 3).unwrap();
            let back = fs::read(file(&project.0, n / 2)).unwrap();
            assert_eq!(
                back,
                content(n / 2, 0),
                "the file is back to the first version"
            );
        });
}

#[divan::bench(args = [4_096, 1_048_576, 67_108_864], sample_count = 10, sample_size = 1)]
fn sha256_throughput(bencher: divan::Bencher<'_, '_>, bytes: usize) {
    let data = content(7, 0).repeat(bytes / FILE_BYTES);
    assert_eq!(data.len(), bytes);
    bencher
        .counter(divan::counter::BytesCount::new(bytes))
        .bench_local(|| sha256(&data));
}
