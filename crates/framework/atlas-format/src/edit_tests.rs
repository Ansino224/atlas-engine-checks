//! Tests of the comment-preserving edits.

use atlas_core::fuzz::mutations;
use atlas_reflect::Value;

use crate::{parse, Editor, Limits, Position, Step};

const DOC: &str = "//! atlas config 1
// top comment
{
  // gravity comment
  gravity: 9.8, // trailing

  name: \"arena\",
  tags: [\"a\", \"b\"],
  limits: {
    // min comment
    min: -1,
    max: 100
  },
}
";

fn ed() -> Editor<'static> {
    Editor::new("t.atl")
}

/// `a.b[2].c` as steps.
pub(crate) fn path(text: &str) -> Vec<Step> {
    let mut steps = Vec::new();
    for part in text.split('.').filter(|p| !p.is_empty()) {
        let (name, mut rest) = part.split_once('[').map_or((part, ""), |(n, r)| (n, r));
        if !name.is_empty() {
            steps.push(Step::Field(name.to_owned()));
        }
        while let Some((index, after)) = rest.split_once(']') {
            steps.push(Step::Index(index.parse().expect("index")));
            rest = after.strip_prefix('[').unwrap_or("");
        }
    }
    steps
}

fn s(text: &str) -> Value {
    Value::Str(text.to_owned())
}

fn float(f: f64) -> Value {
    Value::Float(f)
}

fn read(text: &str) -> Value {
    parse("t.atl", text, &Limits::default())
        .expect("parses")
        .value
}

