//! Helpers for tests: a temporary repository on disk that removes itself, and git repositories
//! built once per test binary and copied for each test. Shared with the tests of `atlas-ci` and
//! `atlas-ci-checks` through the `test-support` feature, which only their dev-dependencies turn on.
#![expect(
    clippy::unwrap_used,
    clippy::missing_panics_doc,
    clippy::new_without_default,
    clippy::return_self_not_must_use,
    reason = "test helpers (the module is not `cfg(test)` alone, so clippy reads it as library \
              code): a failure fails the test that called them"
)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use crate::repo::Repo;

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// The git templates of this test binary, by key.
static TEMPLATES: Mutex<BTreeMap<String, PathBuf>> = Mutex::new(BTreeMap::new());

/// The folder name of a template starts with this, then the process id and the key.
const TEMPLATE_PREFIX: &str = "atlas-ci-template-"; // fixed: the folder names of the templates

/// A template folder of another process older than this is left over and removed.
const STALE: Duration = Duration::from_hours(6); // fixed: longer than any test run

/// Runs git with a fixed author in `root`; panics when it fails. Returns its standard output.
pub fn git(root: &Path, args: &[&str]) -> String {
    let out = crate::quiet::command("git")
        .args(["-c", "user.email=t@t", "-c", "user.name=t"])
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).to_string()
}

/// The words of `text`, split at white space: a command line for the parsers.
pub fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_string).collect()
}

/// How long [`wait_until`] waits before it fails the test: a guard against a hang only, never a
/// speed claim (three agents' builds stretched short guards past, 2026-12-06).
pub const DEADLINE: Duration = Duration::from_mins(5); // fixed: a hang guard, see above

/// Waits until `done` is true; fails the test after [`DEADLINE`].
pub fn wait_until(what: &str, done: &dyn Fn() -> bool) {
    let began = std::time::Instant::now();
    while !done() {
        assert!(began.elapsed() < DEADLINE, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Copies the folder `from` into `to` with everything below it.
fn copy_all(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_all(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// Removes the templates other test processes left behind (a process never drops its own).
fn sweep_stale_templates() {
    let own = format!("{TEMPLATE_PREFIX}{}-", std::process::id());
    let Ok(entries) = fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > STALE);
        if name.starts_with(TEMPLATE_PREFIX) && !name.starts_with(&own) && old {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// The template repository of `key`: built on the first call in this process (`files` committed
/// on `main`, then `branch` checked out when given), the same folder afterwards.
fn template(key: &str, files: &[(&str, &str)], branch: Option<&str>) -> PathBuf {
    let mut templates = TEMPLATES.lock().unwrap();
    if let Some(path) = templates.get(key) {
        return path.clone();
    }
    sweep_stale_templates();
    let root = std::env::temp_dir().join(format!("{TEMPLATE_PREFIX}{}-{key}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for (rel, content) in files {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "base"]);
    if let Some(branch) = branch {
        git(&root, &["checkout", "-q", "-b", branch]);
    }
    templates.insert(key.to_string(), root.clone());
    root
}

/// A temporary folder with files written from relative paths; removed when dropped.
pub struct Fixture {
    root: PathBuf,
}

impl Fixture {
    /// An empty temporary repository.
    pub fn new() -> Self {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("atlas-ci-test-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    /// A git repository with `files` committed on `main` (and `branch` checked out when given),
    /// copied by plain file copy from a template built once per test binary, so the test starts
    /// no git process to make it (L-ci-30). One `key` always names the same files.
    pub fn git_copy(key: &str, files: &[(&str, &str)], branch: Option<&str>) -> Self {
        let source = template(key, files, branch);
        let dir = Self::new();
        copy_all(&source, dir.root());
        dir
    }

    /// Writes a file (creating folders), returning the fixture for chaining.
    pub fn with(self, rel: &str, content: &str) -> Self {
        self.write(rel, content.as_bytes());
        self
    }

    /// Writes raw bytes to a file, creating folders.
    pub fn write(&self, rel: &str, bytes: &[u8]) {
        let path = self.repo().path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    /// The repository view of this folder.
    pub fn repo(&self) -> Repo {
        Repo::open(self.root.clone())
    }

    /// The root folder.
    pub fn root(&self) -> &std::path::Path {
        &self.root
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// The real repository this crate lives in.
pub fn real_repo() -> Repo {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut root = PathBuf::new();
    for part in here.components() {
        if part == std::path::Component::ParentDir {
            root.pop();
        } else {
            root.push(part);
        }
    }
    root.pop(); // crates/tools/atlas-ci-core -> crates/tools
    root.pop(); // -> crates
    root.pop(); // -> the repository
    Repo::open(root)
}

/// `count` lines `line 0`, `line 1`, ... joined with newlines and a final newline.
pub fn lines_of(count: usize) -> String {
    use std::fmt::Write;
    let mut text = String::new();
    for i in 0..count {
        let _ = writeln!(text, "line {i}");
    }
    text
}
