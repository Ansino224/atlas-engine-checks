//! Tests of `update_text` and `Editor::update`: a whole document written over the text a person
//! wrote keeps their comments, blank lines and order, and changes only what differs (L-format-07).

use atlas_reflect::Value;
use proptest::prelude::*;

use atlas_core::Result;

use crate::{parse, to_text, Document, Editor, Limits};

const HAND: &str = "//! atlas config 1
// Written by hand: keep this.
{
  // the window
  window: {
    vsync: true, // a note on vsync

    width: 1280,
  },

  // the sound comes after the window on purpose
  sound: { volume: 0.5 },
  tags: [\"a\", \"b\"],
}
";

fn update_text(file: &str, old: Option<&str>, document: &Document) -> Result<String> {
    crate::update_text(file, old, document, &Limits::default())
}

fn text(s: &str) -> Value {
    Value::Str(s.to_owned())
}

fn doc(value: Value) -> Document {
    Document::new("config", 1, value)
}

/// The value of `HAND`, with its fields in another order than the text has them.
fn reordered(width: u64, volume: f64, tags: Vec<Value>) -> Value {
    Value::Struct(vec![
        (
            "sound".into(),
            Value::Struct(vec![("volume".into(), Value::Float(volume))]),
        ),
        ("tags".into(), Value::List(tags)),
        (
            "window".into(),
            Value::Struct(vec![
                ("width".into(), Value::UInt(width)),
                ("vsync".into(), Value::Bool(true)),
            ]),
        ),
    ])
}

fn ab() -> Vec<Value> {
    vec![text("a"), text("b")]
}

#[test]
fn an_equal_document_leaves_the_text_byte_for_byte() {
    let out = update_text("t.atl", Some(HAND), &doc(reordered(1280, 0.5, ab()))).unwrap();
    assert_eq!(out, HAND);
}

#[test]
fn a_changed_value_changes_only_its_bytes() {
    let out = update_text("t.atl", Some(HAND), &doc(reordered(1920, 0.5, ab()))).unwrap();
    assert_eq!(out, HAND.replace("1280", "1920"));
}

#[test]
fn two_changed_values_keep_everything_else() {
    let out = update_text("t.atl", Some(HAND), &doc(reordered(1920, 0.25, ab()))).unwrap();
    assert_eq!(
        out,
        HAND.replace("1280", "1920").replace("0.5", "0.25"),
        "{out}"
    );
}

#[test]
fn a_new_field_goes_at_the_end_of_its_struct() {
    let Value::Struct(mut fields) = reordered(1280, 0.5, ab()) else {
        unreachable!()
    };
    fields.push(("name".into(), text("arena")));
    let out = update_text("t.atl", Some(HAND), &doc(Value::Struct(fields))).unwrap();
    assert_eq!(
        out,
        HAND.replace(
            "  tags: [\"a\", \"b\"],\n}",
            "  tags: [\"a\", \"b\"],\n  name: \"arena\",\n}"
        ),
        "{out}"
    );
}

#[test]
fn a_dropped_field_goes_with_its_own_comment_only() {
    let Value::Struct(fields) = reordered(1280, 0.5, ab()) else {
        unreachable!()
    };
    let kept: Vec<_> = fields.into_iter().filter(|(n, _)| n != "sound").collect();
    let out = update_text("t.atl", Some(HAND), &doc(Value::Struct(kept))).unwrap();
    assert_eq!(
        out,
        HAND.replace(
            "  // the sound comes after the window on purpose\n  sound: { volume: 0.5 },\n",
            ""
        ),
        "{out}"
    );
}

#[test]
fn a_list_grows_and_shrinks_in_place() {
    let grown = vec![text("a"), text("b"), text("c")];
    let out = update_text("t.atl", Some(HAND), &doc(reordered(1280, 0.5, grown))).unwrap();
    assert_eq!(
        out,
        HAND.replace("[\"a\", \"b\"]", "[\"a\", \"b\", \"c\"]"),
        "{out}"
    );
    let shrunk = vec![text("a")];
    let out = update_text("t.atl", Some(HAND), &doc(reordered(1280, 0.5, shrunk))).unwrap();
    assert_eq!(out, HAND.replace("[\"a\", \"b\"]", "[\"a\"]"), "{out}");
}

#[test]
fn a_changed_element_keeps_the_comments_of_its_list() {
    let list = "//! atlas config 1\n{\n  items: [\n    // first\n    { n: 1 },\n    { n: 2 }, // second\n  ],\n}\n";
    let item = |n| Value::Struct(vec![("n".into(), Value::UInt(n))]);
    let new = Value::Struct(vec![("items".into(), Value::List(vec![item(1), item(5)]))]);
    let out = update_text("t.atl", Some(list), &doc(new)).unwrap();
    assert_eq!(out, list.replace("n: 2", "n: 5"));
}

#[test]
fn a_value_of_another_kind_is_replaced_whole() {
    let Value::Struct(mut fields) = reordered(1280, 0.5, ab()) else {
        unreachable!()
    };
    fields[0].1 = Value::Bool(false);
    let out = update_text("t.atl", Some(HAND), &doc(Value::Struct(fields))).unwrap();
    assert_eq!(
        out,
        HAND.replace("sound: { volume: 0.5 }", "sound: false"),
        "{out}"
    );
}

#[test]
fn crlf_text_stays_crlf() {
    let crlf = HAND.replace('\n', "\r\n");
    let out = update_text("t.atl", Some(&crlf), &doc(reordered(1920, 0.5, ab()))).unwrap();
    assert_eq!(out, crlf.replace("1280", "1920"));
}

#[test]
fn without_a_text_to_keep_the_document_is_written_canonically() {
    let new = doc(reordered(1920, 0.5, ab()));
    let canonical = to_text(&new).unwrap();
    assert_eq!(update_text("t.atl", None, &new).unwrap(), canonical);
    // A text that does not read, or has another header, has nothing a save can keep.
    assert_eq!(
        update_text("t.atl", Some("not a document"), &new).unwrap(),
        canonical
    );
    let other_type = HAND.replace("atlas config 1", "atlas prefs 1");
    assert_eq!(
        update_text("t.atl", Some(&other_type), &new).unwrap(),
        canonical
    );
    let other_version = HAND.replace("atlas config 1", "atlas config 2");
    assert_eq!(
        update_text("t.atl", Some(&other_version), &new).unwrap(),
        canonical
    );
}

#[test]
fn a_root_that_is_not_a_struct_is_replaced() {
    let list = "//! atlas config 1\n// keep\n[1, 2]\n";
    let out = Editor::new("t.atl")
        .update(list, &Value::List(vec![Value::UInt(1), Value::UInt(3)]))
        .unwrap();
    assert_eq!(out, "//! atlas config 1\n// keep\n[1, 3]\n");
}

fn leaf() -> impl Strategy<Value = Value> {
    prop_oneof![
        any::<bool>().prop_map(Value::Bool),
        (0_u64..1000).prop_map(Value::UInt),
        "[a-z]{0,4}".prop_map(Value::Str),
    ]
}

fn value() -> impl Strategy<Value = Value> {
    leaf().prop_recursive(3, 20, 4, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::List),
            prop::collection::vec(inner, 0..4).prop_map(|items| {
                Value::Struct(
                    items
                        .into_iter()
                        .enumerate()
                        .map(|(i, v)| (format!("f{i}"), v))
                        .collect(),
                )
            }),
        ]
    })
}

