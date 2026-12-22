use atlas_mcp::Json;

use crate::pyjson::{dump_pretty, dumps, float_repr, round_to};
use crate::test_support::real_repo;

#[test]
fn floats_print_like_python_repr() {
    assert_eq!(float_repr(1049.0), "1049.0");
    assert_eq!(float_repr(299_200.0), "299200.0");
    assert_eq!(float_repr(0.25), "0.25");
    assert_eq!(float_repr(0.0001), "0.0001");
    assert_eq!(float_repr(0.0), "0.0");
    assert_eq!(float_repr(-0.0), "-0.0");
    assert_eq!(float_repr(1e-5), "1e-05");
    assert_eq!(float_repr(1.5e-7), "1.5e-07");
    assert_eq!(float_repr(1e16), "1e+16");
    assert_eq!(float_repr(1.25e22), "1.25e+22");
    assert_eq!(float_repr(1e15), "1000000000000000.0");
    assert_eq!(float_repr(12.345_678_901_234_5), "12.3456789012345");
}

#[test]
fn rounding_follows_python_round() {
    assert!(
        (round_to(0.25, 1) - 0.2).abs() < 1e-12,
        "exact tie goes to even"
    );
    assert!(
        (round_to(2.675, 2) - 2.67).abs() < 1e-12,
        "the binary value is below the tie"
    );
    assert!((round_to(1234.56, 1) - 1234.6).abs() < 1e-12);
    assert!(round_to(0.00004, 4).abs() < 1e-12);
}

#[test]
fn pretty_form_sorts_keys_indents_by_one_and_has_no_trailing_newline() {
    let json = Json::Object(vec![
        ("b".into(), Json::Int(1)),
        (
            "a".into(),
            Json::Object(vec![
                ("z".into(), Json::Null),
                ("y".into(), Json::Float(2.0)),
            ]),
        ),
        ("e".into(), Json::Object(vec![])),
        (
            "l".into(),
            Json::Array(vec![Json::Bool(true), Json::Str("x".into())]),
        ),
    ]);
    assert_eq!(
        dump_pretty(&json),
        "{\n \"a\": {\n  \"y\": 2.0,\n  \"z\": null\n },\n \"b\": 1,\n \"e\": {},\n \"l\": [\n  true,\n  \"x\"\n ]\n}"
    );
}

#[test]
fn strings_are_escaped_like_ensure_ascii() {
    let text = Json::Str("a\"b\\c\nd\u{e9}\u{1f600}".into());
    assert_eq!(dumps(&text), "\"a\\\"b\\\\c\\nd\\u00e9\\ud83d\\ude00\"");
}

#[test]
fn the_compact_form_uses_comma_space_and_colon_space_in_the_given_order() {
    let json = Json::Object(vec![
        ("loop".into(), Json::Str("x".into())),
        (
            "runs".into(),
            Json::Array(vec![Json::Float(1.5), Json::Float(2.0)]),
        ),
        ("load".into(), Json::Null),
    ]);
    assert_eq!(
        dumps(&json),
        "{\"loop\": \"x\", \"runs\": [1.5, 2.0], \"load\": null}"
    );
}

#[test]
fn the_real_baseline_files_survive_a_read_and_write_byte_for_byte() {
    // The files were written by Python's json.dump(indent=1, sort_keys=True).
    for rel in ["scripts/bench-baseline.json", "scripts/build-budget.json"] {
        let text = real_repo().read_text(rel).unwrap();
        let json = atlas_mcp::parse(&text).unwrap();
        assert_eq!(dump_pretty(&json), text.trim_end_matches('\n'), "{rel}");
    }
}
