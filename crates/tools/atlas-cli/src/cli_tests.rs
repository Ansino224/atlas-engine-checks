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

/// `atlas help` and `atlas capabilities` name `explain`, the command every diagnostic's hint
/// names (`atlas explain <code>`, EXPL-1).
#[test]
fn help_lists_explain() {
    let help = execute(&args(&["help"]), &std::env::temp_dir());
    assert_eq!(help.code, 0, "{help:?}");
    assert!(
        help.stdout
            .iter()
            .any(|l| l.starts_with("  explain <code>")),
        "{:?}",
        help.stdout
    );
    let caps = execute(&args(&["capabilities"]), &std::env::temp_dir());
    assert!(caps.stdout.iter().any(|l| l == "explain"), "{caps:?}");
}

/// A script of the project that compiles: it writes back what it reads.
const GOOD_SCRIPT: &str = "void tick(LocalTransform& transform) {\n    transform.translation.x = transform.translation.x;\n}\n";

/// `atlas check` compiles the project's scripts as `atlas run` and `atlas test` load them: a
/// script with a syntax error fails the check with the script's code and file, and a project
/// whose scripts compile passes.
#[test]
fn check_compiles_the_scripts_of_the_project() {
    let dir = Scratch::new();
    atlas_project::create_project(&dir.path().join("game")).unwrap();
    dir.write("game/scripts/good.as", GOOD_SCRIPT);
    let good = execute(&args(&["check", "game"]), dir.path());
    assert_eq!(good.code, 0, "{good:?}");

    dir.write("game/scripts/broken.as", "void tick( {\n");
    let broken = execute(&args(&["check", "game"]), dir.path());
    assert_eq!(broken.code, 1, "{broken:?}");
    assert!(
        broken
            .stdout
            .iter()
            .any(|l| l.starts_with("error: scripts/broken.as: ") && l.contains("ATL-LANG-0005")),
        "{:?}",
        broken.stdout
    );
    assert!(broken.stderr[0].contains("ATL-CLI-0002"), "{broken:?}");
    // The failure is not cached: the same broken script fails the next run too.
    let again = execute(&args(&["check", "game"]), dir.path());
    assert_eq!(again.code, 1, "{again:?}");

    std::fs::remove_file(dir.path().join("game/scripts/broken.as")).unwrap();
    let fixed = execute(&args(&["check", "game"]), dir.path());
    assert_eq!(fixed.code, 0, "{fixed:?}");
}

/// `atlas check` reads an `AtlasScript` file as the others, and refuses two files of one module.
#[test]
fn check_reads_the_ats_files_of_the_project() {
    let dir = Scratch::new();
    atlas_project::create_project(&dir.path().join("game")).unwrap();
    let step = |lines: &str| {
        format!("#! atlas script 1\nsystem step(var place: LocalTransform):\n    {lines}\n")
    };
    dir.write(
        "game/scripts/step.ats",
        &step("place.translation.x += dt.seconds"),
    );
    let good = execute(&args(&["check", "game"]), dir.path());
    assert_eq!(good.code, 0, "{good:?}");

    dir.write(
        "game/scripts/step.ats",
        &step("if place.translation.x:\n        pass"),
    );
    let wrong = execute(&args(&["check", "game"]), dir.path());
    assert_eq!(wrong.code, 1, "{wrong:?}");
    let line = wrong
        .stdout
        .iter()
        .find(|l| l.starts_with("error: scripts/step.ats: "));
    let line = line.unwrap_or_else(|| panic!("{wrong:?}"));
    assert!(
        line.contains("ATL-ATS-0035") && line.contains("Write `place.translation.x > 0.0`"),
        "{line}"
    );

    dir.write("game/scripts/step.ats", &step("pass"));
    dir.write("game/scripts/step.as", GOOD_SCRIPT);
    let two = execute(&args(&["check", "game"]), dir.path());
    assert_eq!(two.code, 1, "{two:?}");
    assert!(
        two.stdout.iter().any(|l| l.contains("ATL-PROJECT-0056")),
        "{two:?}"
    );
}
