//! Tests of the reader, the writer and the schema hash.

use atlas_core::{apply_edits, Edit};
use atlas_reflect::{reflect, Value};
use proptest::prelude::*;

use crate::{parse, schema_hash, to_text, Document, Header, Limits};
use atlas_reflect::Describe;

fn read(text: &str) -> atlas_core::Result<Document> {
    parse("t.atl", text, &Limits::default())
}

fn doc(body: &str) -> String {
    format!("//! atlas config 1\n{body}\n")
}

fn value_of(body: &str) -> Value {
    read(&doc(body)).unwrap().value
}

fn error_of(text: &str) -> String {
    read(text).unwrap_err().to_string()
}

#[derive(Default)]
struct Arena {
    gravity: f64,
    name: String,
    tags: Vec<String>,
}
reflect!(Arena { gravity: f64, name: String, tags: Vec<String> });

/// Types that share the name `Config` and differ in one thing each, so only the fields can tell
/// their schema hashes apart.
mod variants {
    macro_rules! variant {
        ($module:ident { $($field:ident : $ty:ty),+ }) => {
            pub mod $module {
                use atlas_reflect::reflect;

                #[derive(Default)]
                pub struct Config {
                    $(pub $field: $ty),+
                }
                reflect!(Config { $($field: $ty),+ });
            }
        };
    }

    variant!(base {
        gravity: f64,
        name: String
    });
    variant!(renamed {
        pull: f64,
        name: String
    });
    variant!(retyped {
        gravity: f32,
        name: String
    });
    variant!(reordered {
        name: String,
        gravity: f64
    });
    variant!(extra { gravity: f64, name: String, tags: Vec<String> });
}

