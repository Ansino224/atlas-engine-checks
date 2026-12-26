use std::collections::BTreeMap;
use std::process::Command;

use crate::content_loss::{check, check_against, check_with, parse_allowed, History};
use crate::test_support::{lines_of, Fixture};

struct Fake {
    numstat: String,
    old: BTreeMap<String, usize>,
}

impl History for Fake {
    fn numstat(&self) -> Result<String, String> {
        Ok(self.numstat.clone())
    }
    fn old_line_count(&self, path: &str) -> Option<usize> {
        self.old.get(path).copied()
    }
}

fn fake(numstat: &str, old: &[(&str, usize)]) -> Fake {
    Fake {
        numstat: numstat.to_string(),
        old: old.iter().map(|(p, n)| ((*p).to_string(), *n)).collect(),
    }
}

fn run_fake(numstat: &str, old: &[(&str, usize)]) -> crate::report::Report {
    let fixture = Fixture::new();
    check_with(&fixture.repo(), &fake(numstat, old)).unwrap()
}

#[test]
fn no_changes_pass_with_zero_files() {
    let report = run_fake("", &[]);
    assert_eq!(
        report.lines(),
        ["content loss OK (0 changed files compared with HEAD)"]
    );
}

#[test]
fn losing_more_than_half_of_a_big_file_fails_with_the_full_message() {
    let report = run_fake("3\t60\tdocs/a.md\n", &[("docs/a.md", 100)]);
    assert!(report.failed());
    assert_eq!(
        report.lines(),
        ["error: docs/a.md lost 60 of 100 lines (and gained 3); if this rewrite is meant, list the path in scripts/content-loss-allowed.txt with the reason"]
    );
}

#[test]
fn losing_exactly_half_passes_and_one_more_fails() {
    assert!(!run_fake("0\t50\ta.md\n", &[("a.md", 100)]).failed());
    assert!(run_fake("0\t51\ta.md\n", &[("a.md", 100)]).failed());
}

#[test]
fn fewer_than_fifteen_removed_lines_never_fail() {
    assert!(!run_fake("0\t14\ta.md\n", &[("a.md", 15)]).failed());
    assert!(run_fake("0\t15\ta.md\n", &[("a.md", 15)]).failed());
}

#[test]
fn a_file_that_had_fewer_than_fifteen_lines_is_not_judged() {
    assert!(!run_fake("0\t14\ta.md\n", &[("a.md", 14)]).failed());
}

#[test]
fn binary_files_and_garbage_lines_are_skipped_and_not_counted() {
    let report = run_fake("-\t-\timg.png\nnot a numstat line\nx\ty\tz.md\n", &[]);
    assert_eq!(
        report.lines(),
        ["content loss OK (0 changed files compared with HEAD)"]
    );
}

#[test]
fn a_new_file_or_unknown_old_version_is_counted_but_not_judged() {
    let report = run_fake("0\t99\tnew.md\n", &[]);
    assert!(!report.failed());
    assert_eq!(
        report.lines(),
        ["content loss OK (1 changed files compared with HEAD)"]
    );
}

#[test]
fn the_allowed_file_exempts_a_path_and_comments_are_ignored() {
    let fixture = Fixture::new().with(
        "scripts/content-loss-allowed.txt",
        "# header\ndocs/a.md  # rewritten on purpose\n",
    );
    let history = fake(
        "0\t60\tdocs/a.md\n0\t60\tdocs/b.md\n",
        &[("docs/a.md", 100), ("docs/b.md", 100)],
    );
    let report = check_with(&fixture.repo(), &history).unwrap();
    assert_eq!(report.lines().len(), 1);
    assert!(report.lines()[0].starts_with("error: docs/b.md "));
}

#[test]
fn allowed_file_parsing_strips_comments_and_blank_lines() {
    assert_eq!(
        parse_allowed("# a\n\n  x/y.md  # why\nz.md\n   \n"),
        ["x/y.md", "z.md"]
    );
}

#[test]
fn a_prefix_of_an_allowed_path_is_not_allowed() {
    let fixture = Fixture::new().with("scripts/content-loss-allowed.txt", "docs/a.md.old\n");
    let history = fake("0\t60\tdocs/a.md\n", &[("docs/a.md", 100)]);
    assert!(check_with(&fixture.repo(), &history).unwrap().failed());
}

#[test]
fn findings_come_in_the_order_git_listed_them() {
    let report = run_fake(
        "0\t60\tb.md\n0\t60\ta.md\n",
        &[("a.md", 100), ("b.md", 100)],
    );
    assert!(report.lines()[0].contains("b.md"));
    assert!(report.lines()[1].contains("a.md"));
}

#[test]
fn a_failing_history_is_an_error_not_a_pass() {
    struct Broken;
    impl History for Broken {
        fn numstat(&self) -> Result<String, String> {
            Err("no git".into())
        }
        fn old_line_count(&self, _: &str) -> Option<usize> {
            None
        }
    }
    let fixture = Fixture::new();
    assert_eq!(check_with(&fixture.repo(), &Broken).unwrap_err(), "no git");
}

