use crate::registry::{normalize, same};

#[test]
fn line_endings_and_trailing_blank_lines_do_not_count() {
    assert!(same("a\nb\n\n", "a\r\nb"));
    assert!(same("a\nb", "a\nb\r\n"));
}

#[test]
fn a_changed_line_is_a_difference() {
    assert!(!same("a\nb", "a\nc"));
    assert!(!same("a\nb", "a\n\nb"));
}

#[test]
fn leading_whitespace_is_kept() {
    assert_eq!(normalize("  a\n"), "  a");
    assert!(!same(" a", "a"));
}

#[test]
fn unfinished_samples_are_the_codes_marked_with_the_todo_constant() {
    let text = "pub const NO_SAMPLE: &[(&str, &str)] = &[\n    (\"ATL-A-0001\", ENV),\n    (\"ATL-A-0002\", TODO_SAMPLE),\n    (\"ATL-B-0010\", TODO_SAMPLE),\n];\n";
    assert_eq!(
        crate::registry::unfinished_samples(text),
        vec!["ATL-A-0002".to_string(), "ATL-B-0010".to_string()]
    );
    assert!(crate::registry::unfinished_samples("").is_empty());
}

/// The registry steps build `atlas-explain` with the test build of the run's own scope, so the
/// libraries are compiled once with the features of `tests (f64)`: `cargo build -p atlas-explain`
/// unified the features of its own graph only (`atlas-studio` without `window`, `atlas-platform`
/// without `default`) and compiled the upper half of the workspace a second time (ci-speed).
#[test]
fn atlas_explain_is_built_by_the_test_build_of_the_scope() {
    use crate::plan::Scope;
    let full = crate::registry::explain_build(&Scope::Full);
    assert_eq!(full.program, "cargo");
    assert_eq!(full.args, ["test", "--locked", "--workspace", "--no-run"]);
    let some = crate::registry::explain_build(&Scope::Packages(vec![
        "atlas-explain".into(),
        "atlas-ui".into(),
    ]));
    assert_eq!(
        some.args,
        [
            "test",
            "--locked",
            "-p",
            "atlas-explain",
            "-p",
            "atlas-ui",
            "--no-run"
        ]
    );
}

/// `cargo test` builds the `atlas-explain` program only because the crate has integration tests
/// (they get its path in `CARGO_BIN_EXE_atlas-explain`); without one the step would read a stale
/// program, so the step falls back to `cargo build` and this test keeps the reason in sight.
#[test]
fn atlas_explain_keeps_an_integration_test_that_runs_its_program() {
    let repo = crate::test_support::real_repo();
    let tests = repo.files_with_extension(&["crates/tools/atlas-explain/tests"], &["rs"]);
    assert!(
        tests.iter().any(|file| repo
            .read_text(file)
            .is_ok_and(|text| text.contains("CARGO_BIN_EXE_atlas-explain"))),
        "{tests:?}"
    );
}
