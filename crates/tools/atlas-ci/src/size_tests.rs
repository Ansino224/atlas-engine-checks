use crate::size::check;
use crate::test_support::{lines_of, Fixture};

fn one_file(lines: usize) -> Fixture {
    Fixture::new().with("crates/a/src/lib.rs", &lines_of(lines))
}

#[test]
fn a_short_file_passes_and_is_counted() {
    let report = check(&one_file(10).repo());
    assert!(!report.failed());
    assert_eq!(
        report.lines(),
        ["file sizes OK (1 source files, 0 near the limit)"]
    );
}

#[test]
fn eight_hundred_lines_is_still_fine_and_801_warns() {
    let report = check(&one_file(800).repo());
    assert_eq!(
        report.lines(),
        ["file sizes OK (1 source files, 0 near the limit)"]
    );
    let report = check(&one_file(801).repo());
    assert!(!report.failed());
    assert_eq!(
        report.lines(),
        [
            "warning: crates/a/src/lib.rs has 801 lines (warning above 800)",
            "file sizes OK (1 source files, 1 near the limit)"
        ]
    );
}

#[test]
fn a_thousand_lines_warns_and_1001_fails() {
    let report = check(&one_file(1000).repo());
    assert!(!report.failed());
    assert_eq!(report.lines().len(), 2);
    let report = check(&one_file(1001).repo());
    assert!(report.failed());
    assert_eq!(
        report.lines(),
        ["error: crates/a/src/lib.rs has 1001 lines (limit 1000): split it"]
    );
}

#[test]
fn a_failing_run_has_no_ok_line_and_warnings_come_before_errors() {
    let fixture = Fixture::new()
        .with("crates/a/src/a.rs", &lines_of(1200))
        .with("crates/a/src/b.rs", &lines_of(900));
    let report = check(&fixture.repo());
    assert_eq!(
        report.lines(),
        [
            "warning: crates/a/src/b.rs has 900 lines (warning above 800)",
            "error: crates/a/src/a.rs has 1200 lines (limit 1000): split it"
        ]
    );
}

#[test]
fn a_data_file_marker_in_the_first_ten_lines_exempts_the_file_but_it_is_counted() {
    let text = format!("// data-file: golden table\n{}", lines_of(1500));
    let fixture = Fixture::new().with("crates/a/src/table.rs", &text);
    let report = check(&fixture.repo());
    assert!(!report.failed());
    assert_eq!(
        report.lines(),
        ["file sizes OK (1 source files, 0 near the limit)"]
    );
}

#[test]
fn the_marker_on_line_ten_counts_and_on_line_eleven_does_not() {
    let tenth = format!("{}// data-file: x\n{}", lines_of(9), lines_of(1500));
    let eleventh = format!("{}// data-file: x\n{}", lines_of(10), lines_of(1500));
    let fixture = Fixture::new()
        .with("crates/a/src/tenth.rs", &tenth)
        .with("crates/a/src/eleventh.rs", &eleventh);
    let report = check(&fixture.repo());
    assert!(report.failed());
    assert_eq!(report.lines().len(), 1);
    assert!(report.lines()[0].contains("eleventh.rs"));
}

#[test]
fn a_file_over_the_fail_budget_fails_the_size_step() {
    // Test files and test folders count like any source: the budget says "tests live in
    // `*_tests.rs`; split by responsibility", not "tests have no limit".
    for path in [
        "crates/a/src/x_tests.rs",
        "crates/a/src/tests.rs",
        "crates/a/tests/it.rs",
        "crates/a/benches/b.rs",
    ] {
        let fixture = Fixture::new().with(path, &lines_of(1001));
        let report = check(&fixture.repo());
        assert!(report.failed(), "{path}");
        assert_eq!(
            report.lines(),
            [format!(
                "error: {path} has 1001 lines (limit 1000): split it"
            )]
        );
    }
}

#[test]
fn a_test_file_between_the_budgets_warns() {
    let fixture = Fixture::new().with("crates/a/src/x_tests.rs", &lines_of(900));
    let report = check(&fixture.repo());
    assert!(!report.failed());
    assert_eq!(report.lines().len(), 2);
}

#[test]
fn examples_are_checked_and_other_folders_and_extensions_are_not() {
    let big = lines_of(1500);
    let fixture = Fixture::new()
        .with("examples/e/src/main.rs", &big)
        .with("docs/x.rs", &big)
        .with("crates/a/data.txt", &big)
        .with("crates/a/target/gen.rs", &big);
    let report = check(&fixture.repo());
    assert_eq!(
        report.lines(),
        ["error: examples/e/src/main.rs has 1500 lines (limit 1000): split it"]
    );
}

#[test]
fn a_checkout_inside_a_folder_named_tests_is_still_checked() {
    // The script matched the absolute path, so a repository under `...\tests\...` was skipped
    // entirely; the relative path fixes that.
    let fixture = Fixture::new().with("crates/a/src/lib.rs", &lines_of(1500));
    let nested = fixture.root().join("tests").join("repo");
    std::fs::create_dir_all(nested.join("crates/a/src")).unwrap();
    std::fs::write(nested.join("crates/a/src/lib.rs"), lines_of(1500)).unwrap();
    let report = check(&crate::repo::Repo::open(nested));
    assert!(report.failed());
}

#[test]
fn an_empty_repository_passes_with_zero_files() {
    let report = check(&Fixture::new().repo());
    assert_eq!(
        report.lines(),
        ["file sizes OK (0 source files, 0 near the limit)"]
    );
}

#[test]
fn files_are_reported_in_path_order() {
    let fixture = Fixture::new()
        .with("crates/b/src/lib.rs", &lines_of(850))
        .with("crates/a/src/lib.rs", &lines_of(850));
    let report = check(&fixture.repo());
    assert!(report.lines()[0].contains("crates/a/"));
    assert!(report.lines()[1].contains("crates/b/"));
}

#[test]
fn a_file_without_a_final_newline_counts_its_last_line() {
    let fixture = Fixture::new().with("crates/a/src/lib.rs", &format!("{}last", lines_of(1000)));
    let report = check(&fixture.repo());
    assert!(report.failed());
}

#[test]
fn the_command_reports_through_the_dispatcher() {
    let fixture = one_file(1200).with("Cargo.toml", "[workspace]\n");
    let args = vec!["size".to_string()];
    let outcome = crate::execute(&args, fixture.root());
    assert_eq!(outcome.code, 1);
    assert_eq!(outcome.stdout.len(), 1);
}
