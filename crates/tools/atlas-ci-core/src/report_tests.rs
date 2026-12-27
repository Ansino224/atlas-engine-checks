use crate::report::Report;

#[test]
fn a_new_report_passes_with_no_lines() {
    let report = Report::new();
    assert!(!report.failed());
    assert_eq!(report.exit_code(), 0);
    assert!(report.lines().is_empty());
}

#[test]
fn a_note_does_not_fail() {
    let mut report = Report::new();
    report.note("all fine");
    assert!(!report.failed());
    assert_eq!(report.lines(), ["all fine"]);
}

#[test]
fn a_warning_has_its_prefix_and_does_not_fail() {
    let mut report = Report::new();
    report.warn("close to the limit");
    assert!(!report.failed());
    assert_eq!(report.lines(), ["warning: close to the limit"]);
}

#[test]
fn an_error_has_its_prefix_and_fails_with_exit_code_one() {
    let mut report = Report::new();
    report.error("too long");
    assert!(report.failed());
    assert_eq!(report.exit_code(), 1);
    assert_eq!(report.lines(), ["error: too long"]);
}

#[test]
fn a_finding_is_printed_as_given_and_fails() {
    let mut report = Report::new();
    report.finding("broken link: a.md: b.md");
    assert!(report.failed());
    assert_eq!(report.lines(), ["broken link: a.md: b.md"]);
}

#[test]
fn fail_changes_the_verdict_without_a_line() {
    let mut report = Report::new();
    report.fail();
    assert!(report.failed());
    assert!(report.lines().is_empty());
}

#[test]
fn lines_keep_the_order_they_were_added_in() {
    let mut report = Report::new();
    report.warn("one");
    report.error("two");
    report.note("three");
    assert_eq!(report.lines(), ["warning: one", "error: two", "three"]);
}

#[test]
fn exit_with_passes_a_wrapped_code_through() {
    let mut report = Report::new();
    report.exit_with(7);
    assert_eq!(report.exit_code(), 7);
    assert!(report.failed());
    let mut ok = Report::new();
    ok.exit_with(0);
    assert_eq!(ok.exit_code(), 0);
    assert!(!ok.failed());
}
