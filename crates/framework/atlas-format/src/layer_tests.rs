//! Tests of layers and composition.

use atlas_core::{apply_edits, Edit as TextEdit};
use atlas_reflect::Value;
use proptest::prelude::*;

use crate::{
    apply_edit, join_path, layer_to_text, parse, parse_layer, resolve, ComposeLimits,
    DirectorySource, Edit, Extends, Layer, Limits, MemorySource, Op,
};

fn layer(text: &str) -> atlas_core::Result<Layer> {
    parse_layer("l.atl", text, &Limits::default())
}

fn doc(kind: &str, body: &str) -> String {
    format!("//! atlas {kind} 1\n{body}\n")
}

fn s(name: &str, value: Value) -> (String, Value) {
    (name.to_owned(), value)
}

fn files(items: &[(&str, &str)]) -> MemorySource {
    MemorySource(
        items
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
    )
}

fn resolved(source: &MemorySource, root: &str) -> atlas_core::Result<Value> {
    resolve(source, root, &Limits::default(), &ComposeLimits::default()).map(|d| d.value)
}

fn error(result: atlas_core::Result<impl std::fmt::Debug>) -> String {
    result.unwrap_err().to_string()
}

#[test]
fn a_plain_document_is_a_layer_of_set_edits() {
    let l = layer(&doc("config", "{ a: 1, b: { c: true }, d.e: \"x\" }")).unwrap();
    assert!(l.extends.is_empty());
    let paths: Vec<String> = l.edits.iter().map(|e| e.path.join(".")).collect();
    assert_eq!(paths, ["a", "b", "d.e"]);
    assert_eq!(l.edits[0].op, Op::Set(Value::UInt(1)));
    assert_eq!(l.header.doc_type, "config");
}

#[test]
fn directives_and_the_three_kinds_of_edit_are_read() {
    let text = "//! atlas config 1\n// parents\nextends \"base.atl\"\nextends  \"../x/y.atl\"\n{\n  gfx.quality: \"low\",\n  replace tags: [\"a\"],\n  unset engine.threads,\n}\n";
    let l = layer(text).unwrap();
    let parents: Vec<&str> = l.extends.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(parents, ["base.atl", "../x/y.atl"]);
    assert_eq!(l.edits[0].path, ["gfx", "quality"]);
    assert_eq!(
        l.edits[1].op,
        Op::Replace(Value::List(vec![Value::Str("a".into())]))
    );
    assert_eq!(l.edits[2].op, Op::Unset);
    assert_eq!(l.edits[2].path, ["engine", "threads"]);
}

#[test]
fn a_field_may_be_named_like_a_keyword() {
    let l = layer(&doc(
        "config",
        "{ unset: 1, replace: 2, extends: 3, unset.x: 4, replace.y: 5 }",
    ))
    .unwrap();
    let paths: Vec<String> = l.edits.iter().map(|e| e.path.join(".")).collect();
    assert_eq!(
        paths,
        ["unset", "replace", "extends", "unset.x", "replace.y"]
    );
    assert!(l.edits.iter().all(|e| matches!(e.op, Op::Set(_))));
}

#[test]
fn layer_syntax_errors_say_what_was_expected() {
    for (text, expected) in [
        (
            "//! atlas config 1\nextends base\n{}\n",
            "a quoted path after `extends`",
        ),
        ("//! atlas config 1\nextends \"a\"\n", "`extends` or `{`"),
        ("//! atlas config 1\n[1]\n", "`extends` or `{`"),
        ("//! atlas config 1\n{ unset }\n", "`:` after the path"),
        ("//! atlas config 1\n{ unset 5 }\n", "`:` after the path"),
        ("//! atlas config 1\n{ a }\n", "`:` after the path"),
        ("//! atlas config 1\n{ a.: 1 }\n", "a field name after `.`"),
        (
            "//! atlas config 1\n{ a: 1 } {}\n",
            "the end of the document",
        ),
        (
            "//! atlas config 1\n{ replace a 1 }\n",
            "`:` after the path",
        ),
    ] {
        let e = error(layer(text));
        assert!(
            e.contains("ATL-FORMAT-0001") && e.contains(expected),
            "{text:?}: {e}"
        );
    }
}

