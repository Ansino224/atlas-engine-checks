use std::cell::Cell;
use std::fs;
use std::path::Path;

use atlas_history::Hash;

use crate::test_support::{real_repo, Fixture};
use crate::tools::{install, parse_manifest, run_with, state, Fetch, State};

const ARCHIVE: &[u8] = b"the archive";
const FILE: &[u8] = b"the program";

fn manifest_with(path: &str, member: &str) -> String {
    format!(
        "# tools\n[[tool]]\nname = \"demo\"\nversion = \"1.0\"\nurl = \"https://example.org/demo.zip\"\n\
         sha256 = \"{}\"\nextract = \"{member}\"\nfile_sha256 = \"{}\"\npath = \"{path}\"\n",
        Hash::of(ARCHIVE),
        Hash::of(FILE)
    )
}

fn manifest() -> String {
    manifest_with("demo/demo.exe", "demo-1.0/demo.exe")
}

/// Serves fixed bytes and counts the calls.
struct Fake {
    archive: &'static [u8],
    file: &'static [u8],
    calls: Cell<u32>,
}

impl Fake {
    fn new(archive: &'static [u8], file: &'static [u8]) -> Self {
        Self {
            archive,
            file,
            calls: Cell::new(0),
        }
    }
}

impl Fetch for Fake {
    fn download(&self, _url: &str, dest: &Path) -> Result<(), String> {
        self.calls.set(self.calls.get() + 1);
        fs::write(dest, self.archive).map_err(|e| e.to_string())
    }
    fn unpack(&self, _archive: &Path, member: &str, into: &Path) -> Result<(), String> {
        let target = into.join(member);
        fs::create_dir_all(target.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::write(target, self.file).map_err(|e| e.to_string())
    }
}

fn args(word: &str) -> Vec<String> {
    vec![word.to_string()]
}

fn text(report: &crate::report::Report) -> String {
    report.lines().join("\n")
}

#[test]
fn a_manifest_parses_and_a_damaged_one_is_an_error_naming_the_line() {
    let tools = parse_manifest(&manifest()).unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "demo");
    assert_eq!(tools[0].path, "demo/demo.exe");
    assert_eq!(tools[0].archive_sha256, Hash::of(ARCHIVE));
    let damaged = manifest().replace("name = \"demo\"", "name = demo");
    assert!(parse_manifest(&damaged).unwrap_err().contains("line 3"));
    let bad_hash = manifest().replace(&Hash::of(ARCHIVE).to_string(), "abc");
    assert!(parse_manifest(&bad_hash).unwrap_err().contains("line 6"));
    let missing = manifest().replace("version = \"1.0\"\n", "");
    assert!(parse_manifest(&missing).unwrap_err().contains("line 2"));
    let unknown = format!("{}colour = \"red\"\n", manifest());
    assert!(parse_manifest(&unknown).unwrap_err().contains("line 10"));
}

#[test]
fn status_reports_missing_installed_and_wrong_hash() {
    let fixture = Fixture::new().with("scripts/tools.toml", &manifest());
    let repo = fixture.repo();
    let fake = Fake::new(ARCHIVE, FILE);
    let report = run_with(&repo, &args("status"), &fake).unwrap();
    assert!(
        text(&report).contains("demo 1.0: missing"),
        "{}",
        text(&report)
    );
    fixture.write(".tools/demo/demo.exe", FILE);
    let report = run_with(&repo, &args("status"), &fake).unwrap();
    assert!(
        text(&report).contains("demo 1.0: installed (.tools/demo/demo.exe)"),
        "{}",
        text(&report)
    );
    fixture.write(".tools/demo/demo.exe", b"something else");
    let report = run_with(&repo, &args("status"), &fake).unwrap();
    assert!(text(&report).contains("wrong hash"), "{}", text(&report));
    assert_eq!(fake.calls.get(), 0, "status never downloads");
}

#[test]
fn install_puts_the_file_in_place_and_cleans_up() {
    let fixture = Fixture::new().with("scripts/tools.toml", &manifest());
    let fake = Fake::new(ARCHIVE, FILE);
    let report = run_with(&fixture.repo(), &args("install"), &fake).unwrap();
    assert!(!report.failed(), "{}", text(&report));
    assert_eq!(
        fs::read(fixture.root().join(".tools/demo/demo.exe")).unwrap(),
        FILE
    );
    let left: Vec<_> = fs::read_dir(fixture.root().join(".tools"))
        .unwrap()
        .collect();
    assert_eq!(left.len(), 1, "only the tool folder remains: {left:?}");
}

