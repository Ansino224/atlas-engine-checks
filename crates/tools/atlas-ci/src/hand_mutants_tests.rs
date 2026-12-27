use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::time::Duration;

use crate::hand_mutants::{parse_list, run, run_with, start, Mutant};
use crate::test_support::{words, Fixture};

const FILE: &str = "fn a() -> u8 { 1 }\nfn b() -> u8 { 2 }\nconst C: u8 = 2;\n";

/// Two mutants of `a.rs`, judged by the same test command.
const LIST: &str = "\
# what each one breaks
test: cargo test -p x --lib a
file: a.rs
old: { 1 }
new: { 9 }

old: fn b() -> u8 { 2 }
old: const C: u8 = 2;
new: const C: u8 = 3;
";

const GREEN: &str = "running 2 tests\n\ntest result: ok. 2 passed; 0 failed; 0 ignored\n";

/// What libtest prints when the test `name` fails.
fn red(name: &str) -> String {
    format!("running 2 tests\n\nfailures:\n\n---- {name} stdout ----\nno\n\nfailures:\n    {name}\n\ntest result: FAILED. 1 passed; 1 failed\n")
}

fn fixture() -> Fixture {
    Fixture::new().with("a.rs", FILE)
}

/// What the fake cargo says: the verdict (`None`: out of time) and the output.
type Answer = (Option<bool>, String);

/// Judges [`LIST`] in `fixture` with a fake cargo: `answer` gets the file as it is and whether the
/// command only builds.
fn judge(
    fixture: &Fixture,
    answer: &dyn Fn(&str, bool) -> Answer,
) -> Result<(Vec<String>, u8), String> {
    let mut out = Vec::new();
    let mut fake = |tree: &Path, command: &[String], log: &Path, _: Option<Duration>| {
        let only_builds = command.iter().any(|w| w == "--no-run");
        let (verdict, text) = answer(&fs::read_to_string(tree.join("a.rs")).unwrap(), only_builds);
        fs::write(log, text).unwrap();
        Ok(verdict)
    };
    let logs = fixture.root().join("logs");
    let mutants = parse_list(LIST).unwrap();
    let report = run_with(fixture.root(), &mutants, &logs, &mut fake, &mut out)?;
    let mut lines: Vec<String> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    lines.extend(report.lines().iter().cloned());
    Ok((lines, report.exit_code()))
}

#[test]
fn a_list_gives_the_exact_texts_and_the_command_of_each_mutant() {
    let test = words("cargo test -p x --lib a");
    let mutant = |old: &str, new: &str| Mutant {
        file: "a.rs".to_string(),
        old: old.to_string(),
        new: new.to_string(),
        test: test.clone(),
    };
    assert_eq!(
        parse_list(LIST).unwrap(),
        [
            mutant("{ 1 }", "{ 9 }"),
            mutant("fn b() -> u8 { 2 }\nconst C: u8 = 2;", "const C: u8 = 3;"),
        ]
    );
    // One space after the colon belongs to the list, the rest to the text; a new text may be empty.
    let list = "test: cargo test\nfile: a.rs\nold:   x\nnew:\n";
    let only = &parse_list(list).unwrap()[0];
    assert_eq!((only.old.as_str(), only.new.as_str()), ("  x", ""));
}

#[test]
fn a_list_with_a_gap_is_refused_with_its_line() {
    for (list, line) in [
        ("old: a\nnew: b", "line 1"),
        ("test: cargo test\nold: a\nnew: b", "line 2"),
        ("test: cargo test\nfile: a.rs\nnew: b", "line 3"),
        ("test: cargo test\nfile: a.rs\nold: a\nfile: b.rs", "line 4"),
        ("test: cargo test\nfile: a.rs\nold: a", "new:"),
        ("test: sh x.sh\n", "line 1"),
        ("wat\n", "line 1"),
        ("", "no mutant"),
    ] {
        let error = parse_list(list).unwrap_err();
        assert!(error.contains(line), "{list:?}: {error}");
    }
}

