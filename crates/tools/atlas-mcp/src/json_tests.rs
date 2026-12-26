//! Tests for the strict JSON parser and writer.

use proptest::prelude::*;

use crate::{parse, parse_with, write, Json, JsonLimits};

fn code<T: std::fmt::Debug>(r: atlas_core::Result<T>) -> String {
    r.unwrap_err().to_string()
}

fn syntax_error(text: &str) {
    assert!(
        code(parse(text)).contains("ATL-MCP-0001"),
        "should be a syntax error: {text:?}"
    );
}

#[test]
fn parses_every_kind_of_value() {
    let v = parse(r#" { "a": [1, -2, 3.5, 1e3, true, false, null], "b": "x\ny\u00e9\ud83d\ude00", "c": {} } "#).unwrap();
    assert_eq!(
        v,
        Json::Object(vec![
            (
                "a".into(),
                Json::Array(vec![
                    Json::Int(1),
                    Json::Int(-2),
                    Json::Float(3.5),
                    Json::Float(1000.0),
                    Json::Bool(true),
                    Json::Bool(false),
                    Json::Null,
                ])
            ),
            ("b".into(), Json::Str("x\nyé😀".into())), // lang-ignore
            ("c".into(), Json::Object(Vec::new())),
        ])
    );
    assert_eq!(v.get("b"), Some(&Json::Str("x\nyé😀".into()))); // lang-ignore
    assert_eq!(
        parse("\"ñandú ✓ 😀\"").unwrap(), // lang-ignore
        Json::Str("ñandú ✓ 😀".into())    // lang-ignore
    );
    assert_eq!(parse("9223372036854775807").unwrap(), Json::Int(i64::MAX));
    assert_eq!(parse("-9223372036854775808").unwrap(), Json::Int(i64::MIN));
    assert!(
        matches!(parse("9223372036854775808").unwrap(), Json::Float(_)),
        "too big for i64 becomes a float"
    );
}

#[test]
fn rejects_everything_that_is_not_strict_json() {
    for bad in [
        "",
        "   ",
        "[1,]",
        "{\"a\":1,}",
        "[1 2]",
        "{\"a\" 1}",
        "{a:1}",
        "'a'",
        "// c\n1",
        "/* c */ 1",
        "01",
        "+1",
        ".5",
        "1.",
        "-",
        "NaN",
        "Infinity",
        "-Infinity",
        "nul",
        "tru",
        "[",
        "{\"a\":",
        "\"abc",
        "\"a\nb\"",
        "\"\\x41\"",
        "\"\\ud800\"",
        "\"\\udc00\"",
        "\"\\ud800\\u0041\"",
        "1 2",
        "[] []",
        "\u{feff}1",
        "1e",
        "1e+",
        "--1",
        "0x10",
        "\"\\u12\"",
    ] {
        syntax_error(bad);
    }
    // Unescaped control bytes inside a string.
    syntax_error("\"a\u{1}b\"");
}

#[test]
fn duplicate_keys_are_refused_because_they_are_ambiguous() {
    syntax_error(r#"{"a":1,"a":2}"#);
    assert!(parse(r#"{"a":1,"b":2}"#).is_ok());
}

#[test]
fn limits_stop_hostile_input() {
    let deep = "[".repeat(200);
    assert!(code(parse(&deep)).contains("ATL-MCP-0002"));
    let tight = JsonLimits {
        max_depth: 2,
        ..JsonLimits::default()
    };
    assert!(parse_with("[[[1]]]", &tight).is_err());
    assert!(parse_with("[[1]]", &tight).is_ok());
    let few = JsonLimits {
        max_items: 3,
        ..JsonLimits::default()
    };
    assert!(parse_with("[1,2,3,4]", &few).is_err());
    assert!(parse_with("[1,2,3]", &few).is_ok());
    let short = JsonLimits {
        max_string: 3,
        ..JsonLimits::default()
    };
    assert!(parse_with("\"abcd\"", &short).is_err());
    let small = JsonLimits {
        max_bytes: 5,
        ..JsonLimits::default()
    };
    assert!(code(parse_with("[1,2,3]", &small)).contains("ATL-MCP-0002"));
    let digits = JsonLimits {
        max_number: 4,
        ..JsonLimits::default()
    };
    assert!(parse_with("123456", &digits).is_err());
    // A number with an absurd exponent does not silently produce infinity.
    assert!(parse("1e999").is_err());
}

#[test]
fn writes_compact_escaped_json() {
    let v = Json::Object(vec![
        ("k\"ey".into(), Json::Str("a\\b\n\t\u{1}/é😀".into())), // lang-ignore
        (
            "n".into(),
            Json::Array(vec![
                Json::Int(-5),
                Json::Float(1.0),
                Json::Float(1e300),
                Json::Float(2.5e-7),
                Json::Null,
                Json::Bool(true),
            ]),
        ),
    ]);
    let text = write(&v).unwrap();
    assert_eq!(
        text,
        "{\"k\\\"ey\":\"a\\\\b\\n\\t\\u0001/é😀\",\"n\":[-5,1.0,1e300,2.5e-7,null,true]}" // lang-ignore
    );
    assert_eq!(parse(&text).unwrap(), v);
    assert!(code(write(&Json::Float(f64::NAN))).contains("ATL-MCP-0003"));
    assert!(code(write(&Json::Float(f64::INFINITY))).contains("ATL-MCP-0003"));
}

fn any_json() -> impl Strategy<Value = Json> {
    let leaf = prop_oneof![
        Just(Json::Null),
        any::<bool>().prop_map(Json::Bool),
        any::<i64>().prop_map(Json::Int),
        any::<f64>()
            .prop_filter("finite", |f| f.is_finite())
            .prop_map(Json::Float),
        ".{0,10}".prop_map(Json::Str),
    ];
    leaf.prop_recursive(4, 30, 5, |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 0..5).prop_map(Json::Array),
            proptest::collection::btree_map("[a-z]{1,5}", inner, 0..5)
                .prop_map(|m| Json::Object(m.into_iter().collect())),
        ]
    })
}

proptest! {
    #[test]
    fn write_then_parse_is_identity(v in any_json()) {
        let text = write(&v).unwrap();
        prop_assert_eq!(parse(&text).unwrap(), v);
    }

    #[test]
    fn arbitrary_text_never_panics(text in ".{0,200}") {
        let _ = parse(&text);
    }

    #[test]
    fn whatever_parses_writes_back_to_something_that_parses_equal(text in "[ \\[\\]{}:,0-9a-z\".eE+\\-\\\\]{0,60}") {
        if let Ok(v) = parse(&text) {
            prop_assert_eq!(parse(&write(&v).unwrap()).unwrap(), v);
        }
    }
}
