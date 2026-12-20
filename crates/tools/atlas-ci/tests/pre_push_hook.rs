//! The pre-push hook (`.githooks/pre-push`) run with `sh` against a temporary repository that
//! holds a copy of the hook, a stub progress check, this build of `atlas-ci` in `target/ci-tool`,
//! a stand-in `cargo` first on the hook's `PATH` (the hook builds the tool before it asks) and a
//! fabricated report. The committed repository is built once per test binary for each kind of progress check
//! and copied per test by plain file copy, and the shell is found once (L-ci-30: a process start
//! costs 0.3 to 0.8 s on this machine).

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a failing step of a test should panic"
)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

const ATLAS_CI: &str = env!("CARGO_BIN_EXE_atlas-ci");
static COUNTER: AtomicU32 = AtomicU32::new(0);
/// The committed repository and its short `HEAD`, by `views_ok`.
static TEMPLATES: Mutex<BTreeMap<bool, (PathBuf, String)>> = Mutex::new(BTreeMap::new());
static SHELL: OnceLock<PathBuf> = OnceLock::new();

fn shell() -> PathBuf {
    SHELL.get_or_init(find_shell).clone()
}

fn find_shell() -> PathBuf {
    let candidates = [
        "sh",
        "C:\\Program Files\\Git\\bin\\sh.exe",
        "C:\\Program Files\\Git\\usr\\bin\\sh.exe",
    ];
    for candidate in candidates {
        if Command::new(candidate)
            .arg("-c")
            .arg("exit 0")
            .status()
            .is_ok_and(|s| s.success())
        {
            return PathBuf::from(candidate);
        }
    }
    panic!("no `sh` found: the hook test needs a POSIX shell (Git for Windows ships one)");
}

fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "user.email=t@t", "-c", "user.name=t"])
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

struct Repo {
    root: PathBuf,
    head: String,
}