#[test]
fn only_a_named_failed_test_is_a_catch() {
    let fixture = fixture();
    let (lines, code) = judge(&fixture, &|file, only_builds| {
        if file == FILE || only_builds {
            (Some(true), GREEN.to_string())
        } else if file.contains("{ 9 }") {
            (Some(false), red("tests::a_is_one"))
        } else {
            (Some(true), GREEN.to_string())
        }
    })
    .unwrap();
    assert_eq!(
        lines,
        [
            "baseline green: cargo test -p x --lib a",
            "1 a.rs `{ 9 }`: caught by tests::a_is_one",
            "2 a.rs `const C: u8 = 3;`: SURVIVED",
            "hand mutants: 1 of 2 caught, 1 survived",
        ]
    );
    assert_eq!(code, 1);
    // The output of each one is kept, and the file is as it was.
    let log = fs::read_to_string(fixture.root().join("logs/1.log")).unwrap();
    assert!(log.contains("a_is_one"), "{log}");
    assert_eq!(
        fs::read_to_string(fixture.root().join("a.rs")).unwrap(),
        FILE
    );
}

#[test]
fn a_mutant_that_does_not_compile_or_ends_without_a_test_is_no_catch() {
    let (lines, code) = judge(&fixture(), &|file, only_builds| {
        if file == FILE {
            (Some(true), GREEN.to_string())
        } else if file.contains("{ 9 }") {
            let text = "   Compiling x\nerror[E0308]: mismatched types\n --> a.rs\n";
            (Some(!only_builds), text.to_string())
        } else {
            (Some(only_builds), "process didn't exit successfully".into())
        }
    })
    .unwrap();
    assert_eq!(
        lines[1..],
        [
            "1 a.rs `{ 9 }`: does not compile (error[E0308]: mismatched types)",
            "2 a.rs `const C: u8 = 3;`: the run failed and names no test",
            "hand mutants: 0 of 2 caught, 1 does not compile, 1 names no test",
        ]
    );
    assert_eq!(code, 1);
}

#[test]
fn a_mutant_out_of_time_says_so_and_all_caught_passes() {
    let caught_or_slow = |slow: bool| {
        judge(&fixture(), &move |file, only_builds| {
            if file == FILE || only_builds {
                (Some(true), GREEN.to_string())
            } else if slow {
                (None, String::new())
            } else {
                (Some(false), red("t"))
            }
        })
        .unwrap()
    };
    let (lines, code) = caught_or_slow(true);
    assert_eq!(lines[1], "1 a.rs `{ 9 }`: timed out");
    assert_eq!(lines[3], "hand mutants: 0 of 2 caught, 2 timed out");
    assert_eq!(code, 1);
    let (lines, code) = caught_or_slow(false);
    assert_eq!(lines[3], "hand mutants: 2 of 2 caught");
    assert_eq!(code, 0);
}

#[test]
fn a_baseline_that_is_red_broken_or_empty_stops_before_any_mutant() {
    for (verdicts, text, says) in [
        ((false, false), "error: no such crate", "does not build"),
        ((true, false), "test result: FAILED. 1 passed", "is red"),
        ((true, true), "test result: ok. 0 passed", "ran no test"),
    ] {
        let seen = RefCell::new(Vec::new());
        let error = judge(&fixture(), &|file, only_builds| {
            seen.borrow_mut().push(file.to_string());
            let verdict = if only_builds { verdicts.0 } else { verdicts.1 };
            (Some(verdict), text.to_string())
        })
        .unwrap_err();
        assert!(error.contains(says), "{error}");
        assert!(seen.borrow().iter().all(|file| file == FILE));
    }
}

#[test]
fn an_old_text_that_is_not_there_exactly_once_stops_before_anything_runs() {
    for (content, says) in [("{ 1 } { 1 }", "2 times"), ("nothing", "0 times")] {
        let fixture = Fixture::new().with("a.rs", content);
        let error = judge(&fixture, &|_, _| panic!("nothing may run")).unwrap_err();
        assert!(error.contains(says) && error.contains("a.rs"), "{error}");
    }
}