#[test]
fn two_edits_of_one_path_are_refused_pointing_at_both() {
    let source = doc("config", "{ a.b: 1, unset c, a.b: 2 }");
    let diagnostic = layer(&source).unwrap_err().to_diagnostic();
    assert!(diagnostic.to_string().contains("ATL-FORMAT-0004"));
    let first = &diagnostic.labels[0].span;
    let second = diagnostic.span.clone().unwrap();
    assert!(first.start < second.start);
    assert_eq!(&source[first.start..first.end], "a.b: 1");
    let contradiction = doc("config", "{ unset a, a: 1 }");
    assert!(error(layer(&contradiction)).contains("ATL-FORMAT-0004"));
}

#[test]
fn a_missing_comma_between_edits_has_a_fix() {
    let source = doc("config", "{ a: 1 unset b }");
    let d = layer(&source).unwrap_err().to_diagnostic();
    let edits: Vec<&TextEdit> = d.fixes[0].edits.iter().collect();
    let fixed = apply_edits(&source, &edits).unwrap();
    assert!(layer(&fixed).is_ok(), "{fixed}");
}

#[test]
fn the_plain_reader_does_not_accept_composition_syntax() {
    let text = doc("config", "{ unset a }");
    assert!(parse("t", &text, &Limits::default()).is_err());
    let text = "//! atlas config 1\nextends \"a\"\n{}\n";
    assert!(parse("t", text, &Limits::default()).is_err());
}

fn apply_all(base: Value, edits: &[Edit]) -> atlas_core::Result<Value> {
    let Value::Struct(mut fields) = base else {
        panic!("a struct")
    };
    for e in edits {
        apply_edit(&mut fields, "f.atl", e)?;
    }
    Ok(Value::Struct(fields))
}

fn edit(path: &str, op: Op) -> Edit {
    Edit {
        path: path.split('.').map(str::to_owned).collect(),
        op,
        span: atlas_core::Span::new("f.atl", 0, 0),
    }
}

fn base() -> Value {
    Value::Struct(vec![
        s(
            "gfx",
            Value::Struct(vec![
                s("quality", Value::Str("high".into())),
                s("vsync", Value::Bool(true)),
            ]),
        ),
        s("tags", Value::List(vec![Value::UInt(1), Value::UInt(2)])),
        s("n", Value::UInt(5)),
    ])
}

#[test]
fn set_merges_structs_replaces_everything_else_and_keeps_the_order() {
    let merged = apply_all(
        base(),
        &[
            edit(
                "gfx",
                Op::Set(Value::Struct(vec![
                    s("vsync", Value::Bool(false)),
                    s("fov", Value::UInt(90)),
                ])),
            ),
            edit("tags", Op::Set(Value::List(vec![Value::UInt(9)]))),
            edit("n", Op::Set(Value::Str("five".into()))),
        ],
    )
    .unwrap();
    assert_eq!(
        merged,
        Value::Struct(vec![
            s(
                "gfx",
                Value::Struct(vec![
                    s("quality", Value::Str("high".into())),
                    s("vsync", Value::Bool(false)),
                    s("fov", Value::UInt(90))
                ])
            ),
            s("tags", Value::List(vec![Value::UInt(9)])),
            s("n", Value::Str("five".into())),
        ])
    );
}

#[test]
fn replace_discards_what_was_there_and_unset_removes_it() {
    let out = apply_all(
        base(),
        &[
            edit(
                "gfx",
                Op::Replace(Value::Struct(vec![s("fov", Value::UInt(70))])),
            ),
            edit("tags", Op::Unset),
        ],
    )
    .unwrap();
    assert_eq!(
        out.field("gfx"),
        Some(&Value::Struct(vec![s("fov", Value::UInt(70))]))
    );
    assert_eq!(out.field("tags"), None);
    assert_eq!(out.field("n"), Some(&Value::UInt(5)));
    let nested = apply_all(base(), &[edit("gfx.vsync", Op::Unset)]).unwrap();
    assert_eq!(nested.field("gfx").and_then(|g| g.field("vsync")), None);
    assert!(nested
        .field("gfx")
        .and_then(|g| g.field("quality"))
        .is_some());
}

#[test]
fn a_path_creates_the_structs_it_needs() {
    let out = apply_all(base(), &[edit("a.b.c", Op::Set(Value::UInt(1)))]).unwrap();
    let c = out
        .field("a")
        .and_then(|a| a.field("b"))
        .and_then(|b| b.field("c"));
    assert_eq!(c, Some(&Value::UInt(1)));
    let replaced = apply_all(base(), &[edit("x.y", Op::Replace(Value::Null))]).unwrap();
    assert!(replaced.field("x").is_some());
}