#[test]
fn install_with_a_wrong_hash_leaves_no_file() {
    let fixture = Fixture::new().with("scripts/tools.toml", &manifest());
    let bad_archive = Fake::new(b"tampered", FILE);
    let report = run_with(&fixture.repo(), &args("install"), &bad_archive).unwrap();
    assert!(report.failed());
    assert!(text(&report).contains("sha256"), "{}", text(&report));
    assert!(!fixture.root().join(".tools/demo/demo.exe").exists());
    let bad_file = Fake::new(ARCHIVE, b"tampered");
    let report = run_with(&fixture.repo(), &args("install"), &bad_file).unwrap();
    assert!(report.failed());
    assert!(!fixture.root().join(".tools/demo/demo.exe").exists());
    let left: Vec<_> = fs::read_dir(fixture.root().join(".tools"))
        .unwrap()
        .collect();
    assert!(left.is_empty(), "no temporary files: {left:?}");
}

#[test]
fn install_of_an_installed_tool_does_nothing() {
    let fixture = Fixture::new().with("scripts/tools.toml", &manifest());
    fixture.write(".tools/demo/demo.exe", FILE);
    let fake = Fake::new(ARCHIVE, FILE);
    let tools = parse_manifest(&manifest()).unwrap();
    assert_eq!(state(fixture.root(), &tools[0]), State::Installed);
    assert!(!install(fixture.root(), &tools[0], &fake).unwrap());
    assert_eq!(fake.calls.get(), 0);
}

#[test]
fn every_path_of_the_manifest_stays_inside_the_tools_folder() {
    for path in [
        "demo/../x.exe",
        "../demo/demo.exe",
        "/demo/demo.exe",
        "C:/demo/demo.exe",
        "C:demo.exe",
        "demo\\demo.exe",
        "other/demo.exe",
        "demo//demo.exe",
        "",
    ] {
        let result = parse_manifest(&manifest_with(path, "demo-1.0/demo.exe"));
        assert!(result.is_err(), "path {path:?} must be refused");
    }
    assert!(parse_manifest(&manifest_with("demo/bin/demo.exe", "a/b.exe")).is_ok());
    for member in ["../demo.exe", "/demo.exe", "C:/demo.exe", "a\\b.exe"] {
        let result = parse_manifest(&manifest_with("demo/demo.exe", member));
        assert!(result.is_err(), "member {member:?} must be refused");
    }
}

#[test]
fn the_committed_manifest_parses_and_pins_sccache() {
    let repo = real_repo();
    let tools = parse_manifest(&repo.read_text("scripts/tools.toml").unwrap()).unwrap();
    let sccache = tools.iter().find(|t| t.name == "sccache").unwrap();
    assert!(sccache
        .url
        .starts_with("https://github.com/mozilla/sccache/releases/download/"));
    assert_eq!(sccache.path, "sccache/sccache.exe");
}

/// A main checkout with a registered worktree `slot-x` (its `.git` file names the main one).
fn main_and_worktree(manifest: &str) -> (Fixture, Fixture) {
    let main = Fixture::new().with("scripts/tools.toml", manifest);
    let gitdir = main.root().join(".git").join("worktrees").join("slot-x");
    fs::create_dir_all(&gitdir).unwrap();
    let worktree = Fixture::new()
        .with(".git", &format!("gitdir: {}\n", gitdir.display()))
        .with("scripts/tools.toml", manifest);
    (main, worktree)
}

#[test]
fn tools_install_in_a_worktree_never_makes_a_private_sccache() {
    // CI-B, 2026-12-01: `tools install` in a slot put sccache into the slot's own `.tools/`, and
    // the slot then built with a cold private cache.
    let wanted =
        manifest_with("sccache/sccache.exe", "sccache-1.0/sccache.exe").replace("demo", "sccache");
    let (main, worktree) = main_and_worktree(&wanted);
    let report = run_with(
        &worktree.repo(),
        &args("install"),
        &Fake::new(ARCHIVE, FILE),
    )
    .unwrap();
    assert!(!report.failed(), "{}", text(&report));
    assert!(
        !worktree.root().join(".tools").exists(),
        "no private tools folder in the worktree"
    );
    assert_eq!(
        fs::read(main.root().join(".tools/sccache/sccache.exe")).unwrap(),
        FILE
    );
    let status = run_with(&worktree.repo(), &args("status"), &Fake::new(ARCHIVE, FILE)).unwrap();
    assert!(text(&status).contains("installed"), "{}", text(&status));
}