/// Bytes of `old` that differ: (common prefix, changed length in old).
fn changed(old: &str, new: &str) -> (usize, usize) {
    let (o, n) = (old.as_bytes(), new.as_bytes());
    let prefix = o.iter().zip(n).take_while(|(a, b)| a == b).count();
    let suffix = o[prefix..]
        .iter()
        .rev()
        .zip(n[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    (prefix, o.len() - prefix - suffix)
}

fn lines_with(text: &str, needle: &str) -> usize {
    text.lines().filter(|l| l.contains(needle)).count()
}

#[test]
fn set_keeps_every_comment_and_blank_line() {
    let out = ed().set(DOC, &path("gravity"), &float(10.5)).unwrap();
    assert_eq!(out, DOC.replace("9.8", "10.5"));
    let out = ed().set(DOC, &path("limits.max"), &Value::UInt(7)).unwrap();
    assert_eq!(out, DOC.replace("100", "7"));
}

#[test]
fn set_changes_only_the_bytes_of_the_value() {
    let out = ed().set(DOC, &path("name"), &s("pit")).unwrap();
    let (at, len) = changed(DOC, &out);
    assert_eq!(&DOC[at..at + len], "arena");
    assert_eq!(read(&out), read(&DOC.replace("arena", "pit")));
}

#[test]
fn set_keeps_crlf_documents_crlf() {
    let crlf = DOC.replace('\n', "\r\n");
    let out = ed().set(&crlf, &path("gravity"), &float(1.5)).unwrap();
    assert_eq!(out, crlf.replace("9.8", "1.5"));
    let value = Value::Struct(vec![
        ("min".into(), Value::UInt(0)),
        ("max".into(), Value::UInt(1)),
    ]);
    let out = ed().set(&crlf, &path("limits"), &value).unwrap();
    assert!(
        !out.replace("\r\n", "").contains('\n'),
        "a bare LF: {out:?}"
    );
    assert_eq!(read(&out).field("limits"), Some(&value));
}

#[test]
fn set_keeps_the_trailing_comma_style() {
    let without = "//! atlas config 1\n{\n  a: 1,\n  b: 2\n}\n";
    let with = "//! atlas config 1\n{\n  a: 1,\n  b: 2,\n}\n";
    assert_eq!(
        ed().set(without, &path("b"), &Value::UInt(9)).unwrap(),
        without.replace("b: 2", "b: 9")
    );
    assert_eq!(
        ed().set(with, &path("b"), &Value::UInt(9)).unwrap(),
        with.replace("b: 2", "b: 9")
    );
    let out = ed()
        .insert_field(without, &[], "c", &Value::UInt(3))
        .unwrap();
    assert_eq!(out, "//! atlas config 1\n{\n  a: 1,\n  b: 2,\n  c: 3\n}\n");
    let out = ed().insert_field(with, &[], "c", &Value::UInt(3)).unwrap();
    assert_eq!(out, "//! atlas config 1\n{\n  a: 1,\n  b: 2,\n  c: 3,\n}\n");
}

#[test]
fn set_a_struct_value_keeps_its_comments_outside_the_struct() {
    let value = Value::Struct(vec![("min".into(), Value::UInt(0))]);
    let out = ed().set(DOC, &path("limits"), &value).unwrap();
    for kept in ["top comment", "gravity comment", "trailing"] {
        assert!(out.contains(kept), "{kept} lost: {out}");
    }
    assert!(!out.contains("min comment"));
    assert_eq!(read(&out).field("limits"), Some(&value));
    assert!(out.ends_with("  },\n}\n"), "{out}");
}

#[test]
fn insert_field_matches_the_indentation_of_its_siblings() {
    let doc = "//! atlas config 1\n{\n    a: 1, // one\n    inner: {\n        x: 1,\n    },\n}\n";
    let out = ed()
        .insert_field(doc, &[], "b", &Value::Bool(true))
        .unwrap();
    assert_eq!(
        out,
        "//! atlas config 1\n{\n    a: 1, // one\n    inner: {\n        x: 1,\n    },\n    b: true,\n}\n"
    );
    let out = ed()
        .insert_field(doc, &path("inner"), "y", &Value::Null)
        .unwrap();
    assert!(
        out.contains("        x: 1,\n        y: null,\n    },"),
        "{out}"
    );
    let empty = "//! atlas config 1\n{\n  e: {},\n  l: { },\n}\n";
    assert_eq!(
        ed().insert_field(empty, &path("e"), "k", &Value::Null)
            .unwrap(),
        empty.replace("e: {}", "e: { k: null }")
    );
    let inline = "//! atlas config 1\n{ a: 1 }\n";
    assert_eq!(
        ed().insert_field(inline, &[], "b", &Value::UInt(2))
            .unwrap(),
        "//! atlas config 1\n{ a: 1, b: 2 }\n"
    );
}

#[test]
fn remove_field_removes_its_leading_comment_line_only_when_attached() {
    let doc = "//! atlas config 1\n{\n  a: 1,\n\n  // detached\n\n  // attached\n  b: 2, // gone too\n  c: 3, // kept\n}\n";
    let out = ed().remove_field(doc, &path("b")).unwrap();
    assert_eq!(
        out,
        "//! atlas config 1\n{\n  a: 1,\n\n  // detached\n\n  c: 3, // kept\n}\n"
    );
    let last = "//! atlas config 1\n{\n  a: 1,\n  // note\n  b: 2\n}\n";
    assert_eq!(
        ed().remove_field(last, &path("b")).unwrap(),
        "//! atlas config 1\n{\n  a: 1\n}\n"
    );
    let inline = "//! atlas config 1\n{ a: 1, b: 2 }\n";
    assert_eq!(
        ed().remove_field(inline, &path("a")).unwrap(),
        "//! atlas config 1\n{ b: 2 }\n"
    );
    assert_eq!(
        ed().remove_field(inline, &path("b")).unwrap(),
        "//! atlas config 1\n{ a: 1 }\n"
    );
}

fn el(id: &str) -> Value {
    Value::Struct(vec![("id".into(), s(id))])
}

fn ids(text: &str) -> Vec<String> {
    let Some(Value::List(items)) = read(text).field("xs").cloned() else {
        panic!("a list")
    };
    items
        .iter()
        .map(|i| match i.field("id") {
            Some(Value::Str(t)) => t.clone(),
            other => panic!("{other:?}"),
        })
        .collect()
}

const LIST: &str = "//! atlas scene 1
{
  xs: [
    // first
    { id: \"a\" },
    { id: \"b\" }, // second
    // third
    { id: \"c\" },
  ],
}
";

#[test]
fn insert_element_honours_the_position_rule() {
    let cases = [
        (Position::Before("b".into()), "adbc"),
        (Position::After("b".into()), "abdc"),
        (Position::After("c".into()), "abcd"),
        (Position::Before("a".into()), "dabc"),
        (Position::Index(0), "dabc"),
        (Position::Index(2), "abdc"),
        (Position::Index(3), "abcd"),
    ];
    for (at, want) in cases {
        let out = ed()
            .insert_element(LIST, &path("xs"), &at, &el("d"))
            .unwrap();
        assert_eq!(ids(&out).concat(), want, "{at:?}\n{out}");
        for comment in ["first", "second", "third"] {
            assert_eq!(lines_with(&out, comment), 1, "{comment} in {out}");
        }
    }
    // The new element sits above the comment line attached to the one it precedes.
    let out = ed()
        .insert_element(LIST, &path("xs"), &Position::Before("c".into()), &el("d"))
        .unwrap();
    assert!(
        out.contains("    {\n      id: \"d\",\n    },\n    // third\n    { id: \"c\" },"),
        "{out}"
    );
    for bad in [
        Position::Index(4),
        Position::Before("zz".into()),
        Position::After("zz".into()),
    ] {
        let error = ed()
            .insert_element(LIST, &path("xs"), &bad, &el("d"))
            .unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-FORMAT-0012");
    }
    let inline = "//! atlas scene 1\n{ xs: [1, 2] }\n";
    let out = ed()
        .insert_element(inline, &path("xs"), &Position::Index(1), &Value::UInt(9))
        .unwrap();
    assert_eq!(out, "//! atlas scene 1\n{ xs: [1, 9, 2] }\n");
    let out = ed()
        .insert_element(inline, &path("xs"), &Position::Index(2), &Value::UInt(9))
        .unwrap();
    assert_eq!(out, "//! atlas scene 1\n{ xs: [1, 2, 9] }\n");
}

#[test]
fn remove_element_keeps_neighbour_comments() {
    let out = ed().remove_element(LIST, &path("xs[1]")).unwrap();
    assert_eq!(ids(&out).concat(), "ac");
    assert!(out.contains("// first") && out.contains("// third"));
    assert!(
        !out.contains("second"),
        "the trailing comment goes with its element"
    );
    let out = ed().remove_element(LIST, &path("xs[2]")).unwrap();
    assert_eq!(ids(&out).concat(), "ab");
    assert!(out.contains("// first") && out.contains("// second") && !out.contains("third"));
}

#[test]
fn missing_path_is_a_coded_error_naming_it() {
    for (steps, name) in [
        (path("nope"), "nope"),
        (path("limits.nope"), "limits.nope"),
        (path("tags[5]"), "tags[5]"),
    ] {
        let error = ed().set(DOC, &steps, &Value::Null).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-FORMAT-0012");
        assert!(error.to_string().contains(name), "{error}");
    }
    let error = ed().remove_field(DOC, &path("limits.nope")).unwrap_err();
    assert!(error.to_string().contains("limits.nope"), "{error}");
}

#[test]
fn wrong_shape_is_a_coded_error() {
    let code = |r: atlas_core::Result<String>| r.unwrap_err().code().to_string();
    let v = Value::Null;
    assert_eq!(
        code(ed().set(DOC, &path("gravity.x"), &v)),
        "ATL-FORMAT-0012"
    );
    assert_eq!(code(ed().set(DOC, &path("name[0]"), &v)), "ATL-FORMAT-0012");
    assert_eq!(
        code(ed().insert_field(DOC, &path("tags"), "k", &v)),
        "ATL-FORMAT-0012"
    );
    assert_eq!(
        code(ed().insert_field(DOC, &[], "name", &v)),
        "ATL-FORMAT-0012"
    );
    assert_eq!(
        code(ed().insert_field(DOC, &[], "not valid", &v)),
        "ATL-FORMAT-0012"
    );
    assert_eq!(
        code(ed().insert_element(DOC, &path("limits"), &Position::Index(0), &v)),
        "ATL-FORMAT-0012"
    );
    assert_eq!(
        code(ed().remove_field(DOC, &path("tags[0]"))),
        "ATL-FORMAT-0012"
    );
    assert_eq!(
        code(ed().remove_element(DOC, &path("name"))),
        "ATL-FORMAT-0012"
    );
    assert_eq!(code(ed().remove_field(DOC, &[])), "ATL-FORMAT-0012");
}

#[test]
fn result_that_would_not_parse_is_refused() {
    let doc = "//! atlas config 1\n{ name: \"ab\" }\n";
    let small = Limits {
        max_string: 4,
        ..Limits::default()
    };
    let tight = Editor::new("t.atl").with_limits(small);
    let error = tight.set(doc, &path("name"), &s("abcdefgh")).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-FORMAT-0012");
    assert!(error.to_string().contains("name"), "{error}");
    assert!(tight.set(doc, &path("name"), &s("abc")).is_ok());
    // Text that does not parse in the first place is the parser's error.
    let error = ed().set("{ a: }", &path("a"), &Value::Null).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-FORMAT-0003");
}

#[test]
fn edit_is_idempotent_when_the_value_is_unchanged() {
    let loose = "//! atlas config 1\n{ a: 1.50, // c\n  b: [1,2] }\n";
    assert_eq!(ed().set(loose, &path("a"), &float(1.5)).unwrap(), loose);
    let list = Value::List(vec![Value::UInt(1), Value::UInt(2)]);
    assert_eq!(ed().set(loose, &path("b"), &list).unwrap(), loose);
    assert_eq!(ed().set(DOC, &path("name"), &s("arena")).unwrap(), DOC);
}

#[test]
fn arbitrary_text_with_arbitrary_paths_never_panics() {
    let paths = [
        "",
        "a",
        "a.b",
        "xs[0]",
        "xs[0].id",
        "tags[1]",
        "limits.min",
        "gravity",
    ];
    let v = Value::Struct(vec![("k".into(), Value::List(vec![Value::Null]))]);
    for bytes in mutations(LIST.as_bytes(), 1500).chain(mutations(DOC.as_bytes(), 1500)) {
        let text = String::from_utf8_lossy(&bytes).into_owned();
        for p in paths {
            let steps = path(p);
            let results = [
                ed().set(&text, &steps, &v),
                ed().insert_field(&text, &steps, "n", &v),
                ed().remove_field(&text, &steps),
                ed().insert_element(&text, &steps, &Position::Index(0), &v),
                ed().remove_element(&text, &steps),
            ];
            for out in results.into_iter().flatten() {
                assert!(parse("t.atl", &out, &Limits::default()).is_ok(), "{out:?}");
            }
        }
    }
}

#[test]
fn strings_with_escapes_and_comment_markers_are_located() {
    let doc = "//! atlas config 1\n{ a: \"x\\\"y\\\\\", b: \"// not a comment\", c: 1 }\n";
    let out = ed().set(doc, &path("c"), &Value::UInt(2)).unwrap();
    assert_eq!(out, doc.replace("c: 1", "c: 2"));
    let out = ed().set(doc, &path("b"), &s("q")).unwrap();
    assert_eq!(out, doc.replace("\"// not a comment\"", "\"q\""));
    let out = ed().set(doc, &path("a"), &s("z")).unwrap();
    assert_eq!(out, doc.replace("\"x\\\"y\\\\\"", "\"z\""));
}

#[test]
fn set_many_gives_the_text_of_the_same_sets_one_by_one() {
    let edits = [
        (path("gravity"), float(1.5)),
        (path("limits.max"), Value::Int(7)),
        (path("tags[1]"), s("z")),
        (path("name"), s("arena")),
    ];
    let mut one_by_one = DOC.to_owned();
    for (p, v) in &edits {
        one_by_one = ed().set(&one_by_one, p, v).unwrap();
    }
    let many = ed().set_many(DOC, &edits).unwrap();
    assert_eq!(many, one_by_one);
    assert!(many.contains("// gravity comment") && many.contains("// min comment"));
    // Nothing to change: the text as it was.
    let same = [
        (path("name"), s("arena")),
        (path("limits.min"), Value::Int(-1)),
    ];
    assert_eq!(ed().set_many(DOC, &same).unwrap(), DOC);
    assert_eq!(ed().set_many(DOC, &[]).unwrap(), DOC);
}

#[test]
fn set_many_refuses_overlapping_paths_and_missing_ones() {
    for edits in [
        vec![(path("gravity"), float(1.0)), (path("gravity"), float(2.0))],
        vec![
            (path("limits"), Value::Struct(Vec::new())),
            (path("limits.max"), Value::Int(1)),
        ],
    ] {
        let error = ed().set_many(DOC, &edits).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-FORMAT-0012", "{edits:?}");
    }
    // Two neighbours touching end to start are not an overlap.
    let tags = [(path("tags[0]"), s("x")), (path("tags[1]"), s("y"))];
    let both = ed().set_many(DOC, &tags).unwrap();
    assert!(both.contains("tags: [\"x\", \"y\"]"), "{both}");
    let error = ed()
        .set_many(DOC, &[(path("nothing"), float(1.0))])
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-FORMAT-0012");
}