// A real git repository.

fn git(fixture: &Fixture, args: &[&str]) -> bool {
    Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(fixture.root())
        .output()
        .is_ok_and(|o| o.status.success())
}

fn committed(files: &[(&str, String)]) -> Option<Fixture> {
    let mut fixture = Fixture::new();
    for (path, text) in files {
        fixture = fixture.with(path, text);
    }
    if !(git(&fixture, &["init", "-q"])
        && git(&fixture, &["add", "-A"])
        && git(&fixture, &["commit", "-q", "-m", "x"]))
    {
        return None; // no git on this machine
    }
    Some(fixture)
}

#[test]
fn real_git_detects_an_overwrite_and_accepts_an_extension() {
    let Some(fixture) = committed(&[("docs/a.md", lines_of(40)), ("docs/b.md", lines_of(40))])
    else {
        return;
    };
    fixture.write("docs/a.md", lines_of(5).as_bytes());
    fixture.write("docs/b.md", format!("{}more\n", lines_of(40)).as_bytes());
    let report = check(&fixture.repo()).unwrap();
    assert!(report.failed());
    assert_eq!(report.lines().len(), 1);
    assert!(report.lines()[0].starts_with("error: docs/a.md lost 35 of 40 lines (and gained 0)"));
}

#[test]
fn real_git_counts_blank_lines_of_the_old_version() {
    // 10 text lines and 30 blank ones: removing the 30 blank ones is 75 percent of the file.
    let old = format!("{}{}", lines_of(10), "\n".repeat(30));
    let Some(fixture) = committed(&[("a.md", old)]) else {
        return;
    };
    fixture.write("a.md", lines_of(10).as_bytes());
    assert!(check(&fixture.repo()).unwrap().failed());
}

#[test]
fn real_git_passes_a_clean_tree_and_a_deleted_small_file() {
    let Some(fixture) = committed(&[("a.md", lines_of(40)), ("small.md", lines_of(3))]) else {
        return;
    };
    let report = check(&fixture.repo()).unwrap();
    assert_eq!(
        report.lines(),
        ["content loss OK (0 changed files compared with HEAD)"]
    );
    std::fs::remove_file(fixture.root().join("small.md")).unwrap();
    let report = check(&fixture.repo()).unwrap();
    assert_eq!(
        report.lines(),
        ["content loss OK (1 changed files compared with HEAD)"]
    );
}

#[test]
fn outside_a_repository_the_command_cannot_run() {
    let fixture = Fixture::new();
    if Command::new("git").arg("--version").output().is_err() {
        return;
    }
    // A temporary folder is normally not inside another repository.
    if git(&fixture, &["rev-parse", "--git-dir"]) {
        return;
    }
    assert!(check(&fixture.repo()).is_err());
}

#[test]
fn content_loss_with_base_compares_with_the_merge_base() {
    let Some(fixture) = committed(&[("docs/a.md", lines_of(40))]) else {
        return;
    };
    let commit = |message: &str| {
        git(&fixture, &["add", "-A"]) && git(&fixture, &["commit", "-q", "-m", message])
    };
    assert!(git(&fixture, &["branch", "-M", "trunk"]) && git(&fixture, &["branch", "work"]));
    // The base moves on after the fork: a file the branch never had is not a loss of the branch.
    fixture.write("docs/c.md", lines_of(40).as_bytes());
    assert!(commit("trunk moves"));
    assert!(git(&fixture, &["checkout", "-q", "work"]));
    // The branch commits a loss: HEAD already has it, so only the merge base shows it.
    fixture.write("docs/a.md", lines_of(5).as_bytes());
    assert!(commit("loss"));
    let head = check(&fixture.repo()).unwrap();
    assert!(!head.failed(), "{:?}", head.lines());
    let report = check_against(&fixture.repo(), Some("trunk")).unwrap();
    assert!(report.failed());
    assert_eq!(report.lines().len(), 1, "{:?}", report.lines());
    assert!(report.lines()[0].starts_with("error: docs/a.md lost 35 of 40 lines (and gained 0)"));
    // Without a base the check is the one against HEAD.
    assert_eq!(
        check_against(&fixture.repo(), None).unwrap().lines(),
        head.lines()
    );
    // A clean branch passes and says what it compared with.
    let Some(clean) = committed(&[("a.md", lines_of(40))]) else {
        return;
    };
    assert!(git(&clean, &["tag", "base"]));
    let ok = check_against(&clean.repo(), Some("base")).unwrap();
    assert!(!ok.failed());
    assert!(
        ok.lines()[0].contains("merge base of base"),
        "{:?}",
        ok.lines()
    );
    assert!(check_against(&clean.repo(), Some("no-such-revision")).is_err());
}
