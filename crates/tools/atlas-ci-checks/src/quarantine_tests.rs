use crate::layers::Date;
use crate::quarantine::{
    check_text, classify, gate, never_quarantinable, parse, problems, Class, MAX_DAYS,
};

fn day(text: &str) -> Date {
    Date::parse(text).unwrap()
}

const TODAY: &str = "2026-10-16";

fn entry_line(test: &str, opened: &str, expires: &str) -> String {
    format!("{test} | flaky on the shared runner | ana | {opened} | {expires}\n")
}

#[test]
fn days_round_trip_through_dates() {
    for text in [
        "1970-01-01",
        "2000-02-29",
        "2026-10-16",
        "2100-03-01",
        "1969-12-31",
    ] {
        let date = day(text);
        assert_eq!(Date::from_days(date.to_days()), date, "{text}");
    }
    assert_eq!(day("1970-01-02").to_days(), 1);
    assert_eq!(
        day("2026-10-16").to_days() - day("2026-10-02").to_days(),
        14
    );
}

#[test]
fn the_list_is_read_with_comments_and_blank_lines() {
    let text = format!(
        "# header\n\n{}{}",
        entry_line("net::connect_retries", "2026-10-10", "2026-10-20"),
        entry_line("ui::blink", "2026-10-12", "2026-10-26")
    );
    let entries = parse(&text).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].test, "net::connect_retries");
    assert_eq!(entries[0].owner, "ana");
    assert_eq!(entries[1].line, 4);
}

#[test]
fn malformed_lines_name_their_number() {
    for bad in [
        "only | three | fields\n",
        "a | b | c | 2026-13-01 | 2026-10-20\n",
        "a | b | c | 2026-10-01 | soon\n",
        " | reason | owner | 2026-10-01 | 2026-10-05\n",
    ] {
        let message = parse(&format!("# ok\n{bad}")).unwrap_err();
        assert!(message.contains(":2:"), "{bad}: {message}");
    }
}

#[test]
fn an_entry_within_the_limit_and_not_expired_is_clean() {
    let entries = parse(&entry_line("a::b", "2026-10-10", "2026-10-24")).unwrap();
    assert!(problems(&entries, day(TODAY)).is_empty());
}

#[test]
fn the_limit_is_fourteen_days_exactly() {
    assert_eq!(MAX_DAYS, 14);
    let at_limit = parse(&entry_line("a::b", "2026-10-10", "2026-10-24")).unwrap();
    assert!(problems(&at_limit, day(TODAY)).is_empty());
    let over = parse(&entry_line("a::b", "2026-10-10", "2026-10-25")).unwrap();
    let found = problems(&over, day(TODAY));
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("15 days"), "{found:?}");
}

#[test]
fn an_expired_entry_fails_the_day_after_and_not_on_the_day() {
    let entries = parse(&entry_line("a::b", "2026-10-01", "2026-10-15")).unwrap();
    let found = problems(&entries, day("2026-10-16"));
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("expired on 2026-10-15"), "{found:?}");
    assert!(problems(&entries, day("2026-10-15")).is_empty());
}

#[test]
fn an_entry_that_expires_before_it_opens_is_refused() {
    let entries = parse(&entry_line("a::b", "2026-10-10", "2026-10-09")).unwrap();
    assert!(problems(&entries, day(TODAY))
        .iter()
        .any(|p| p.contains("expires before")));
}

#[test]
fn determinism_tests_are_never_quarantinable() {
    for test in [
        "atlas_math::tier_determinism::same_hash",
        "replay_roundtrip",
        "headless::threads_agree",
        "det_tier::exp",
        "batch_tier::lanes",
        "Hash_Of_State",
    ] {
        assert!(never_quarantinable(test), "{test}");
    }
    assert!(!never_quarantinable("net::connect_retries"));
    let entries = parse(&entry_line(
        "sim::replay_matches",
        "2026-10-10",
        "2026-10-20",
    ))
    .unwrap();
    assert!(problems(&entries, day(TODAY))
        .iter()
        .any(|p| p.contains("determinism test")));
}

#[test]
fn a_test_listed_twice_is_a_finding() {
    let text = format!(
        "{}{}",
        entry_line("a::b", "2026-10-10", "2026-10-20"),
        entry_line("a::b", "2026-10-11", "2026-10-21")
    );
    let found = problems(&parse(&text).unwrap(), day(TODAY));
    assert!(
        found.iter().any(|p| p.contains("listed twice")),
        "{found:?}"
    );
}

#[test]
fn a_rerun_classifies_but_never_turns_red_into_green() {
    assert_eq!(classify(true), Class::Unstable);
    assert_eq!(classify(false), Class::Real);
    // an unstable test that is not quarantined still fails the gate
    let (blocking, tolerated) = gate(&["a::b".to_string()], &[], day(TODAY));
    assert_eq!(blocking, ["a::b"]);
    assert!(tolerated.is_empty());
}

#[test]
fn a_quarantined_failure_is_reported_but_does_not_block() {
    let entries = parse(&entry_line("a::b", "2026-10-10", "2026-10-20")).unwrap();
    let failed = vec!["a::b".to_string(), "c::d".to_string()];
    let (blocking, tolerated) = gate(&failed, &entries, day(TODAY));
    assert_eq!(blocking, ["c::d"]);
    assert_eq!(tolerated, ["a::b"]);
}

#[test]
fn an_expired_entry_tolerates_nothing() {
    let entries = parse(&entry_line("a::b", "2026-10-01", "2026-10-10")).unwrap();
    let (blocking, tolerated) = gate(&["a::b".to_string()], &entries, day(TODAY));
    assert_eq!(blocking, ["a::b"]);
    assert!(tolerated.is_empty());
}

#[test]
fn the_check_fails_on_findings_and_passes_on_an_empty_list() {
    assert!(!check_text("", day(TODAY)).unwrap().failed());
    let report = check_text(&entry_line("a::b", "2026-09-01", "2026-09-10"), day(TODAY)).unwrap();
    assert!(report.failed());
    assert!(report.lines().last().unwrap().contains("1 entries"));
    assert!(check_text("garbage\n", day(TODAY)).is_err());
}

#[test]
fn the_committed_list_is_clean_today() {
    let repo = crate::test_support::real_repo();
    let report = crate::quarantine::run(&repo, &[]).unwrap();
    assert!(!report.failed(), "{}", report.lines().join("\n"));
}
