use crate::build_time::{over_budget, parse_budget, render_budget, BUDGET, CASES};
use crate::test_support::real_repo;

fn budget(pairs: &[(&str, f64)]) -> Vec<(String, f64)> {
    pairs.iter().map(|(k, v)| ((*k).to_string(), *v)).collect()
}

#[test]
fn a_measurement_may_exceed_its_budget_by_thirty_percent() {
    let b = budget(&[("touch_base", 10.0)]);
    assert!(
        over_budget(&[("touch_base", 13.0)], &b).is_empty(),
        "exactly +30 percent passes"
    );
    let over = over_budget(&[("touch_base", 13.1)], &b);
    assert_eq!(over, [("touch_base".to_string(), 10.0, 13.1)]);
    assert!(over_budget(&[("touch_base", 5.0)], &b).is_empty());
}

#[test]
fn a_case_without_a_budget_is_not_judged() {
    let b = budget(&[("touch_base", 10.0)]);
    assert!(over_budget(&[("touch_leaf", 1000.0)], &b).is_empty());
}

#[test]
fn every_case_is_judged_on_its_own_number() {
    let b = budget(&[
        ("first_party_rebuild", 20.0),
        ("touch_base", 3.0),
        ("touch_leaf", 2.0),
    ]);
    let over = over_budget(
        &[
            ("first_party_rebuild", 19.0),
            ("touch_base", 4.0),
            ("touch_leaf", 2.5),
        ],
        &b,
    );
    assert_eq!(over.len(), 1);
    assert_eq!(over[0].0, "touch_base");
}

#[test]
fn the_budget_is_written_in_the_script_format() {
    let text = render_budget(
        "a machine",
        &[(CASES[0], 17.94), (CASES[1], 2.85), (CASES[2], 1.8)],
    );
    assert_eq!(
        text,
        "{\n \"machine\": \"a machine\",\n \"seconds\": {\n  \"first_party_rebuild\": 17.9,\n  \"touch_base\": 2.9,\n  \"touch_leaf\": 1.8\n }\n}"
    );
}

#[test]
fn the_real_budget_reads_and_writes_back_identically() {
    let repo = real_repo();
    let text = repo.read_text(BUDGET).unwrap();
    let (machine, seconds) = parse_budget(&text).unwrap();
    let measured: Vec<(&str, f64)> = CASES
        .iter()
        .map(|case| (*case, seconds.iter().find(|(k, _)| k == case).unwrap().1))
        .collect();
    assert_eq!(
        render_budget(&machine.unwrap(), &measured),
        text.trim_end_matches('\n')
    );
}

#[test]
fn a_damaged_budget_is_an_error() {
    assert!(parse_budget("not json").is_err());
    assert!(parse_budget("{}").is_err());
}