#[test]
fn edits_that_cannot_apply_are_refused_with_their_span() {
    let through_value = error(apply_all(base(), &[edit("n.x", Op::Set(Value::Null))]));
    assert!(
        through_value.contains("ATL-FORMAT-0012") && through_value.contains("`n` holds a value"),
        "{through_value}"
    );
    let missing = error(apply_all(base(), &[edit("nope", Op::Unset)]));
    assert!(missing.contains("no such field to unset"), "{missing}");
    let deep = error(apply_all(base(), &[edit("nope.x", Op::Unset)]));
    assert!(deep.contains("`nope` does not exist"), "{deep}");
    let no_path = error(apply_all(
        base(),
        &[Edit {
            path: vec![],
            op: Op::Unset,
            span: atlas_core::Span::new("f", 0, 0),
        }],
    ));
    assert!(no_path.contains("path is empty"), "{no_path}");
}

#[test]
fn a_chain_applies_parents_first_and_later_layers_win() {
    let source = files(&[
        ("c.atl", &doc("config", "{ a: 1, b: { x: 1, y: 1 }, z: 0 }")),
        (
            "b.atl",
            "//! atlas config 1\nextends \"c.atl\"\n{ b: { y: 2 }, unset z, w: 7 }\n",
        ),
        (
            "a.atl",
            "//! atlas config 1\nextends \"b.atl\"\n{ a: 9, b.x: 5 }\n",
        ),
    ]);
    let value = resolved(&source, "a.atl").unwrap();
    assert_eq!(
        value,
        Value::Struct(vec![
            s("a", Value::UInt(9)),
            s(
                "b",
                Value::Struct(vec![s("x", Value::UInt(5)), s("y", Value::UInt(2))])
            ),
            s("w", Value::UInt(7)),
        ])
    );
}

#[test]
fn several_parents_apply_in_order_and_a_shared_base_is_applied_once() {
    let source = files(&[
        ("d.atl", &doc("config", "{ k: \"base\", only_d: 1 }")),
        (
            "b.atl",
            "//! atlas config 1\nextends \"d.atl\"\n{ k: \"from b\" }\n",
        ),
        (
            "c.atl",
            "//! atlas config 1\nextends \"d.atl\"\n{ c: true }\n",
        ),
        (
            "a.atl",
            "//! atlas config 1\nextends \"b.atl\"\nextends \"c.atl\"\n{ a: 1 }\n",
        ),
    ]);
    let value = resolved(&source, "a.atl").unwrap();
    // If d.atl were applied again after b.atl, `k` would be "base" again.
    assert_eq!(value.field("k"), Some(&Value::Str("from b".into())));
    assert_eq!(value.field("only_d"), Some(&Value::UInt(1)));
    assert_eq!(value.field("c"), Some(&Value::Bool(true)));
    let names: Vec<&str> = match &value {
        Value::Struct(f) => f.iter().map(|(n, _)| n.as_str()).collect(),
        _ => vec![],
    };
    assert_eq!(names, ["k", "only_d", "c", "a"]);
}

#[test]
fn paths_are_relative_to_the_file_that_names_them() {
    let source = files(&[
        ("base/common.atl", &doc("config", "{ level: 1 }")),
        (
            "game/a.atl",
            "//! atlas config 1\nextends \"../base/common.atl\"\n{ own: 2 }\n",
        ),
    ]);
    let value = resolved(&source, "game/a.atl").unwrap();
    assert_eq!(value.field("level"), Some(&Value::UInt(1)));
    assert_eq!(value.field("own"), Some(&Value::UInt(2)));
}

#[test]
fn a_cycle_is_an_error_naming_the_files_and_pointing_at_the_line() {
    let source = files(&[
        ("a.atl", "//! atlas config 1\nextends \"b.atl\"\n{}\n"),
        ("b.atl", "//! atlas config 1\nextends \"c.atl\"\n{}\n"),
        ("c.atl", "//! atlas config 1\nextends \"a.atl\"\n{}\n"),
    ]);
    let diagnostic = resolve(
        &source,
        "a.atl",
        &Limits::default(),
        &ComposeLimits::default(),
    )
    .unwrap_err()
    .to_diagnostic();
    assert!(diagnostic.to_string().contains("ATL-FORMAT-0010"));
    assert!(
        diagnostic
            .message
            .contains("a.atl -> b.atl -> c.atl -> a.atl"),
        "{}",
        diagnostic.message
    );
    let span = diagnostic.span.unwrap();
    assert_eq!(span.file, "c.atl", "the line that closes the loop");
    let own = files(&[("a.atl", "//! atlas config 1\nextends \"a.atl\"\n{}\n")]);
    assert!(error(resolved(&own, "a.atl")).contains("a.atl -> a.atl"));
}

