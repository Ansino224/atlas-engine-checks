use crate::exec::Cmd;
use crate::quarantine::Class;
use crate::retry::{
    class_word, classify_rerun, failed_tests, is_test_run, rerun_command, run_classified, Retried,
    MAX_RERUN,
};

/// What libtest prints for a binary with two failed tests out of three.
const TWO_FAILED: &str = "\nrunning 3 tests\ntest a::one ... ok\ntest a::two ... FAILED\ntest b ... FAILED\n\nfailures:\n\n---- a::two stdout ----\nthread 'a::two' panicked at src/a.rs:3:5:\nfailures:\n\n---- b stdout ----\nboom\n\nfailures:\n    a::two\n    b\n\ntest result: FAILED. 1 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n\n";

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_string()).collect()
}

fn tests_cmd() -> Cmd {
    Cmd::cargo("tests (f64)", &["test", "--locked", "-p", "atlas-ci"])
}

#[test]
fn failed_tests_are_read_from_the_libtest_summary() {
    assert_eq!(failed_tests(TWO_FAILED), ["a::two", "b"]);
    assert!(failed_tests("test result: ok. 3 passed\n").is_empty());
    // a doc test name has spaces; Windows line ends; the same name twice is listed once
    let doc = "failures:\r\n    src/lib.rs - f (line 3)\r\n    b\r\n\r\nfailures:\n    b\n";
    assert_eq!(failed_tests(doc), ["src/lib.rs - f (line 3)", "b"]);
    // the block of captured output (`---- x stdout ----`) is not a list of names
    assert!(failed_tests("failures:\n\n---- x stdout ----\n    indented output\n").is_empty());
}

#[test]
fn only_a_cargo_test_that_runs_tests_is_retried() {
    assert!(is_test_run(&tests_cmd()));
    assert!(!is_test_run(&Cmd::cargo(
        "b",
        &["test", "--no-run", "-p", "x"]
    )));
    assert!(!is_test_run(&Cmd::cargo("c", &["clippy", "-p", "x"])));
    assert!(!is_test_run(&Cmd::new("p", "python", &["test"])));
}

#[test]
fn the_rerun_runs_only_the_failed_tests_exactly() {
    let again = rerun_command(&tests_cmd(), &names(&["a::two", "b"]));
    assert_eq!(
        again.args,
        ["test", "--locked", "-p", "atlas-ci", "--", "--exact", "a::two", "b"]
    );
    assert!(again.label.contains("rerun"), "{}", again.label);
    // arguments already given to libtest are kept
    let with_flags = Cmd::cargo("t", &["test", "--", "--test-threads", "1"]);
    let again = rerun_command(&with_flags, &names(&["x"]));
    assert_eq!(
        again.args,
        ["test", "--", "--test-threads", "1", "--exact", "x"]
    );
}

#[test]
fn a_failure_that_fails_again_is_a_failure() {
    let first = names(&["a::two", "b"]);
    let both = classify_rerun(&first, false, TWO_FAILED);
    assert_eq!(
        both,
        [
            Retried {
                test: "a::two".into(),
                class: Class::Real
            },
            Retried {
                test: "b".into(),
                class: Class::Real
            }
        ]
    );
    // the rerun failed without naming a test (a crash, a build error): every test stays real
    let unknown = classify_rerun(&first, false, "error: could not compile");
    assert!(unknown.iter().all(|r| r.class == Class::Real));
    // only `b` failed again: `a::two` is unstable, `b` real
    let mixed = classify_rerun(&first, false, "failures:\n    b\n\n");
    assert_eq!(mixed[0].class, Class::Unstable);
    assert_eq!(mixed[1].class, Class::Real);
    assert_eq!(class_word(Class::Real), "real");
    assert_eq!(class_word(Class::Unstable), "unstable");
}

#[test]
fn a_retried_test_is_reported_never_hidden() {
    let mut calls = Vec::new();
    let (result, retried) = run_classified(&tests_cmd(), &mut |cmd: &Cmd| {
        calls.push(cmd.args.clone());
        if calls.len() == 1 {
            (
                Err("failed: tests (f64)".to_string()),
                TWO_FAILED.to_string(),
            )
        } else {
            (Ok(()), "test result: ok. 2 passed\n".to_string())
        }
    });
    assert_eq!(calls.len(), 2, "one run and one rerun");
    assert!(calls[1].ends_with(&names(&["--exact", "a::two", "b"])));
    let message = result.expect_err("a test that passed on the rerun still fails the step");
    assert!(message.contains("2 unstable"), "{message}");
    assert_eq!(retried.len(), 2);
    assert!(retried.iter().all(|r| r.class == Class::Unstable));
}

#[test]
fn no_outcome_of_a_rerun_turns_a_failure_into_a_pass() {
    // every combination of the second run: passed or failed, naming none, some or all tests
    let outputs = ["", "failures:\n    b\n", TWO_FAILED, "test result: ok\n"];
    for passed_again in [true, false] {
        for output in outputs {
            let mut first = true;
            let (result, _) = run_classified(&tests_cmd(), &mut |_: &Cmd| {
                if std::mem::take(&mut first) {
                    (Err("failed: t".to_string()), TWO_FAILED.to_string())
                } else if passed_again {
                    (Ok(()), output.to_string())
                } else {
                    (Err("failed: t".to_string()), output.to_string())
                }
            });
            assert!(result.is_err(), "{passed_again} {output:?}");
        }
    }
}

