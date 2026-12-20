//! Tests of the JSON reader.

use super::json::{parse, Json, JsonError, JsonLimits};

fn limits() -> JsonLimits {
    JsonLimits {
        depth: 8,
        values: 1000,
    }
}

fn ok(text: &str) -> Json {
    parse(text.as_bytes(), &limits()).unwrap()
}

fn syntax_at(text: &str) -> usize {
    match parse(text.as_bytes(), &limits()) {
        Err(JsonError::Syntax { at, .. }) => at,
        other => panic!("{text:?}: {other:?}"),
    }
}

#[test]
fn it_reads_every_kind_of_value() {
    let json = ok(" { \"a\" : [1, -2.5e1, true, false, null, \"x\"], \"b\": {} } ");
    let list = json.get("a").and_then(Json::as_arr).unwrap();
    assert_eq!(list.len(), 6);
    assert_eq!(list[1].as_f64(), Some(-25.0));
    assert_eq!(list[2], Json::Bool(true));
    assert_eq!(list[5].as_str(), Some("x"));
    assert!(json.get("b").and_then(Json::as_obj).unwrap().is_empty());
}

#[test]
fn strings_have_escapes_and_surrogate_pairs() {
    assert_eq!(
        ok("\"a\\n\\t\\\"\\\\\\/\\u0041\"").as_str(),
        Some("a\n\t\"\\/A")
    );
    assert_eq!(ok("\"\\ud83d\\ude00\"").as_str(), Some("\u{1f600}")); // lang-ignore
    for bad in [
        "\"\\ud83d\"",
        "\"\\ude00\"",
        "\"\\x\"",
        "\"\\u12\"",
        "\"a\nb\"",
    ] {
        syntax_at(bad);
    }
}

#[test]
fn the_error_names_the_place() {
    assert_eq!(syntax_at("[1, 2,, 3]"), 6);
    assert_eq!(syntax_at("{\"a\" 1}"), 5);
    assert_eq!(syntax_at("[1] x"), 4);
    assert_eq!(syntax_at(""), 0);
    assert_eq!(syntax_at("[1, 2"), 5);
}

#[test]
fn numbers_follow_the_json_grammar_and_must_be_finite() {
    for good in ["0", "-0", "10", "1.5", "1e3", "1E-3", "-1.25e+2"] {
        ok(good);
    }
    for bad in [
        "01", "1.", ".5", "-", "+1", "1e", "0x10", "NaN", "Infinity", "1e999", "-1e999",
    ] {
        assert!(parse(bad.as_bytes(), &limits()).is_err(), "{bad}");
    }
}

#[test]
fn integers_are_whole_numbers_inside_the_exact_range() {
    assert_eq!(ok("7").as_usize(), Some(7));
    assert_eq!(ok("7.0").as_usize(), Some(7));
    for not in ["7.5", "-1", "9007199254740992", "1e300"] {
        assert_eq!(ok(not).as_usize(), None, "{not}");
    }
}

#[test]
fn depth_and_value_count_are_limited_before_memory_grows() {
    let deep = format!("{}{}", "[".repeat(9), "]".repeat(9));
    assert!(matches!(
        parse(deep.as_bytes(), &limits()),
        Err(JsonError::Limit {
            what: "json_depth",
            ..
        })
    ));
    let eight = format!("{}{}", "[".repeat(8), "]".repeat(8));
    assert!(parse(eight.as_bytes(), &limits()).is_ok());
    let wide = format!("[{}0]", "0,".repeat(1000));
    assert!(matches!(
        parse(wide.as_bytes(), &limits()),
        Err(JsonError::Limit {
            what: "json_values",
            ..
        })
    ));
}

#[test]
fn text_that_is_not_utf8_is_refused() {
    assert!(matches!(
        parse(b"\"\xff\"", &limits()),
        Err(JsonError::Syntax { at: 1, .. })
    ));
}
