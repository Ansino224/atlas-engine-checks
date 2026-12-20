//! Cost of building the id-to-path index and of a resolved-layer cache hit.

#![expect(
    clippy::unwrap_used,
    reason = "a benchmark that cannot set up its input has nothing to measure"
)]

use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use atlas_assets::{scan, AssetEntry, AssetIndex, LayerCache, Project, ProjectPath};
use atlas_format::{resolve, ComposeLimits, Limits, MemorySource, StableId};
use atlas_history::Hash;

fn main() {
    divan::main();
}

fn document(n: usize) -> String {
    format!(
        "//! atlas scene 1\n{{ id: \"ast_{n:08}\", name: \"asset {n}\", size: {}, tags: [\"a\", \"b\"] }}\n",
        n % 97
    )
}

/// A folder of `count` documents in 100 subfolders, made once per size.
fn folder(count: usize) -> PathBuf {
    static FOLDERS: OnceLock<Mutex<Vec<(usize, PathBuf)>>> = OnceLock::new();
    let mut folders = FOLDERS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap();
    if let Some((_, path)) = folders.iter().find(|(n, _)| *n == count) {
        return path.clone();
    }
    let root =
        std::env::temp_dir().join(format!("atlas-assets-bench-{}-{count}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for n in 0..count {
        let dir = root.join(format!("d{}", n % 100));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(format!("a{n}.atl")), document(n)).unwrap();
    }
    folders.push((count, root.clone()));
    root
}

fn entry(n: usize) -> AssetEntry {
    AssetEntry {
        id: StableId::parse(&format!("ast_{n:08}")).unwrap(),
        path: ProjectPath::new(&format!("d{}/a{n}.atl", n % 100)).unwrap(),
        hash: Hash::of(&n.to_le_bytes()),
    }
}

/// Reading, hashing and parsing every document of a folder, then building the index.
#[divan::bench(args = [1_000, 10_000])]
fn scan_folder(bencher: divan::Bencher<'_, '_>, count: usize) {
    let project = Project::open(folder(count)).unwrap();
    let limits = Limits::default();
    bencher.bench_local(|| scan(&project, &limits).unwrap().index.len());
}

/// Only the index, from entries that are already read.
#[divan::bench(args = [1_000, 100_000])]
fn index_from_entries(bencher: divan::Bencher<'_, '_>, count: usize) {
    let entries: Vec<AssetEntry> = (0..count).map(entry).collect();
    bencher
        .with_inputs(|| entries.clone())
        .bench_local_values(|entries| AssetIndex::from_entries(entries).unwrap().len());
}

/// One lookup by id among 100 000.
#[divan::bench]
fn lookup_by_id(bencher: divan::Bencher<'_, '_>) {
    let index = AssetIndex::from_entries((0..100_000).map(entry)).unwrap();
    let id = StableId::parse("ast_00054321").unwrap();
    bencher.bench_local(|| index.path_of(&id).unwrap().as_str().len());
}

/// A chain of ten documents, each extending the one before.
fn chain() -> MemorySource {
    let mut files = std::collections::BTreeMap::new();
    files.insert(
        "f0.atl".to_owned(),
        "//! atlas scene 1\n{ hp: 1, name: \"base\", tags: [\"a\", \"b\", \"c\"] }\n".to_owned(),
    );
    for n in 1..10 {
        files.insert(
            format!("f{n}.atl"),
            format!(
                "//! atlas scene 1\nextends \"f{}.atl\"\n{{ hp: {n}, extra{n}: {n} }}\n",
                n - 1
            ),
        );
    }
    MemorySource(files)
}

/// Resolving the chain without a cache.
#[divan::bench]
fn resolve_chain_uncached(bencher: divan::Bencher<'_, '_>) {
    let source = chain();
    let (limits, compose) = (Limits::default(), ComposeLimits::default());
    bencher.bench_local(|| resolve(&source, "f9.atl", &limits, &compose).unwrap());
}

/// The same lookup answered by the cache: ten files read again and hashed, nothing parsed.
#[divan::bench]
fn resolve_chain_cache_hit(bencher: divan::Bencher<'_, '_>) {
    let source = chain();
    let (limits, compose) = (Limits::default(), ComposeLimits::default());
    let mut cache = LayerCache::new();
    cache.resolve(&source, "f9.atl", &limits, &compose).unwrap();
    bencher.bench_local(|| cache.resolve(&source, "f9.atl", &limits, &compose).unwrap());
}

/// One listing of the live-reload watcher over a folder with nothing changed (the cost paid
/// every poll interval, 250 ms by default).
#[divan::bench(args = [1_000, 10_000])]
fn watcher_listing(bencher: divan::Bencher<'_, '_>, count: usize) {
    use atlas_assets::{FileWatcher as _, PollWatcher, WatchOptions};
    let project = Project::open(folder(count)).unwrap();
    let options = WatchOptions {
        interval: std::time::Duration::ZERO,
        debounce: std::time::Duration::ZERO,
    };
    let mut watcher = PollWatcher::new(project, options).unwrap();
    let mut now = std::time::Duration::ZERO;
    bencher.bench_local(|| {
        now += std::time::Duration::from_millis(1);
        watcher.poll(now).unwrap().len()
    });
}
