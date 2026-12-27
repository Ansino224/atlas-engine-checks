//! Tests of the small JSON reader (INS-8).

use atlas_core::fuzz::mutations;
use proptest::prelude::*;

use crate::json::{parse, Json};

fn text(value: &str) -> Json {
    Json::Text(value.to_owned())
}

#[test]
fn json_values_are_read() {
    let source = r#" { "a" : [1, 0, 18446744073709551615], "b": true, "c": false, "d": null,
        "e": "x\"\\\/\b\f\n\r\t\u0041\ud83d\ude00", "f": {}, "g": [], "a": 2 } "#;
    let value = parse(source).unwrap();
    assert_eq!(
        value.get("a"),
        Some(&Json::List(vec![
            Json::Whole(1),
            Json::Whole(0),
            Json::Whole(u64::MAX)
        ]))
    );
    assert_eq!(value.get("b"), Some(&Json::Bool(true)));
    assert_eq!(value.get("c"), Some(&Json::Bool(false)));
    assert_eq!(value.get("d"), Some(&Json::Other));
    assert_eq!(
        value.get("e"),
        Some(&text("x\"\\/\u{8}\u{c}\n\r\tA\u{1f600}"))
    );
    assert_eq!(value.get("f"), Some(&Json::Object(Vec::new())));
    assert_eq!(value.get("g"), Some(&Json::List(Vec::new())));
    assert_eq!(value.get("z"), None);
    assert_eq!(Json::Other.get("a"), None);
    for number in [
        "-1",
        "1.5",
        "1e3",
        "2E-7",
        "18446744073709551616",
        "-0.5e+1",
    ] {
        assert_eq!(parse(number), Some(Json::Other), "{number}");
    }
}

#[test]
fn bad_json_is_refused() {
    for bad in [
        "",
        " ",
        "{",
        "[",
        "[1,]",
        "{\"a\":1,}",
        "{a:1}",
        "{\"a\"}",
        "[1 2]",
        "\"a",
        "\"\\x\"",
        "\"\\u12\"",
        "\"\\ud800\"",
        "\"\\udc00\"",
        "\"\\ud800\\u0041\"",
        "\"a\nb\"",
        "01",
        "1.",
        ".5",
        "1e",
        "-",
        "+1",
        "nul",
        "true false",
        "NaN",
        "[1]x",
    ] {
        assert_eq!(parse(bad), None, "{bad:?}");
    }
}

#[test]
fn json_depth_is_bounded() {
    let nested = |depth: usize| "[".repeat(depth) + &"]".repeat(depth);
    assert!(parse(&nested(32)).is_some());
    assert_eq!(parse(&nested(33)), None);
    assert_eq!(parse(&"[".repeat(1_000_000)), None);
}

proptest! {
    #[test]
    fn random_json_never_panics(text in "[\\[\\]{}\",:\\\\u0-9a-fe+.-]{0,60}") {
        let _ = parse(&text);
    }
}

#[test]
fn changed_json_never_panics() {
    let source = br#"[{"tag_name":"v1.0.0","draft":false,"assets":[{"name":"a","id":12}]}]"#;
    for changed in mutations(source, 2000) {
        if let Ok(text) = std::str::from_utf8(&changed) {
            let _ = parse(text);
        }
    }
}