#[test]
fn a_mutant_that_changes_nothing_is_refused() {
    let list = "test: cargo test\nfile: a.rs\nold: { 1 }\nnew: { 1 }";
    let (fixture, mutants) = (fixture(), parse_list(list).unwrap());
    let mut never = |_: &Path, _: &[String], _: &Path, _: Option<Duration>| panic!("nothing runs");
    let error = run_with(
        fixture.root(),
        &mutants,
        fixture.root(),
        &mut never,
        &mut Vec::new(),
    );
    assert!(error.unwrap_err().contains("is not changed"));
}

/// A T2 of 2026-12-20 called two good mutants "does not compile": the linker found the program of
/// the run before still held.
#[test]
fn a_build_whose_program_is_held_is_tried_again_and_a_wrong_text_is_not() {
    for (why, held) in [
        (
            "error: linking with `link.exe` failed: exit code: 1104",
            true,
        ),
        (
            "error: linking with `rust-lld.exe` failed: exit code: 1",
            true,
        ),
        ("error[E0308]: mismatched types", false),
    ] {
        let builds = if held { 3 } else { 1 };
        let tries = RefCell::new(0);
        let (lines, _) = judge(&fixture(), &|file, only_builds| {
            if file == FILE {
                return (Some(true), GREEN.to_string());
            }
            if !only_builds {
                return (Some(false), red("t"));
            }
            *tries.borrow_mut() += 1;
            let good = held && *tries.borrow() % 3 == 0;
            (Some(good), why.to_string())
        })
        .unwrap();
        assert_eq!(*tries.borrow(), builds * 2, "two mutants: {why}");
        let caught = if held { 2 } else { 0 };
        assert!(
            lines[3].starts_with(&format!("hand mutants: {caught} of 2 caught")),
            "{lines:?}"
        );
    }
}

/// The whole command with real programs on a small crate. The mutants live in a copy of the tree,
/// so stopping the command at any moment leaves the repository as it is: no file of it is written.
#[test]
fn real_mutants_are_judged_in_a_copy_and_a_hung_one_is_ended() {
    let lib = "pub fn two() -> u8 {\n    1 + 1\n}\npub fn idle() {}\n\n#[test]\nfn two_is_two() {\n    assert_eq!(two(), 2);\n    idle();\n}\n";
    let list = "test: cargo test --offline\nfile: src/lib.rs\nold: 1 + 1\nnew: 1 + 2\nold: 1 + 1\nnew: 1 + 1 + 0\nold: 1 + 1\nnew: \"two\"\n";
    let manifest =
        "[package]\nname = \"small\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[workspace]\n";
    let fixture = Fixture::git_copy(
        "hand-mutants",
        &[
            ("Cargo.toml", manifest),
            ("src/lib.rs", lib),
            ("list.txt", list),
            (".gitignore", "target\n"),
        ],
        None,
    );
    let source = fixture.root().join("src/lib.rs");
    let before = fs::metadata(&source).unwrap().modified().unwrap();
    let list = fixture.root().join("list.txt");
    let report = run(&fixture.repo(), &[list.to_string_lossy().to_string()]).unwrap();
    assert_eq!(
        report.lines(),
        ["hand mutants: 1 of 3 caught, 1 survived, 1 does not compile"]
    );
    assert_eq!(fs::metadata(&source).unwrap().modified().unwrap(), before);
    assert!(!fixture.root().join("target/mutants/tree").exists());

    // The same program start, with a test that never ends.
    fs::write(
        &source,
        lib.replace("idle() {}", "idle() {\n    loop {}\n}"),
    )
    .unwrap();
    let log = fixture.root().join("hung.log");
    let built = start(
        fixture.root(),
        &words("cargo test --offline --no-run"),
        &log,
        None,
    );
    assert_eq!(built, Ok(Some(true)));
    let limit = Some(Duration::from_secs(1));
    let ended = start(fixture.root(), &words("cargo test --offline"), &log, limit);
    assert_eq!(ended, Ok(None));
}
