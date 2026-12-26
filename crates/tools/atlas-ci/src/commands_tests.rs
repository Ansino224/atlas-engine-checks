use crate::repo::Repo;
use crate::report::Report;
use crate::test_support::{words, Fixture};
use crate::{execute_with, usage, Command};

#[expect(clippy::unnecessary_wraps, reason = "the signature of a command")]
fn pass(_: &Repo, _: &[String]) -> Result<Report, String> {
    let mut report = Report::new();
    report.note("fine");
    Ok(report)
}

#[expect(clippy::unnecessary_wraps, reason = "the signature of a command")]
fn fail(_: &Repo, _: &[String]) -> Result<Report, String> {
    let mut report = Report::new();
    report.error("bad");
    Ok(report)
}

fn broken(_: &Repo, _: &[String]) -> Result<Report, String> {
    Err("cannot read x".to_string())
}

#[expect(clippy::unnecessary_wraps, reason = "the signature of a command")]
fn echo(repo: &Repo, rest: &[String]) -> Result<Report, String> {
    let mut report = Report::new();
    report.note(format!("{}|{}", repo.root().display(), rest.join(",")));
    Ok(report)
}

const TABLE: &[Command] = &[
    Command {
        name: "pass",
        summary: "always passes",
        run: pass,
    },
    Command {
        name: "fail",
        summary: "always fails",
        run: fail,
    },
    Command {
        name: "broken",
        summary: "cannot run",
        run: broken,
    },
    Command {
        name: "echo",
        summary: "prints its input",
        run: echo,
    },
];

fn repo_fixture() -> Fixture {
    Fixture::new().with("Cargo.toml", "[workspace]\n")
}

#[test]
fn a_passing_command_exits_zero_and_prints_its_lines() {
    let fixture = repo_fixture();
    let outcome = execute_with(TABLE, &words("pass"), fixture.root());
    assert_eq!(outcome.code, 0);
    assert_eq!(outcome.stdout, ["fine"]);
    assert!(outcome.stderr.is_empty());
}

#[test]
fn a_failing_command_exits_one() {
    let fixture = repo_fixture();
    let outcome = execute_with(TABLE, &words("fail"), fixture.root());
    assert_eq!(outcome.code, 1);
    assert_eq!(outcome.stdout, ["error: bad"]);
}

#[test]
fn a_command_that_cannot_run_exits_two_with_its_message_on_stderr() {
    let fixture = repo_fixture();
    let outcome = execute_with(TABLE, &words("broken"), fixture.root());
    assert_eq!(outcome.code, 2);
    assert!(outcome.stdout.is_empty());
    assert_eq!(outcome.stderr, ["atlas-ci broken: cannot read x"]);
}

#[test]
fn an_unknown_command_exits_two_and_shows_the_usage() {
    let fixture = repo_fixture();
    let outcome = execute_with(TABLE, &words("nope"), fixture.root());
    assert_eq!(outcome.code, 2);
    assert_eq!(outcome.stderr[0], "atlas-ci: unknown command 'nope'");
    assert!(outcome.stderr.iter().any(|line| line.contains("echo")));
}

#[test]
fn no_command_exits_two() {
    let fixture = repo_fixture();
    let outcome = execute_with(TABLE, &[], fixture.root());
    assert_eq!(outcome.code, 2);
    assert_eq!(outcome.stderr[0], "atlas-ci: no command given");
}

#[test]
fn help_prints_the_usage_on_stdout_and_exits_zero() {
    let fixture = repo_fixture();
    let outcome = execute_with(TABLE, &words("--help"), fixture.root());
    assert_eq!(outcome.code, 0);
    assert_eq!(outcome.stdout, usage(TABLE));
    assert!(outcome.stderr.is_empty());
}

#[test]
fn usage_lists_commands_sorted_with_aligned_summaries() {
    let lines = usage(TABLE);
    assert_eq!(lines[0], "usage: atlas-ci <command> [--root DIR]");
    assert_eq!(lines[2], "commands:");
    assert_eq!(lines[3], "  broken  cannot run");
    assert_eq!(lines[4], "  echo    prints its input");
    assert_eq!(lines[5], "  fail    always fails");
    assert_eq!(lines[6], "  pass    always passes");
}

#[test]
fn the_root_is_found_from_a_subfolder() {
    let fixture = repo_fixture().with("crates/a/x.txt", "");
    let sub = fixture.root().join("crates").join("a");
    let outcome = execute_with(TABLE, &words("echo"), &sub);
    assert_eq!(outcome.stdout, [format!("{}|", fixture.root().display())]);
}

#[test]
fn root_option_overrides_the_search_and_extra_arguments_reach_the_command() {
    let fixture = Fixture::new();
    let root = fixture.root().display().to_string();
    let args = vec![
        "echo".to_string(),
        "--root".to_string(),
        root.clone(),
        "a".to_string(),
        "b".to_string(),
    ];
    let outcome = execute_with(TABLE, &args, fixture.root());
    assert_eq!(outcome.code, 0);
    assert_eq!(outcome.stdout, [format!("{root}|a,b")]);
}

#[test]
fn the_lock_commands_work_outside_a_repository_and_others_do_not() {
    let fixture = Fixture::new();
    let outcome = crate::execute(&words("lock"), fixture.root());
    assert_eq!(outcome.code, 0, "{:?}", outcome.stderr);
    let outcome = crate::execute(&words("size"), fixture.root());
    assert_eq!(outcome.code, 2);
}

#[test]
fn a_root_with_dots_is_cleaned_so_it_matches_the_paths_of_cargo() {
    use crate::clean_path;
    use std::path::Path;
    assert_eq!(clean_path(Path::new("/a/b/../c/./d")), Path::new("/a/c/d"));
    assert_eq!(clean_path(Path::new("a/../../b")), Path::new("../b"));
    let fixture = repo_fixture().with("scripts/x.txt", "");
    let dotted = format!("{}/scripts/..", fixture.root().display());
    let args = vec!["echo".to_string(), "--root".to_string(), dotted];
    let outcome = execute_with(TABLE, &args, fixture.root());
    assert_eq!(outcome.stdout, [format!("{}|", fixture.root().display())]);
}
