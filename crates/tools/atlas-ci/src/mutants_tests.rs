use std::fs;
use std::path::Path;

use crate::mutants::{
    all_crates, parse_args, prepare_tree, read_outcome, run_with, Args, Outcome, ToolFn,
};
use crate::repo::Repo;
use crate::test_support::{git, words, Fixture};

/// A fake `cargo mutants`: writes a result for the crates named in `results` (crate, survivors);
/// a crate not listed leaves nothing behind.
fn fake(
    results: &'static [(&'static str, &'static [&'static str])],
) -> impl Fn(&Repo, &str, &Path) -> Result<Vec<String>, String> {
    move |_, name, dir| {
        if let Some((_, missed)) = results.iter().find(|(n, _)| *n == name) {
            let out = dir.join("mutants.out");
            fs::create_dir_all(&out).unwrap();
            fs::write(out.join("outcomes.json"), "{}").unwrap();
            if !missed.is_empty() {
                fs::write(out.join("missed.txt"), missed.join("\n")).unwrap();
            }
        }
        Ok(vec![format!("tool ran for {name}")])
    }
}

fn run(fixture: &Fixture, args: &str, tool: &ToolFn) -> (crate::report::Report, String) {
    let mut out = Vec::new();
    let report = run_with(&fixture.repo(), &words(args), tool, &mut out).unwrap();
    (report, String::from_utf8(out).unwrap())
}

#[test]
fn arguments_parse_with_commas_repeats_and_a_limit() {
    assert_eq!(
        parse_args(&words("--package a,b -p c --max-survivors 0")).unwrap(),
        Args {
            packages: words("a b c"),
            all: false,
            max_survivors: Some(0),
            in_place: false,
        }
    );
    assert!(parse_args(&words("--all")).unwrap().all);
    assert!(parse_args(&words("--all --in-place")).unwrap().in_place);
    assert_eq!(parse_args(&[]).unwrap(), Args::default());
}

#[test]
fn bad_arguments_are_errors() {
    assert!(parse_args(&words("--package")).is_err());
    assert!(parse_args(&words("--max-survivors many")).is_err());
    assert!(parse_args(&words("--max-survivors")).is_err());
    assert!(parse_args(&words("--bogus")).is_err());
}

#[test]
fn no_crate_selected_cannot_run() {
    let fixture = Fixture::new();
    let mut out = Vec::new();
    let error = run_with(&fixture.repo(), &[], &fake(&[]), &mut out).unwrap_err();
    assert!(error.contains("--package"));
}

#[test]
fn survivors_are_listed_per_crate_and_counted() {
    let fixture = Fixture::new();
    let (report, out) = run(
        &fixture,
        "--package a,b",
        &fake(&[("a", &["x.rs:1: replace", "y.rs:2: delete"]), ("b", &[])]),
    );
    assert!(!report.failed(), "no limit given, survivors do not fail");
    assert!(
        out.contains(
            "== mutants: a ==\ntool ran for a\na : 2 survivors (list: target/mutants/a.txt)"
        ),
        "{out}"
    );
    assert!(out.contains("b : 0 survivors"));
    let list = fs::read_to_string(fixture.root().join("target/mutants/a.txt")).unwrap();
    assert_eq!(list, "x.rs:1: replace\ny.rs:2: delete\n");
    assert_eq!(
        fs::read_to_string(fixture.root().join("target/mutants/b.txt")).unwrap(),
        ""
    );
}

#[test]
fn more_survivors_than_the_limit_fail_and_the_limit_itself_passes() {
    let fixture = Fixture::new();
    let tool = fake(&[("a", &["one", "two"]), ("b", &["one"])]);
    let (report, _) = run(&fixture, "--package a,b --max-survivors 1", &tool);
    assert_eq!(report.lines(), ["too many survivors: a"]);
    assert!(report.failed());
    let (report, _) = run(&fixture, "--package a,b --max-survivors 2", &tool);
    assert!(!report.failed());
}