#[test]
fn a_missing_parent_points_at_the_extends_line() {
    let source = files(&[("a.atl", "//! atlas config 1\nextends \"missing.atl\"\n{}\n")]);
    let d = resolve(
        &source,
        "a.atl",
        &Limits::default(),
        &ComposeLimits::default(),
    )
    .unwrap_err()
    .to_diagnostic();
    assert!(
        d.to_string().contains("ATL-FORMAT-0014") && d.message.contains("missing.atl"),
        "{d}"
    );
    assert_eq!(d.span.unwrap().file, "a.atl");
    let root = resolved(&files(&[]), "nothing.atl");
    assert!(error(root).contains("ATL-FORMAT-0014"));
}

#[test]
fn a_parent_of_another_type_is_refused() {
    let source = files(&[
        ("p.atl", &doc("scene", "{}")),
        ("c.atl", "//! atlas material 1\nextends \"p.atl\"\n{}\n"),
    ]);
    let e = error(resolved(&source, "c.atl"));
    assert!(
        e.contains("ATL-FORMAT-0013") && e.contains("`material`") && e.contains("`scene`"),
        "{e}"
    );
}

#[test]
fn paths_that_leave_the_project_are_refused() {
    for bad in [
        "../x.atl",
        "/etc/passwd",
        "a\\\\b.atl",
        "c:x.atl",
        "a//b.atl",
        ".",
        "",
        "../../x",
    ] {
        let text = format!("//! atlas config 1\nextends \"{bad}\"\n{{}}\n");
        let source = files(&[("a.atl", &text)]);
        let e = error(resolved(&source, "a.atl"));
        assert!(e.contains("ATL-FORMAT-0011"), "{bad:?}: {e}");
    }
    assert!(join_path("", "../x").is_err());
    assert!(join_path("a/b.atl", "../../x").is_err());
    assert_eq!(join_path("a/b.atl", "../c/./d.atl").unwrap(), "c/d.atl");
    assert_eq!(join_path("a.atl", "b/c.atl").unwrap(), "b/c.atl");
    assert_eq!(join_path("x/y/z.atl", "w.atl").unwrap(), "x/y/w.atl");
    assert!(join_path("", "a/..").is_err(), "it names no file");
    assert!(resolve(
        &files(&[]),
        "../x.atl",
        &Limits::default(),
        &ComposeLimits::default()
    )
    .is_err());
}

#[test]
fn the_length_of_a_chain_and_the_number_of_files_are_limited() {
    let mut items: Vec<(String, String)> = Vec::new();
    for i in 0..30 {
        let text = if i == 29 {
            doc("config", "{}")
        } else {
            format!("//! atlas config 1\nextends \"f{}.atl\"\n{{}}\n", i + 1)
        };
        items.push((format!("f{i}.atl"), text));
    }
    let source = MemorySource(items.into_iter().collect());
    let tight = ComposeLimits {
        max_chain: 5,
        max_files: 100,
    };
    let e = error(resolve(&source, "f0.atl", &Limits::default(), &tight));
    assert!(
        e.contains("ATL-FORMAT-0002") && e.contains("chain of 5 files"),
        "{e}"
    );
    let few = ComposeLimits {
        max_chain: 100,
        max_files: 10,
    };
    let e = error(resolve(&source, "f0.atl", &Limits::default(), &few));
    assert!(e.contains("10 files"), "{e}");
    assert!(resolve(
        &source,
        "f0.atl",
        &Limits::default(),
        &ComposeLimits {
            max_chain: 30,
            max_files: 30
        }
    )
    .is_ok());
    let default_chain = error(resolve(
        &source,
        "f0.atl",
        &Limits::default(),
        &ComposeLimits::default(),
    ));
    assert!(
        default_chain.contains("chain of 16 files"),
        "{default_chain}"
    );
}

