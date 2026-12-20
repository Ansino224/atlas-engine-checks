//! Tests of the command line as a function.

use std::path::PathBuf;

use crate::testutil::{doc, Scratch};
use crate::{execute, parse_args, Command, Mode};

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn code(result: &atlas_core::Result<Command>) -> String {
    result.as_ref().unwrap_err().code().to_string()
}

#[test]
fn commands_and_the_folder_are_read() {
    assert_eq!(
        parse_args(&args(&["check"])).unwrap(),
        Command::Run {
            mode: Mode::Check,
            folder: PathBuf::from(".")
        }
    );
    assert_eq!(
        parse_args(&args(&["build", "game"])).unwrap(),
        Command::Run {
            mode: Mode::Build,
            folder: PathBuf::from("game")
        }
    );
    for help in ["help", "--help", "-h"] {
        assert_eq!(parse_args(&args(&[help])).unwrap(), Command::Help);
    }
}

#[test]
fn bad_command_lines_are_usage_errors() {
    for bad in [
        &[][..],
        &["frobnicate"],
        &["check", "a", "b"],
        &["check", "--fast"],
        &["", "x"],
    ] {
        let result = parse_args(&args(bad));
        assert_eq!(code(&result), "ATL-CLI-0001", "{bad:?}");
    }
}

#[test]
fn help_exits_with_zero() {
    let outcome = execute(&args(&["help"]), &std::env::temp_dir());
    assert_eq!(outcome.code, 0);
    assert!(outcome.stdout[0].starts_with("atlas:"));
    assert!(outcome.stdout.iter().any(|l| l.contains("check [folder]")));
    assert!(outcome.stderr.is_empty());
}

#[test]
fn a_usage_error_exits_with_two_and_says_the_code() {
    let outcome = execute(&args(&["nope"]), &std::env::temp_dir());
    assert_eq!(outcome.code, 2);
    assert!(outcome.stdout.is_empty());
    assert!(
        outcome.stderr[0].contains("ATL-CLI-0001"),
        "{:?}",
        outcome.stderr
    );
}

#[test]
fn a_missing_folder_exits_with_two() {
    let dir = Scratch::new();
    let outcome = execute(&args(&["check", "nowhere"]), dir.path());
    assert_eq!(outcome.code, 2);
    assert!(
        outcome.stderr[0].contains("ATL-ASSET-0005"),
        "{:?}",
        outcome.stderr
    );
}

#[test]
fn a_good_project_passes_and_the_second_run_reports_the_cache() {
    let dir = Scratch::new();
    dir.write("game/a.atl", &doc("id: \"aaa_aaaaa\""));
    dir.write("game/b.atl", &doc("n: 1"));
    let first = execute(&args(&["check", "game"]), dir.path());
    assert_eq!(first.code, 0, "{first:?}");
    assert_eq!(
        first.stdout.last().unwrap(),
        "atlas check: 2 documents (2 ran, 0 from the cache), all ok"
    );
    let second = execute(&args(&["check", "game"]), dir.path());
    assert_eq!(
        second.stdout.last().unwrap(),
        "atlas check: 2 documents (0 ran, 2 from the cache), all ok"
    );
}

#[test]
fn a_project_with_errors_exits_with_one_and_lists_them() {
    let dir = Scratch::new();
    dir.write("good.atl", &doc("n: 1"));
    dir.write("bad.atl", "not a document");
    let outcome = execute(&args(&["build"]), dir.path());
    assert_eq!(outcome.code, 1);
    assert_eq!(outcome.stdout.len(), 3, "{:?}", outcome.stdout);
    assert!(
        outcome.stdout[0].starts_with("error: bad.atl: ATL-FORMAT-"),
        "{:?}",
        outcome.stdout
    );
    assert_eq!(
        outcome.stdout[2],
        "atlas build: 2 documents (2 ran, 0 from the cache)"
    );
    assert!(outcome.stderr[0].contains("ATL-CLI-0002"));
    assert!(outcome.stderr[0].contains("1 of 2"));
}

#[test]
fn cli_version_prints_engine_and_run_protocol() {
    let want = format!(
        "atlas {} run-protocol {}",
        env!("CARGO_PKG_VERSION"),
        crate::RUN_PROTOCOL
    );
    for flag in ["--version", "-V"] {
        let outcome = execute(&args(&[flag]), &std::env::temp_dir());
        assert_eq!(outcome.code, 0, "{flag}: {outcome:?}");
        assert_eq!(outcome.stdout, std::slice::from_ref(&want), "{flag}");
        assert!(outcome.stderr.is_empty());
    }
    assert_eq!(crate::run_protocol_of(&want), Some(crate::RUN_PROTOCOL));
    assert_eq!(
        crate::run_protocol_of("atlas 0.1.0 run-protocol 7"),
        Some(7)
    );
    for bad in [
        "",
        "atlas 0.1.0",
        "atlas: the pipeline host",
        "atlas 0.1.0 run-protocol x",
    ] {
        assert_eq!(crate::run_protocol_of(bad), None, "{bad:?}");
    }
}

#[test]
fn cli_capabilities_lists_commands() {
    let outcome = execute(&args(&["capabilities"]), &std::env::temp_dir());
    assert_eq!(outcome.code, 0, "{outcome:?}");
    for command in [
        "check",
        "build",
        "new",
        "run",
        "run --control",
        "test",
        "test --determinism",
        "mcp serve",
        "capabilities",
    ] {
        assert!(
            outcome.stdout.iter().any(|l| l == command),
            "{command} in {:?}",
            outcome.stdout
        );
    }
    assert!(
        outcome.stdout[0].starts_with("atlas ") && outcome.stdout[0].contains(" run-protocol "),
        "the first line is the version: {:?}",
        outcome.stdout
    );
}