#[test]
fn a_crate_without_a_result_fails_even_without_a_limit() {
    let fixture = Fixture::new();
    let (report, out) = run(&fixture, "--package a,ghost", &fake(&[("a", &[])]));
    assert!(report.failed());
    assert!(out.contains("ghost : cargo-mutants produced no result"));
    assert_eq!(report.lines(), ["no result from cargo-mutants: ghost"]);
    assert!(!fixture.root().join("target/mutants/ghost.txt").exists());
}

#[test]
fn all_means_every_crate_folder_by_name() {
    let fixture = Fixture::new()
        .with("crates/core/zeta/Cargo.toml", "")
        .with("crates/tools/alpha/Cargo.toml", "")
        .with("crates/core/loose-file.txt", "");
    assert_eq!(all_crates(&fixture.repo()), ["alpha", "zeta"]);
    let (_, out) = run(&fixture, "--all", &fake(&[("alpha", &[]), ("zeta", &[])]));
    assert!(out.find("alpha").unwrap() < out.find("zeta").unwrap());
}

#[test]
fn a_tool_that_cannot_start_stops_the_run() {
    let fixture = Fixture::new();
    let mut out = Vec::new();
    let broken = |_: &Repo, _: &str, _: &Path| -> Result<Vec<String>, String> {
        Err("cannot start cargo".into())
    };
    assert!(run_with(&fixture.repo(), &words("--package a"), &broken, &mut out).is_err());
}

#[test]
fn read_outcome_distinguishes_no_result_from_zero_survivors() {
    let fixture = Fixture::new().with("r/mutants.out/outcomes.json", "{}");
    assert_eq!(
        read_outcome(&fixture.root().join("r")),
        Outcome::Survivors(vec![])
    );
    assert_eq!(
        read_outcome(&fixture.root().join("missing")),
        Outcome::NoResult
    );
}

fn git_fixture() -> Fixture {
    let dir = Fixture::new()
        .with(
            ".gitignore",
            "target/
.worktrees/
*.log
build/
",
        )
        .with(
            "crates/core/a/src/lib.rs",
            "pub fn f() {}
",
        );
    git(dir.root(), &["init", "-q", "-b", "main"]);
    git(dir.root(), &["add", "-A"]);
    git(dir.root(), &["commit", "-q", "-m", "base"]);
    dir
}

#[test]
fn mutants_copy_skips_worktrees_target_and_ignored_files() {
    let dir = git_fixture();
    dir.write("target/junk.bin", b"x");
    dir.write("crates/core/a/target/deep.bin", b"x");
    dir.write(".worktrees/other/locked.bin", b"x");
    dir.write("notes.log", b"x");
    dir.write("build/out.o", b"x");
    let tree = prepare_tree(&dir.repo(), false).unwrap();
    assert_eq!(tree.root(), dir.root().join("target/mutants/tree"));
    assert!(tree.is_file("crates/core/a/src/lib.rs"));
    for gone in ["target", ".worktrees", "notes.log", "build"] {
        assert!(!tree.exists(gone), "{gone} was copied");
    }
    assert!(!tree.exists("crates/core/a/target/deep.bin"));
}

#[test]
fn mutants_copy_includes_untracked_files_that_are_not_ignored() {
    let dir = git_fixture();
    dir.write(
        "crates/core/a/src/new.rs",
        b"pub fn n() {}
",
    );
    let tree = prepare_tree(&dir.repo(), false).unwrap();
    assert!(tree.is_file("crates/core/a/src/new.rs"));
}

#[test]
fn mutants_in_place_uses_the_real_tree_without_copying() {
    let dir = git_fixture();
    let tree = prepare_tree(&dir.repo(), true).unwrap();
    assert_eq!(tree.root(), dir.root());
    assert!(!dir.root().join("target/mutants/tree").exists());
}