#[test]
fn a_pass_a_build_failure_or_too_many_failures_is_not_rerun() {
    let mut calls = 0;
    let (result, retried) = run_classified(&tests_cmd(), &mut |_: &Cmd| {
        calls += 1;
        (Ok(()), TWO_FAILED.to_string())
    });
    assert!(result.is_ok() && retried.is_empty() && calls == 1);
    let mut calls = 0;
    let (result, retried) = run_classified(&tests_cmd(), &mut |_: &Cmd| {
        calls += 1;
        (
            Err("failed".to_string()),
            "error[E0425]: cannot find".to_string(),
        )
    });
    assert!(result.is_err() && retried.is_empty() && calls == 1);
    let many: String = (0..=MAX_RERUN).fold("failures:\n".to_string(), |text, i| {
        text + &format!("    t{i}\n")
    });
    let mut calls = 0;
    let (result, retried) = run_classified(&tests_cmd(), &mut |_: &Cmd| {
        calls += 1;
        (Err("failed".to_string()), many.clone())
    });
    assert!(result.is_err() && retried.is_empty() && calls == 1);
    // exactly the limit is still rerun
    let limit: String = (1..=MAX_RERUN).fold("failures:\n".to_string(), |text, i| {
        text + &format!("    t{i}\n")
    });
    let mut calls = 0;
    let (result, retried) = run_classified(&tests_cmd(), &mut |_: &Cmd| {
        calls += 1;
        (Err("failed".to_string()), limit.clone())
    });
    assert!(result.is_err() && calls == 2);
    assert_eq!(retried.len(), MAX_RERUN);
}

#[test]
fn failed_tests_are_named_with_the_package_of_their_binary() {
    let marker = crate::watch::FAILED_BINARY;
    let stdout = format!(
        "{TWO_FAILED}{marker}atlas_sim-1a2b3c4d5e6f7a8b\n\nrunning 1 test\n\nfailures:\n    waits\n\n{marker}lock_processes-ffee00112233aabb\n"
    );
    assert_eq!(
        crate::retry::failed_by_binary(&stdout),
        [
            (
                "atlas_sim-1a2b3c4d5e6f7a8b".to_string(),
                "a::two".to_string()
            ),
            ("atlas_sim-1a2b3c4d5e6f7a8b".to_string(), "b".to_string()),
            (
                "lock_processes-ffee00112233aabb".to_string(),
                "waits".to_string()
            ),
        ]
    );
    // Without the watcher's line the binary is unknown.
    assert_eq!(
        crate::retry::failed_by_binary(TWO_FAILED)[0],
        (String::new(), "a::two".to_string())
    );
    let packages = [
        (
            "atlas-sim".to_string(),
            "crates/framework/atlas-sim".to_string(),
        ),
        ("atlas-ci".to_string(), "crates/tools/atlas-ci".to_string()),
    ];
    let exists = |path: &str| path == "crates/tools/atlas-ci/tests/lock_processes.rs";
    let of = |binary: &str| crate::retry::package_of_binary(binary, &packages, &exists);
    assert_eq!(
        of("atlas_sim-1a2b3c4d5e6f7a8b").as_deref(),
        Some("atlas-sim")
    );
    assert_eq!(
        of("lock_processes-ffee00112233aabb").as_deref(),
        Some("atlas-ci")
    );
    assert_eq!(of("atlas_sim").as_deref(), Some("atlas-sim"), "no hash");
    assert_eq!(of("other-0011").as_deref(), None);
    assert_eq!(of("").as_deref(), None);
}

/// With two programs red, the rerun too must go on past the first, or a fault of the second would
/// read as a flake; and every crash is told, not only the first.
#[test]
fn the_faults_of_every_program_are_classified_and_told() {
    let cmd = Cmd::cargo("tests (f64)", &["test", "--locked", "--no-fail-fast"]);
    let red = |test: &str| format!("failures:\n    {test}\n\nfailed binary: p-{test}\n");
    let crash = "crashed: p.exe 0xC0000005 access violation";
    let killed = "killed: q.exe timed out after 700 s";
    let first = format!("{}{}{crash}\n{killed}\n", red("a"), red("b"));
    let mut ran = Vec::new();
    let (result, retried) = run_classified(&cmd, &mut |c| {
        ran.push(c.args.clone());
        let text = if ran.len() == 1 {
            first.clone()
        } else {
            red("b")
        };
        (Err("failed: tests (f64)".to_string()), text)
    });
    assert!(ran[1].contains(&"--no-fail-fast".to_string()), "{ran:?}");
    let classes: Vec<_> = retried.iter().map(|r| (r.test.as_str(), r.class)).collect();
    assert_eq!(classes, [("a", Class::Unstable), ("b", Class::Real)]);
    let message = result.unwrap_err();
    assert!(
        message.contains(crash) && message.contains(killed),
        "{message}"
    );
}