#[test]
fn a_failing_edit_points_into_the_file_that_wrote_it() {
    let source = files(&[
        ("p.atl", &doc("config", "{ a: 1 }")),
        (
            "c.atl",
            "//! atlas config 1\nextends \"p.atl\"\n{\n  unset typo,\n}\n",
        ),
    ]);
    let d = resolve(
        &source,
        "c.atl",
        &Limits::default(),
        &ComposeLimits::default(),
    )
    .unwrap_err()
    .to_diagnostic();
    assert!(d.to_string().contains("ATL-FORMAT-0012"));
    let span = d.span.clone().unwrap();
    assert_eq!(span.file, "c.atl");
    let text = "//! atlas config 1\nextends \"p.atl\"\n{\n  unset typo,\n}\n";
    assert_eq!(&text[span.start..span.end], "unset typo");
    let shown = d.render(|f| (f == "c.atl").then_some(text));
    assert!(shown.contains("4 |   unset typo"), "{shown}");
}

#[test]
fn the_resolved_document_takes_the_header_of_the_root_file() {
    let source = files(&[
        (
            "p.atl",
            "//! atlas config 1 schema=0123456789abcdef\n{ a: 1 }\n",
        ),
        ("c.atl", "//! atlas config 3\nextends \"p.atl\"\n{}\n"),
    ]);
    let d = resolve(
        &source,
        "c.atl",
        &Limits::default(),
        &ComposeLimits::default(),
    )
    .unwrap();
    assert_eq!((d.header.version, d.header.schema), (3, None));
    assert_eq!(d.value.field("a"), Some(&Value::UInt(1)));
}