/// Copies the folder `from` into `to` with everything below it.
fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// Removes the templates other test processes left behind more than six hours ago (a process
/// never removes its own: the statics are not dropped).
fn sweep_stale_templates() {
    let own = format!("atlas-hook-template-{}-", std::process::id());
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
            .is_some_and(|age| age.as_secs() > 6 * 3600);
        if name.starts_with("atlas-hook-template-") && !name.starts_with(&own) && old {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// The committed repository of `views_ok` and its short `HEAD`: the real hook, a progress check
/// that exits with `views_ok`, and `.gitignore`; built on the first call of this process.
fn template(views_ok: bool) -> (PathBuf, String) {
    let mut templates = TEMPLATES.lock().unwrap();
    if let Some(found) = templates.get(&views_ok) {
        return found.clone();
    }
    sweep_stale_templates();
    let root = std::env::temp_dir().join(format!(
        "atlas-hook-template-{}-{views_ok}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join(".githooks")).unwrap();
    fs::create_dir_all(root.join("scripts")).unwrap();
    let hook = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.githooks/pre-push");
    fs::copy(hook, root.join(".githooks/pre-push")).unwrap();
    let exit = i32::from(!views_ok);
    fs::write(
        root.join("scripts/views.py"),
        format!("import sys\nsys.exit({exit})\n"),
    )
    .unwrap();
    fs::write(root.join(".gitignore"), "target/\n").unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "base"]);
    let head = git(&root, &["rev-parse", "--short", "HEAD"]);
    templates.insert(views_ok, (root.clone(), head.clone()));
    (root, head)
}

impl Repo {
    /// A repository with one commit, the real hook, a progress check that `views_ok` decides and
    /// the tool at `tool_dir` (none when `None`; the tool is ignored by git, as in a checkout).
    fn new(views_ok: bool, tool_dir: Option<&str>) -> Self {
        let (source, head) = template(views_ok);
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let root =
            std::env::temp_dir().join(format!("atlas-hook-test-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        copy_dir(&source, &root);
        if let Some(dir) = tool_dir {
            let folder = root.join(dir);
            fs::create_dir_all(&folder).unwrap();
            let target = folder.join(Path::new(ATLAS_CI).file_name().unwrap());
            if fs::hard_link(ATLAS_CI, &target).is_err() {
                fs::copy(ATLAS_CI, &target).unwrap();
            }
        }
        let repo = Self { root, head };
        repo.fake_cargo(false);
        repo
    }

    fn short_head(&self) -> String {
        self.head.clone()
    }

    fn report(&self, commit: &str, tier: &str, passed: bool, dirty: bool) {
        let json = format!(
            "{{\"commit\": \"{commit}\", \"tier\": \"{tier}\", \"passed\": {passed}, \"dirty\": {dirty}, \"wall_seconds\": 5.0, \"steps\": []}}"
        );
        fs::create_dir_all(self.root.join("target/ci")).unwrap();
        fs::write(self.root.join("target/ci/report.json"), json).unwrap();
    }

    /// Puts a stand-in `cargo` first on the hook's `PATH`: it records its arguments in
    /// `target/cargo-args.txt` and fails when `fails` is set (the hook builds the tool with it).
    fn fake_cargo(&self, fails: bool) {
        let bin = self.root.join("target/fake-bin");
        fs::create_dir_all(&bin).unwrap();
        let exit = i32::from(fails);
        fs::write(
            bin.join("cargo"),
            format!("#!/bin/sh\necho \"$@\" >> target/cargo-args.txt\nexit {exit}\n"),
        )
        .unwrap();
    }

    /// What the stand-in `cargo` was called with, one call per line.
    fn cargo_calls(&self) -> String {
        fs::read_to_string(self.root.join("target/cargo-args.txt")).unwrap_or_default()
    }

    fn push(&self, skip: bool) -> Output {
        let mut command = Command::new(shell());
        command.arg(".githooks/pre-push").current_dir(&self.root);
        let bin = self.root.join("target/fake-bin");
        if bin.is_dir() {
            let mut paths = vec![bin];
            paths.extend(std::env::split_paths(
                &std::env::var_os("PATH").unwrap_or_default(),
            ));
            command.env("PATH", std::env::join_paths(paths).unwrap());
        }
        command.env_remove("ATLAS_SKIP_HOOKS");
        if skip {
            command.env("ATLAS_SKIP_HOOKS", "1");
        }
        command.output().unwrap()
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// The one folder of the tool that hooks, wrappers and merge.py run (audit F-003, F-004).
const TOOL: &str = "target/ci-tool/debug";

#[test]
fn pre_push_hook_refuses_when_the_last_t2_is_not_green() {
    let repo = Repo::new(true, Some(TOOL));
    repo.report(&repo.short_head(), "t2", false, false);
    let out = repo.push(false);
    assert!(!out.status.success(), "{}", text(&out));
    let shown = text(&out);
    assert!(shown.contains("FAILED"), "{shown}");
    assert!(shown.contains("ATLAS_SKIP_HOOKS=1"), "{shown}");
}

// The four refusals of a green report that does not answer for HEAD run as four tests (they ran
// in one before 2026-12-01), so they run side by side.
#[test]
fn pre_push_hook_refuses_a_green_report_of_another_commit() {
    let repo = Repo::new(true, Some(TOOL));
    repo.report("0000000", "t2", true, false);
    assert!(!repo.push(false).status.success());
}

#[test]
fn pre_push_hook_refuses_a_green_report_of_another_tier() {
    let repo = Repo::new(true, Some(TOOL));
    repo.report(&repo.short_head(), "t1", true, false);
    assert!(!repo.push(false).status.success());
}

#[test]
fn pre_push_hook_refuses_a_green_report_of_a_dirty_tree() {
    let repo = Repo::new(true, Some(TOOL));
    repo.report(&repo.short_head(), "t2", true, true);
    assert!(!repo.push(false).status.success());
}

#[test]
fn pre_push_hook_refuses_without_a_report() {
    let repo = Repo::new(true, Some(TOOL));
    assert!(!repo.root.join("target/ci/report.json").exists());
    assert!(!repo.push(false).status.success(), "no report");
}

#[test]
fn pre_push_hook_refuses_a_green_t2_that_ran_only_some_steps() {
    let repo = Repo::new(true, Some(TOOL));
    let json = format!(
        "{{\"commit\": \"{}\", \"tier\": \"t2\", \"passed\": true, \"dirty\": false, \"partial\": true, \"wall_seconds\": 5.0, \"steps\": []}}",
        repo.short_head()
    );
    fs::create_dir_all(repo.root.join("target/ci")).unwrap();
    fs::write(repo.root.join("target/ci/report.json"), json).unwrap();
    let out = repo.push(false);
    assert!(!out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("partial run"), "{}", text(&out));
}

#[test]
fn pre_push_hook_passes_with_a_green_t2_for_head() {
    let repo = Repo::new(true, Some(TOOL));
    repo.report(&repo.short_head(), "t2", true, false);
    let out = repo.push(false);
    assert!(out.status.success(), "{}", text(&out));
}

#[test]
fn pre_push_hook_builds_the_one_tool_before_it_asks_for_the_verdict() {
    // Audit F-003: the hook preferred an 18-day-old target/lead-tool binary over the fresh one.
    let repo = Repo::new(true, Some(TOOL));
    fs::create_dir_all(repo.root.join("target/lead-tool/debug")).unwrap();
    fs::write(
        repo.root.join("target/lead-tool/debug/atlas-ci.exe"),
        b"stale",
    )
    .unwrap();
    repo.report(&repo.short_head(), "t2", true, false);
    let out = repo.push(false);
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(
        repo.cargo_calls().trim(),
        "build --locked -q -p atlas-ci --target-dir target/ci-tool"
    );
}

#[test]
fn pre_push_hook_refuses_when_the_tool_does_not_build_and_says_how_to_skip() {
    let repo = Repo::new(true, Some(TOOL));
    repo.fake_cargo(true);
    repo.report(&repo.short_head(), "t2", true, false);
    let out = repo.push(false);
    assert!(!out.status.success());
    let shown = text(&out);
    assert!(shown.contains("cannot build atlas-ci"), "{shown}");
    assert!(shown.contains("ATLAS_SKIP_HOOKS=1"), "{shown}");
}

#[test]
fn pre_push_hook_refuses_without_a_built_tool_and_says_how_to_build_one() {
    let repo = Repo::new(true, None);
    repo.report(&repo.short_head(), "t2", true, false);
    let out = repo.push(false);
    assert!(!out.status.success());
    let shown = text(&out);
    assert!(shown.contains("cargo build -p atlas-ci"), "{shown}");
    assert!(shown.contains("ATLAS_SKIP_HOOKS=1"), "{shown}");
}

#[test]
fn pre_push_hook_still_runs_the_progress_check() {
    let repo = Repo::new(false, Some(TOOL));
    repo.report(&repo.short_head(), "t2", true, false);
    assert!(!repo.push(false).status.success());
}

#[test]
fn pre_push_hook_is_skipped_by_the_env_variable() {
    let repo = Repo::new(false, None);
    repo.report("0000000", "t2", false, true);
    let out = repo.push(true);
    assert!(out.status.success(), "{}", text(&out));
}