fn root() -> impl Strategy<Value = Value> {
    prop::collection::vec(value(), 0..5).prop_map(|items| {
        Value::Struct(
            items
                .into_iter()
                .enumerate()
                .map(|(i, v)| (format!("f{i}"), v))
                .collect(),
        )
    })
}

/// The canonical text with a comment line after the header and before every field line.
fn commented(value: &Value) -> String {
    let mut out = String::new();
    for (i, line) in to_text(&doc(value.clone())).unwrap().lines().enumerate() {
        if i > 0 && line.trim_start().starts_with('f') {
            out.push_str("// note\n");
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    /// Whatever the old text held, the result reads as exactly the new document.
    #[test]
    fn the_result_reads_as_the_new_document(old in root(), new in root()) {
        let before = commented(&old);
        let out = update_text("p.atl", Some(&before), &doc(new.clone())).unwrap();
        let read = parse("p.atl", &out, &Limits::default()).unwrap();
        prop_assert_eq!(to_text(&read).unwrap(), to_text(&doc(new)).unwrap());
    }

    /// Writing the document a text already holds never changes a byte.
    #[test]
    fn the_same_document_keeps_the_text(old in root()) {
        let before = commented(&old);
        let out = update_text("p.atl", Some(&before), &doc(old)).unwrap();
        prop_assert_eq!(out, before);
    }
}
