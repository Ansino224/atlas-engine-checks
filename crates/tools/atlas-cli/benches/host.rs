//! Cost of `atlas check` and `atlas build` on a project of many documents: with nothing cached,
//! and with everything cached (the "no change" run the design wants under a second per 10 000).

#![expect(
    clippy::unwrap_used,
    reason = "a benchmark that cannot set up its input has nothing to measure"
)]

use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use atlas_assets::Project;
use atlas_cli::{run, Mode};

fn main() {
    divan::main();
}

/// A project of `count` documents in folders of a hundred; every tenth extends the one before it
/// (in the same folder).
fn folder(count: usize) -> PathBuf {
    static FOLDERS: OnceLock<Mutex<Vec<(usize, PathBuf)>>> = OnceLock::new();
    let mut folders = FOLDERS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap();
    if let Some((_, path)) = folders.iter().find(|(n, _)| *n == count) {
        return path.clone();
    }
    let root = std::env::temp_dir().join(format!("atlas-cli-bench-{}-{count}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for n in 0..count {
        let dir = root.join(format!("d{}", n / 100));
        fs::create_dir_all(&dir).unwrap();
        let text = if n % 10 == 9 {
            format!(
                "//! atlas scene 1
extends \"a{}.atl\"
{{ n: {n} }}
",
                n - 1
            )
        } else {
            format!(
                "//! atlas scene 1
{{ id: \"ast_{n:08}\", name: \"asset {n}\", tags: [\"a\", \"b\"] }}
"
            )
        };
        fs::write(dir.join(format!("a{n}.atl")), text).unwrap();
    }
    folders.push((count, root.clone()));
    root
}

/// Every document runs: the cache folder is removed before each run.
#[divan::bench(args = [1_000, 10_000])]
fn check_cold(bencher: divan::Bencher<'_, '_>, count: usize) {
    let root = folder(count);
    let project = Project::open(&root).unwrap();
    bencher
        .with_inputs(|| {
            let _ = fs::remove_dir_all(root.join(".atlas"));
        })
        .bench_local_values(|()| run(&project, Mode::Check).unwrap().ran);
}

/// Nothing changed: every document is answered from the cache.
#[divan::bench(args = [1_000, 10_000])]
fn check_warm(bencher: divan::Bencher<'_, '_>, count: usize) {
    let root = folder(count);
    let project = Project::open(&root).unwrap();
    run(&project, Mode::Check).unwrap();
    bencher.bench_local(|| run(&project, Mode::Check).unwrap().cached);
}

/// A build with nothing changed.
#[divan::bench(args = [1_000])]
fn build_warm(bencher: divan::Bencher<'_, '_>, count: usize) {
    let root = folder(count);
    let project = Project::open(&root).unwrap();
    run(&project, Mode::Build).unwrap();
    bencher.bench_local(|| run(&project, Mode::Build).unwrap().cached);
}

/// Only the listing of the documents (the walk of the folders).
#[divan::bench(args = [10_000])]
fn part_list(bencher: divan::Bencher<'_, '_>, count: usize) {
    let root = folder(count);
    let project = Project::open(&root).unwrap();
    bencher.bench_local(|| project.list_documents().unwrap().documents.len());
}

/// The listing plus reading, hashing and parsing the id of every document: the scan.
#[divan::bench(args = [10_000])]
fn part_read_documents(bencher: divan::Bencher<'_, '_>, count: usize) {
    let root = folder(count);
    let project = Project::open(&root).unwrap();
    bencher.bench_local(|| {
        atlas_assets::read_documents(&project, &atlas_format::Limits::default())
            .unwrap()
            .documents
            .len()
    });
}