/// Makes `ignored/` something a tree walk cannot read: no permissions on Unix, a file kept open
/// without sharing on Windows. The returned value keeps it so until dropped.
#[cfg(unix)]
fn lock_ignored(dir: &Fixture) -> impl Drop {
    use std::os::unix::fs::PermissionsExt;
    dir.write("ignored/secret.bin", b"x");
    let path = dir.root().join("ignored");
    fs::set_permissions(&path, fs::Permissions::from_mode(0)).unwrap();
    struct Restore(std::path::PathBuf);
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
        }
    }
    Restore(path)
}

#[cfg(windows)]
fn lock_ignored(dir: &Fixture) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    dir.write("ignored/secret.bin", b"x");
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(dir.root().join("ignored/secret.bin"))
        .unwrap()
}

#[test]
fn mutants_copy_survives_an_unreadable_ignored_folder() {
    let dir = git_fixture();
    fs::write(
        dir.root().join(".gitignore"),
        "target/
ignored/
",
    )
    .unwrap();
    git(dir.root(), &["add", "-A"]);
    git(dir.root(), &["commit", "-q", "-m", "ignore"]);
    let _lock = lock_ignored(&dir);
    let tree = prepare_tree(&dir.repo(), false).unwrap();
    assert!(tree.is_file("crates/core/a/src/lib.rs"));
    assert!(!tree.exists("ignored"));
}

/// A small deterministic generator for the property test.
fn next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state >> 33
}

#[test]
fn the_copy_set_equals_git_ls_files_for_random_trees_and_ignore_patterns() {
    const NAMES: [&str; 5] = ["a", "b", "src", "build", "x.log"];
    const PATTERNS: [&str; 6] = ["*.log", "build/", "/b", "src/a", "a/", "*.tmp"];
    // One repository for every seed: its tree and `.gitignore` are rewritten per seed (L-ci-30).
    let dir = Fixture::new();
    git(dir.root(), &["init", "-q", "-b", "main"]);
    for seed in 0..12_u64 {
        let mut state = seed + 1;
        let ignore: Vec<&str> = PATTERNS
            .iter()
            .copied()
            .filter(|_| next(&mut state).is_multiple_of(2))
            .collect();
        for entry in fs::read_dir(dir.root()).unwrap().flatten() {
            if entry.file_name() != ".git" {
                let path = entry.path();
                if path.is_dir() {
                    fs::remove_dir_all(path).unwrap();
                } else {
                    fs::remove_file(path).unwrap();
                }
            }
        }
        dir.write(
            ".gitignore",
            format!(
                "target/
{}
",
                ignore.join(
                    "
"
                )
            )
            .as_bytes(),
        );
        let mut files = Vec::new();
        for _ in 0..(5 + next(&mut state) % 10) {
            let depth = 1 + next(&mut state) % 3;
            let mut parts: Vec<&str> = (0..depth)
                .map(|_| NAMES[(next(&mut state) % 5) as usize])
                .collect();
            parts.push(["f.rs", "g.txt", "h.tmp"][(next(&mut state) % 3) as usize]);
            files.push(parts.join("/"));
        }
        files.sort();
        files.dedup();
        // a file may not share its name with a folder of another file
        let all = files.clone();
        files.retain(|f| !all.iter().any(|o| o.starts_with(&format!("{f}/"))));
        for f in &files {
            dir.write(f, b"x");
        }
        dir.write("target/junk.bin", b"x");
        let listing = git(dir.root(), &["ls-files", "-co", "--exclude-standard"]);
        let mut expected: Vec<String> = listing.lines().map(str::to_string).collect();
        expected.sort();
        let tree = prepare_tree(&dir.repo(), false).unwrap();
        let mut copied = walk_all(tree.root());
        copied.sort();
        assert_eq!(
            copied, expected,
            "seed {seed}, ignore {ignore:?}, files {files:?}"
        );
    }
}

fn walk_all(root: &Path) -> Vec<String> {
    fn go(dir: &Path, prefix: &str, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if entry.path().is_dir() {
                go(&entry.path(), &format!("{name}/"), out);
            } else {
                out.push(name);
            }
        }
    }
    let mut out = Vec::new();
    go(root, "", &mut out);
    out
}