const SAMPLE: &str = "\
//! atlas config 1 schema=0123456789abcdef
{
  gravity: 9.8,
  name: \"arena\",
  tags: [\"a\", \"b\"],
  limits: {
    min: -1,
    max: 100,
  },
  rows: [
    [1, 2],
    {
      x: null,
    },
  ],
  empty_list: [],
  empty_struct: {},
}
";

#[test]
fn the_canonical_text_reads_and_writes_back_unchanged() {
    let document = read(SAMPLE).unwrap();
    assert_eq!(document.header.doc_type, "config");
    assert_eq!(document.header.version, 1);
    assert_eq!(document.header.schema, Some(0x0123_4567_89ab_cdef));
    assert_eq!(document.value.field("gravity"), Some(&Value::Float(9.8)));
    assert_eq!(
        document.value.field("limits").and_then(|l| l.field("min")),
        Some(&Value::Int(-1))
    );
    assert_eq!(to_text(&document).unwrap(), SAMPLE);
}

#[test]
fn comments_whitespace_and_trailing_commas_are_accepted_and_dropped() {
    let text = "//! atlas config 2\r\n// a comment\n/// a doc comment\n{ a : 1 ,   b:[1 , 2 ,] , // tail\n c : { } }\n// end\n";
    let document = read(text).unwrap();
    assert_eq!(document.header.version, 2);
    assert_eq!(document.value.field("a"), Some(&Value::UInt(1)));
    assert_eq!(
        to_text(&document).unwrap(),
        "//! atlas config 2\n{\n  a: 1,\n  b: [1, 2],\n  c: {},\n}\n"
    );
}

#[test]
fn headers_are_strict() {
    let bad = |text: &str, reason: &str| {
        let e = error_of(text);
        assert!(
            e.contains("ATL-FORMAT-0003") && e.contains(reason),
            "{text:?}: {e}"
        );
    };
    bad("{}", "does not start");
    bad("// atlas config 1\n{}", "does not start");
    bad("//! atlas \n{}", "type is missing");
    bad("//! atlas Config 1\n{}", "lowercase");
    bad("//! atlas 1x 1\n{}", "lowercase");
    bad("//! atlas config\n{}", "version is missing");
    bad("//! atlas config 0\n{}", "from 1");
    bad("//! atlas config one\n{}", "from 1");
    bad("//! atlas config 1 schema=zz\n{}", "16 lowercase");
    bad(
        "//! atlas config 1 schema=0123456789ABCDEF\n{}",
        "16 lowercase",
    );
    bad("//! atlas config 1 other\n{}", "only `schema=");
    bad(
        "//! atlas config 1 schema=0123456789abcdef extra\n{}",
        "after the schema",
    );
    bad(
        &format!("//! atlas {} 1\n{{}}", "a".repeat(33)),
        "at most 32",
    );
    assert!(read("").is_err());
}

#[test]
fn scalars_have_one_reading_each() {
    assert_eq!(value_of("null"), Value::Null);
    assert_eq!(value_of("true"), Value::Bool(true));
    assert_eq!(value_of("false"), Value::Bool(false));
    assert_eq!(value_of("0"), Value::UInt(0));
    assert_eq!(value_of("18446744073709551615"), Value::UInt(u64::MAX));
    assert_eq!(value_of("-9223372036854775808"), Value::Int(i64::MIN));
    assert_eq!(value_of("-0"), Value::Int(0));
    assert_eq!(value_of("1.5"), Value::Float(1.5));
    assert_eq!(value_of("2e3"), Value::Float(2000.0));
    assert_eq!(value_of("-2.5E-3"), Value::Float(-0.0025));
    assert_eq!(value_of("inf"), Value::Float(f64::INFINITY));
    assert_eq!(value_of("-inf"), Value::Float(f64::NEG_INFINITY));
    assert!(matches!(value_of("nan"), Value::Float(f) if f.is_nan()));
    let Value::Float(zero) = value_of("-0.0") else {
        panic!()
    };
    assert_eq!(
        zero.to_bits(),
        (-0.0_f64).to_bits(),
        "the sign of zero survives"
    );
}

#[test]
fn bad_numbers_name_the_reason_and_point_at_the_text() {
    let bad = |text: &str, reason: &str| {
        let e = error_of(&doc(text));
        assert!(
            e.contains("ATL-FORMAT-0006") && e.contains(reason),
            "{text:?}: {e}"
        );
    };
    bad("01", "leading zeros");
    bad("-", "after `-`");
    bad("1.", "after the point");
    bad("1e", "exponent");
    bad("1e+", "exponent");
    bad("1.5.2", "not a valid number");
    bad("12abc", "not a valid number");
    bad("18446744073709551616", "above the largest");
    bad("-9223372036854775809", "below the smallest");
    bad("1e999", "does not fit");
    for text in ["+1", ".5", "0x10", "1_000"] {
        assert!(read(&doc(text)).is_err(), "{text}");
    }
    let source = doc("[1, 01]");
    let error = read(&source).unwrap_err();
    let diagnostic = error.to_diagnostic();
    let span = diagnostic.span.unwrap();
    assert_eq!(&source[span.start..span.end], "01");
}

#[test]
fn strings_have_escapes_and_reject_anything_ambiguous() {
    assert_eq!(
        value_of(r#""a\"b\\c\nd\re\tf""#),
        Value::Str("a\"b\\c\nd\re\tf".into())
    );
    assert_eq!(
        value_of(r#""\u{e9}\u{1f3ae}\u{0}""#),
        Value::Str("\u{e9}\u{1f3ae}\0".into())
    );
    assert_eq!(
        value_of("\"\u{e9}\u{65e5}\""),
        Value::Str("\u{e9}\u{65e5}".into())
    );
    let bad = |body: &str| assert!(read(&doc(body)).is_err(), "{body}");
    bad(r#""abc"#);
    bad("\"a\nb\"");
    bad("\"a\u{1}b\"");
    bad("\"a\u{7f}b\"");
    bad(r#""\q""#);
    bad(r#""\u0041""#);
    bad(r#""\u{}""#);
    bad(r#""\u{110000}""#);
    bad(r#""\u{d800}""#);
    bad(r#""\u{1234567}""#);
    bad(r#""\u{12""#);
}

#[test]
fn structure_errors_say_what_was_expected_and_where() {
    for (body, expected) in [
        ("{ a 1 }", "`:` after the field name"),
        ("{ a: }", "a value"),
        ("{ 1: 2 }", "a field name or `}`"),
        ("[1, 2", "`,` or `]`"),
        ("{ a: 1", "`,` or `}`"),
        ("[", "a value"),
        ("", "a value"),
        ("maybe", "a value"),
        ("{} {}", "the end of the document"),
        ("@", "a value"),
    ] {
        let e = error_of(&doc(body));
        assert!(
            e.contains("ATL-FORMAT-0001") && e.contains(expected),
            "{body:?}: {e}"
        );
    }
}

#[test]
fn a_duplicate_field_points_at_both_places() {
    let source = doc("{ a: 1, b: 2, a: 3 }");
    let diagnostic = read(&source).unwrap_err().to_diagnostic();
    assert!(diagnostic.to_string().contains("ATL-FORMAT-0004"));
    let (second, first) = (diagnostic.span.clone().unwrap(), &diagnostic.labels[0].span);
    assert_eq!(&source[second.start..second.end], "a");
    assert!(first.start < second.start);
    assert_eq!(diagnostic.labels[0].text, "first defined here");
    let shown = diagnostic.render(|_| Some(source.as_str()));
    assert!(shown.contains("^ first defined here"), "{shown}");
}

#[test]
fn a_missing_comma_comes_with_a_fix_that_makes_the_text_valid() {
    let source = doc("{ a: 1 b: 2 }");
    let diagnostic = read(&source).unwrap_err().to_diagnostic();
    assert_eq!(diagnostic.fixes.len(), 1);
    let fix = &diagnostic.fixes[0];
    assert_eq!(fix.applicability, atlas_core::Applicability::Maybe);
    let edits: Vec<&Edit> = fix.edits.iter().collect();
    let fixed = apply_edits(&source, &edits).unwrap();
    assert_eq!(fixed, doc("{ a: 1, b: 2 }"));
    assert!(read(&fixed).is_ok());
    let list = doc("[1 2]");
    let fixed = {
        let d = read(&list).unwrap_err().to_diagnostic();
        apply_edits(&list, &d.fixes[0].edits.iter().collect::<Vec<_>>()).unwrap()
    };
    assert_eq!(fixed, doc("[1, 2]"));
}

#[test]
fn syntax_errors_render_with_the_line_and_an_underline() {
    let source = doc("{\n  a: 1\n  b: 2,\n}");
    let diagnostic = read(&source).unwrap_err().to_diagnostic();
    let shown = diagnostic.render(|_| Some(source.as_str()));
    assert!(shown.contains("--> t.atl:4:3"), "{shown}");
    assert!(shown.contains("4 |   b: 2,"), "{shown}");
    assert!(shown.contains("= fix (maybe): Insert a comma"), "{shown}");
}

fn nested(depth: usize) -> String {
    format!("{}1{}", "[".repeat(depth), "]".repeat(depth))
}

#[test]
fn every_limit_is_enforced_at_its_edge() {
    let limits = Limits {
        max_bytes: 200,
        max_depth: 4,
        max_items: 6,
        max_string: 5,
        max_number: 6,
        max_name: 4,
    };
    let ok = |body: &str| parse("t", &doc(body), &limits).map(|_| ());
    let refused = |body: &str, limit: &str| {
        let e = ok(body).unwrap_err().to_string();
        assert!(
            e.contains("ATL-FORMAT-0002") && e.contains(limit),
            "{body:?}: {e}"
        );
    };
    ok(&nested(4)).unwrap();
    refused(&nested(5), "depth 4");
    ok("[1, 2, 3, 4, 5]").unwrap();
    refused("[1, 2, 3, 4, 5, 6]", "6 values");
    ok("\"abcde\"").unwrap();
    refused("\"abcdef\"", "5 bytes in a string");
    ok("123456").unwrap();
    refused("1234567", "6 characters in a number");
    ok("{ abcd: 1 }").unwrap();
    refused("{ abcde: 1 }", "4 characters in a name");
    let long = format!("//! atlas config 1\n[{}]\n", "1,".repeat(120));
    let e = parse("t", &long, &limits).unwrap_err().to_string();
    assert!(
        e.contains("ATL-FORMAT-0002") && e.contains("200 bytes"),
        "{e}"
    );
}

#[test]
fn default_limits_allow_deep_documents_but_not_runaway_ones() {
    assert!(read(&doc(&nested(64))).is_ok());
    assert!(read(&doc(&nested(65))).is_err());
    // 100 000 levels must be refused without exhausting the stack.
    assert!(read(&doc(&nested(100_000))).is_err());
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Float(x), Value::Float(y)) => {
            (x.is_nan() && y.is_nan()) || x.to_bits() == y.to_bits()
        }
        (Value::List(x), Value::List(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q))
        }
        (Value::Struct(x), Value::Struct(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|((n, p), (m, q))| n == m && same(p, q))
        }
        _ => a == b,
    }
}

fn scalar() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        (i64::MIN..0_i64).prop_map(Value::Int),
        any::<u64>().prop_map(Value::UInt),
        any::<f64>().prop_map(|f| Value::Float(if f.is_nan() { f64::NAN } else { f })),
        any::<String>().prop_map(Value::Str),
    ]
}

fn value() -> impl Strategy<Value = Value> {
    scalar().prop_recursive(4, 48, 6, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::List),
            prop::collection::btree_map("[a-z_][a-z0-9_]{0,8}", inner, 0..5)
                .prop_map(|m| Value::Struct(m.into_iter().collect())),
        ]
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn any_value_survives_a_round_trip_and_its_text_is_canonical(v in value()) {
        let document = Document::new("config", 3, v);
        let text = to_text(&document).unwrap();
        let back = read(&text).unwrap();
        prop_assert!(same(&back.value, &document.value), "{text}");
        prop_assert_eq!(&back.header, &document.header);
        prop_assert_eq!(to_text(&back).unwrap(), text);
    }

    #[test]
    fn arbitrary_text_never_panics(text in any::<String>()) {
        let _ = read(&text);
        let _ = read(&doc(&text));
    }

    #[test]
    fn damaged_documents_never_panic(v in value(), cut in 0.0..1.0_f64, flip in any::<u8>()) {
        let text = to_text(&Document::new("config", 1, v)).unwrap();
        let at = ((text.len() as f64) * cut) as usize;
        let at = (0..=at).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
        let _ = read(&text[..at]);
        let mut bytes = text.clone().into_bytes();
        if let Some(b) = bytes.get_mut(at) {
            *b ^= flip | 1;
        }
        if let Ok(damaged) = String::from_utf8(bytes) {
            let _ = read(&damaged);
        }
    }
}

#[test]
fn floats_keep_every_bit_and_never_read_back_as_integers() {
    for f in [
        0.0,
        -0.0,
        1.0,
        0.1,
        1e21,
        1e-7,
        f64::MIN_POSITIVE,
        5e-324,
        f64::MAX,
        -f64::MAX,
        123_456_789.012_345_68,
    ] {
        let text = to_text(&Document::new("config", 1, Value::Float(f))).unwrap();
        let Value::Float(back) = read(&text).unwrap().value else {
            panic!("{f} read back as something else: {text}");
        };
        assert_eq!(back.to_bits(), f.to_bits(), "{text}");
    }
}

#[test]
fn lists_of_scalars_stay_on_one_line_up_to_the_limit_and_nothing_else_does() {
    let list = |n: usize| Value::List((0..n).map(|_| Value::Bool(true)).collect());
    let text = |v: Value| to_text(&Document::new("config", 1, v)).unwrap();
    // n items of `true` are 6n characters wide with the brackets: 12 items are 72, 13 are 78.
    assert_eq!(
        text(list(12)).lines().count(),
        2,
        "12 items fit on a line (72 characters)"
    );
    assert!(
        text(list(13)).lines().count() > 3,
        "13 items (78 characters) go one per line"
    );
    let nested = Value::List(vec![Value::List(vec![Value::Int(-1)])]);
    assert_eq!(text(nested), "//! atlas config 1\n[\n  [-1],\n]\n");
}

#[test]
fn unwritable_documents_are_refused_with_a_reason() {
    let refused = |document: &Document| to_text(document).unwrap_err().to_string();
    assert!(refused(&Document::new("Bad", 1, Value::Null)).contains("ATL-FORMAT-0008"));
    assert!(refused(&Document::new("", 1, Value::Null)).contains("ATL-FORMAT-0008"));
    assert!(refused(&Document::new("1x", 1, Value::Null)).contains("ATL-FORMAT-0008"));
    assert!(refused(&Document::new("config", 0, Value::Null)).contains("ATL-FORMAT-0008"));
    assert!(refused(&Document::new(&"a".repeat(33), 1, Value::Null)).contains("ATL-FORMAT-0008"));
    for name in ["", "9a", "a b", "a-b", "\u{e9}"] {
        let v = Value::Struct(vec![(name.to_owned(), Value::Null)]);
        assert!(
            refused(&Document::new("config", 1, v)).contains("is not an identifier"),
            "{name:?}"
        );
    }
}

#[test]
fn the_schema_hash_changes_with_anything_that_matters_to_the_file() {
    use variants::{base, extra, renamed, reordered, retyped};
    let hash = schema_hash(&base::Config::type_info());
    assert_eq!(hash, schema_hash(&base::Config::type_info()), "stable");
    for (what, other) in [
        (
            "a renamed field",
            schema_hash(&renamed::Config::type_info()),
        ),
        ("a changed type", schema_hash(&retyped::Config::type_info())),
        (
            "a different order",
            schema_hash(&reordered::Config::type_info()),
        ),
        ("an added field", schema_hash(&extra::Config::type_info())),
    ] {
        assert_ne!(hash, other, "{what}");
    }
}

#[test]
fn a_reflected_object_round_trips_through_text_with_its_schema() {
    let arena = Arena {
        gravity: 9.8,
        name: "arena".into(),
        tags: vec!["a".into(), "b".into()],
    };
    let text = to_text(&Document::of("config", 1, &arena)).unwrap();
    assert!(text.starts_with("//! atlas config 1 schema="), "{text}");
    let document = read(&text).unwrap();
    let mut back = Arena::default();
    document.read_into("a.atl", &mut back).unwrap();
    assert!((back.gravity - 9.8).abs() < f64::EPSILON);
    assert_eq!((back.name.as_str(), back.tags.len()), ("arena", 2));
}

#[test]
fn a_document_for_another_schema_is_refused_but_one_without_a_claim_is_not() {
    use variants::{base, renamed};
    let text = to_text(&Document::of("config", 1, &base::Config::default())).unwrap();
    let document = read(&text).unwrap();
    let error = document
        .expect_schema::<renamed::Config>("a.atl")
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("ATL-FORMAT-0005") && error.contains("Config"),
        "{error}"
    );
    let mut target = renamed::Config::default();
    assert!(document.read_into("a.atl", &mut target).is_err());
    let unclaimed = Document::new(
        "config",
        1,
        Value::Struct(vec![("pull".into(), Value::Float(2.0))]),
    );
    unclaimed.read_into("a.atl", &mut target).unwrap();
    assert!((target.pull - 2.0).abs() < f64::EPSILON);
}

#[test]
fn a_newer_version_is_refused() {
    let document = Document::new("config", 3, Value::Null);
    assert!(document.expect_version("a.atl", 3).is_ok());
    let error = document.expect_version("a.atl", 2).unwrap_err().to_string();
    assert!(
        error.contains("ATL-FORMAT-0007") && error.contains("version 3"),
        "{error}"
    );
}

#[test]
fn a_document_with_an_unknown_field_fails_in_apply_and_leaves_the_object_alone() {
    let text = "//! atlas config 1\n{ gravity: 1.0, typo: 2 }\n";
    let document = read(text).unwrap();
    let mut arena = Arena {
        gravity: 9.8,
        ..Arena::default()
    };
    assert!(document.read_into("a.atl", &mut arena).is_err());
    assert!(
        (arena.gravity - 9.8).abs() < f64::EPSILON,
        "nothing changed"
    );
}

#[test]
fn header_fields_are_exposed() {
    let h = Header {
        doc_type: "scene".into(),
        version: 7,
        schema: None,
    };
    assert_eq!(Document::new("scene", 7, Value::Null).header, h);
}

#[test]
fn the_byte_limit_accepts_exactly_its_size() {
    let text = doc("[1]");
    let exact = Limits {
        max_bytes: text.len(),
        ..Limits::default()
    };
    assert!(parse("t", &text, &exact).is_ok());
    let one_less = Limits {
        max_bytes: text.len() - 1,
        ..Limits::default()
    };
    assert!(parse("t", &text, &one_less).is_err());
}

#[test]
fn the_schema_is_exactly_sixteen_digits() {
    for digits in ["", "0", "0123", "0123456789abcde", "0123456789abcdef0"] {
        let text = format!("//! atlas config 1 schema={digits}\n{{}}\n");
        assert!(error_of(&text).contains("16 lowercase"), "{digits:?}");
    }
    assert!(read("//! atlas config 1 schema=0123456789abcdef\n{}\n").is_ok());
}

#[test]
fn control_characters_nan_and_infinity_have_their_canonical_text() {
    let text = |v: Value| to_text(&Document::new("config", 1, v)).unwrap();
    let controls = text(Value::Str("a\rb\u{7f}c\u{1}d".into()));
    assert!(controls.contains("a\\rb\\u{7f}c\\u{1}d"), "{controls}");
    assert!(!controls.contains('\r'));
    let back = read(&controls).unwrap();
    assert_eq!(back.value, Value::Str("a\rb\u{7f}c\u{1}d".into()));
    assert!(text(Value::Float(f64::NAN)).contains("nan"));
    assert!(text(Value::Float(f64::INFINITY)).contains("\ninf\n"));
    assert!(text(Value::Float(f64::NEG_INFINITY)).contains("\n-inf\n"));
    for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let round = read(&text(Value::Float(v))).unwrap().value;
        assert!(same(&round, &Value::Float(v)));
    }
}

#[test]
fn nested_values_are_indented_two_spaces_per_level() {
    let v = Value::Struct(vec![(
        "a".into(),
        Value::Struct(vec![(
            "b".into(),
            Value::List(vec![Value::Struct(vec![("c".into(), Value::Null)])]),
        )]),
    )]);
    assert_eq!(
        to_text(&Document::new("config", 1, v)).unwrap(),
        "//! atlas config 1\n{\n  a: {\n    b: [\n      {\n        c: null,\n      },\n    ],\n  },\n}\n"
    );
}

/// Prints the speed of the reader and the writer on a large document. Run with
/// `cargo test -p atlas-format --release throughput -- --ignored --nocapture`.
#[test]
#[ignore = "measurement, not a check"]
fn throughput() {
    let rows: Vec<Value> = (0..20_000_u64)
        .map(|i| {
            Value::Struct(vec![
                ("id".into(), Value::UInt(i)),
                ("name".into(), Value::Str(format!("entity_{i}"))),
                (
                    "position".into(),
                    Value::List(vec![
                        Value::Float(i as f64 * 0.25),
                        Value::Float(1.5),
                        Value::Float(-2.0),
                    ]),
                ),
                ("alive".into(), Value::Bool(i % 3 != 0)),
            ])
        })
        .collect();
    let document = Document::new("table", 1, Value::List(rows));
    let mut best_write = f64::MAX;
    let mut best_read = f64::MAX;
    let mut text = String::new();
    for _ in 0..5 {
        let started = std::time::Instant::now();
        text = to_text(&document).unwrap();
        best_write = best_write.min(started.elapsed().as_secs_f64());
        let started = std::time::Instant::now();
        let back = read(&text).unwrap();
        best_read = best_read.min(started.elapsed().as_secs_f64());
        assert_eq!(back.header.version, 1);
    }
    let mb = text.len() as f64 / 1e6;
    println!(
        "{mb:.2} MB, 100k values: write {:.1} ms ({:.0} MB/s), read {:.1} ms ({:.0} MB/s)",
        best_write * 1e3,
        mb / best_write,
        best_read * 1e3,
        mb / best_read
    );
}

/// A variant: its name, kind and `(field, type)` pairs.
type VariantSpec<'a> = (
    &'static str,
    atlas_reflect::VariantKind,
    &'a [(&'static str, &'static str)],
);

/// An enum description: `Mode { Off, On(f64) }` with the given changes.
fn mode(variants: &[VariantSpec<'_>]) -> atlas_reflect::TypeInfo {
    let mut info = atlas_reflect::TypeInfo::new("Mode", Vec::new());
    info.variants = variants
        .iter()
        .map(|(name, kind, fields)| atlas_reflect::VariantInfo {
            name,
            doc: None,
            kind: *kind,
            fields: fields
                .iter()
                .map(|(n, t)| atlas_reflect::FieldInfo::new(n, t))
                .collect(),
        })
        .collect();
    info
}

#[test]
fn the_schema_hash_of_an_enum_follows_its_variants() {
    use atlas_reflect::VariantKind::{Struct, Tuple, Unit};
    let base = schema_hash(&mode(&[("Off", Unit, &[]), ("On", Tuple, &[("0", "f64")])]));
    for (what, other) in [
        (
            "an added variant",
            mode(&[
                ("Off", Unit, &[]),
                ("On", Tuple, &[("0", "f64")]),
                ("Auto", Unit, &[]),
            ]),
        ),
        (
            "a renamed variant",
            mode(&[("Idle", Unit, &[]), ("On", Tuple, &[("0", "f64")])]),
        ),
        (
            "a variant of another kind",
            mode(&[("Off", Unit, &[]), ("On", Struct, &[("0", "f64")])]),
        ),
        (
            "a retyped variant field",
            mode(&[("Off", Unit, &[]), ("On", Tuple, &[("0", "f32")])]),
        ),
        (
            "an added variant field",
            mode(&[
                ("Off", Unit, &[]),
                ("On", Tuple, &[("0", "f64"), ("1", "f64")]),
            ]),
        ),
        (
            "reordered variants",
            mode(&[("On", Tuple, &[("0", "f64")]), ("Off", Unit, &[])]),
        ),
        (
            "a field moved to the other variant",
            mode(&[("Off", Unit, &[("0", "f64")]), ("On", Tuple, &[])]),
        ),
        ("no variants", mode(&[])),
    ] {
        assert_ne!(base, schema_hash(&other), "{what}");
    }
    assert_eq!(
        base,
        schema_hash(&mode(&[("Off", Unit, &[]), ("On", Tuple, &[("0", "f64")])]))
    );
    // A struct keeps the hash it always had: its name and fields only.
    let point = atlas_reflect::TypeInfo::new(
        "Point",
        vec![
            atlas_reflect::FieldInfo::new("x", "f64"),
            atlas_reflect::FieldInfo::new("y", "f64"),
        ],
    );
    assert_eq!(
        schema_hash(&point),
        atlas_math::fnv1a64("Point\u{1f}x:f64\u{1f}y:f64".as_bytes())
    );
}