#[test]
fn files_can_come_from_a_directory() {
    let dir = std::env::temp_dir().join(format!("atlas-format-layers-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("base.atl"), doc("config", "{ v: 1 }")).unwrap();
    std::fs::write(
        dir.join("sub/top.atl"),
        "//! atlas config 1\nextends \"../base.atl\"\n{ v: 2 }\n",
    )
    .unwrap();
    let source = DirectorySource::new(&dir);
    let d = resolve(
        &source,
        "sub/top.atl",
        &Limits::default(),
        &ComposeLimits::default(),
    )
    .unwrap();
    assert_eq!(d.value.field("v"), Some(&Value::UInt(2)));
    let e = resolve(
        &source,
        "sub/none.atl",
        &Limits::default(),
        &ComposeLimits::default(),
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("ATL-FORMAT-0014"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}

fn identifier() -> impl Strategy<Value = String> {
    "[a-z_][a-z0-9_]{0,6}"
}

fn scalar() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<u64>().prop_map(Value::UInt),
        (i64::MIN..0_i64).prop_map(Value::Int),
        "[ -~]{0,8}".prop_map(Value::Str),
    ]
}

fn edit_strategy() -> impl Strategy<Value = Edit> {
    (
        prop::collection::vec(identifier(), 1..4),
        prop_oneof![
            scalar().prop_map(Op::Set),
            scalar().prop_map(Op::Replace),
            Just(Op::Unset),
        ],
    )
        .prop_map(|(path, op)| Edit {
            path,
            op,
            span: atlas_core::Span::new("p", 0, 0),
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn a_layer_survives_writing_and_reading_and_its_text_is_canonical(
        edits in prop::collection::vec(edit_strategy(), 0..6),
        parents in prop::collection::vec("[a-z]{1,5}\\.atl", 0..3),
    ) {
        // Paths must be unique for the reader; keep the first edit of each.
        let mut seen = Vec::new();
        let edits: Vec<Edit> = edits.into_iter().filter(|e| { let new = !seen.contains(&e.path); seen.push(e.path.clone()); new }).collect();
        let layer = Layer {
            header: crate::Header { doc_type: "config".into(), version: 1, schema: None },
            extends: parents.into_iter().map(|path| Extends { path, span: atlas_core::Span::new("p", 0, 0) }).collect(),
            edits,
        };
        let text = layer_to_text(&layer).unwrap();
        let back = parse_layer("p", &text, &Limits::default()).unwrap();
        prop_assert_eq!(&back, &layer);
        prop_assert_eq!(layer_to_text(&back).unwrap(), text);
    }

    #[test]
    fn arbitrary_layer_text_never_panics(text in any::<String>()) {
        let _ = parse_layer("p", &text, &Limits::default());
        let _ = parse_layer("p", &format!("//! atlas config 1\n{text}"), &Limits::default());
        let _ = parse_layer("p", &format!("//! atlas config 1\nextends \"a\"\n{{ {text} }}"), &Limits::default());
    }

    #[test]
    fn resolving_a_plain_document_gives_the_value_the_plain_reader_gives(
        keys in prop::collection::btree_map(identifier(), scalar(), 0..6),
    ) {
        let value = Value::Struct(keys.into_iter().collect());
        let text = crate::to_text(&crate::Document::new("config", 1, value.clone())).unwrap();
        let source = files(&[("p.atl", &text)]);
        let resolved = resolved(&source, "p.atl").unwrap();
        let plain = parse("p", &text, &Limits::default()).unwrap().value;
        prop_assert_eq!(&resolved, &plain);
    }
}

#[test]
fn unwritable_layers_are_refused() {
    let base_layer = |path: &[&str]| Layer {
        header: crate::Header {
            doc_type: "config".into(),
            version: 1,
            schema: None,
        },
        extends: vec![],
        edits: vec![Edit {
            path: path.iter().map(|s| (*s).to_owned()).collect(),
            op: Op::Unset,
            span: atlas_core::Span::new("p", 0, 0),
        }],
    };
    for path in [&[][..], &[""], &["a-b"], &["1x"], &["a", "b c"]] {
        assert!(
            error(layer_to_text(&base_layer(path))).contains("ATL-FORMAT-0008"),
            "{path:?}"
        );
    }
    let mut bad_parent = base_layer(&["a"]);
    bad_parent.extends = vec![Extends {
        path: "a\nb".into(),
        span: atlas_core::Span::new("p", 0, 0),
    }];
    assert!(error(layer_to_text(&bad_parent)).contains("line break"));
    let mut bad_type = base_layer(&["a"]);
    bad_type.header.doc_type = "Bad".into();
    assert!(layer_to_text(&bad_type).is_err());
}

#[test]
fn merging_goes_down_every_level_of_nested_structs() {
    let deep = Value::Struct(vec![s(
        "a",
        Value::Struct(vec![s(
            "b",
            Value::Struct(vec![s("x", Value::UInt(1)), s("y", Value::UInt(2))]),
        )]),
    )]);
    let patch = Value::Struct(vec![s("b", Value::Struct(vec![s("y", Value::UInt(3))]))]);
    let out = apply_all(deep, &[edit("a", Op::Set(patch))]).unwrap();
    let b = out.field("a").and_then(|a| a.field("b")).unwrap();
    assert_eq!(
        b.field("x"),
        Some(&Value::UInt(1)),
        "the sibling survives the merge"
    );
    assert_eq!(b.field("y"), Some(&Value::UInt(3)));
}

#[test]
fn the_later_parent_wins_a_conflict() {
    let source = files(&[
        ("b.atl", &doc("config", "{ k: \"b\" }")),
        ("c.atl", &doc("config", "{ k: \"c\" }")),
        (
            "a.atl",
            "//! atlas config 1\nextends \"b.atl\"\nextends \"c.atl\"\n{}\n",
        ),
        (
            "a2.atl",
            "//! atlas config 1\nextends \"c.atl\"\nextends \"b.atl\"\n{}\n",
        ),
    ]);
    assert_eq!(
        resolved(&source, "a.atl").unwrap().field("k"),
        Some(&Value::Str("c".into()))
    );
    assert_eq!(
        resolved(&source, "a2.atl").unwrap().field("k"),
        Some(&Value::Str("b".into()))
    );
}

#[test]
fn a_chain_of_exactly_the_limit_is_accepted_and_one_more_is_not() {
    let mut items = Vec::new();
    for i in 0..4 {
        let text = if i == 3 {
            doc("config", "{}")
        } else {
            format!("//! atlas config 1\nextends \"f{}.atl\"\n{{}}\n", i + 1)
        };
        items.push((format!("f{i}.atl"), text));
    }
    let source = MemorySource(items.into_iter().collect());
    let limit = |n| ComposeLimits {
        max_chain: n,
        max_files: 100,
    };
    assert!(resolve(&source, "f0.atl", &Limits::default(), &limit(4)).is_ok());
    assert!(resolve(&source, "f0.atl", &Limits::default(), &limit(3)).is_err());
}

#[test]
fn a_path_of_thirty_two_segments_is_accepted_and_thirty_three_are_not() {
    let path = |n: usize| {
        (0..n)
            .map(|i| format!("s{i}"))
            .collect::<Vec<_>>()
            .join(".")
    };
    assert!(layer(&doc("config", &format!("{{ {}: 1 }}", path(32)))).is_ok());
    let e = error(layer(&doc("config", &format!("{{ {}: 1 }}", path(33)))));
    assert!(
        e.contains("ATL-FORMAT-0002") && e.contains("32 segments"),
        "{e}"
    );
}
