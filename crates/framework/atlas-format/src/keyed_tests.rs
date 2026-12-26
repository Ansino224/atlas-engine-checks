//! Tests of keyed list elements: `props[rock1].hp: 5`, `unset props[rock2]`, an element
//! added by its identifier.

use atlas_reflect::Value;

use crate::{
    apply_edit, layer_to_text, parse_layer, resolve, ComposeLimits, Edit, Limits, MemorySource, Op,
};

fn s(name: &str, value: Value) -> (String, Value) {
    (name.to_owned(), value)
}

fn prop(id: &str, hp: u64) -> Value {
    Value::Struct(vec![
        s("id", Value::Str(id.into())),
        s("hp", Value::UInt(hp)),
    ])
}

fn world() -> Vec<(String, Value)> {
    vec![s(
        "props",
        Value::List(vec![
            Value::Struct(vec![
                s("id", Value::Str("rock1".into())),
                s("hp", Value::UInt(10)),
                s("name", Value::Str("grunt".into())),
            ]),
            prop("rock2", 7),
            Value::UInt(99), // not a struct: never matched, never touched
        ]),
    )]
}

fn edit(path: &[&str], op: Op) -> Edit {
    Edit {
        path: path.iter().map(|p| (*p).to_owned()).collect(),
        op,
        span: atlas_core::Span::new("f.atl", 0, 0),
    }
}

fn applied(edits: &[Edit]) -> atlas_core::Result<Vec<(String, Value)>> {
    let mut fields = world();
    for e in edits {
        apply_edit(&mut fields, "f.atl", e)?;
    }
    Ok(fields)
}

fn props(fields: &[(String, Value)]) -> &[Value] {
    match &fields[0].1 {
        Value::List(items) => items,
        other => panic!("a list, found {other:?}"),
    }
}

fn error(result: atlas_core::Result<impl std::fmt::Debug>) -> String {
    result.unwrap_err().to_string()
}

#[test]
fn an_edit_inside_an_element_touches_only_that_element() {
    let fields = applied(&[edit(&["props[rock1]", "hp"], Op::Set(Value::UInt(5)))]).unwrap();
    let items = props(&fields);
    assert_eq!(items[0].field("hp"), Some(&Value::UInt(5)));
    assert_eq!(items[0].field("name"), Some(&Value::Str("grunt".into())));
    assert_eq!(items[1], prop("rock2", 7), "the other element is untouched");
    assert_eq!(items.len(), 3);
}

#[test]
fn setting_an_element_merges_into_it_and_replace_discards_the_rest() {
    let merged = applied(&[edit(
        &["props[rock1]"],
        Op::Set(Value::Struct(vec![s("hp", Value::UInt(1))])),
    )])
    .unwrap();
    assert_eq!(
        props(&merged)[0].field("name"),
        Some(&Value::Str("grunt".into()))
    );
    assert_eq!(props(&merged)[0].field("hp"), Some(&Value::UInt(1)));
    let replaced = applied(&[edit(&["props[rock1]"], Op::Replace(prop("rock1", 3)))]).unwrap();
    assert_eq!(props(&replaced)[0], prop("rock1", 3));
}

#[test]
fn an_unknown_identifier_adds_an_element_at_the_end() {
    let fields = applied(&[edit(&["props[rock3]"], Op::Set(prop("rock3", 1)))]).unwrap();
    let items = props(&fields);
    assert_eq!(items.len(), 4);
    assert_eq!(items[3], prop("rock3", 1));
    assert_eq!(
        items[0].field("id"),
        Some(&Value::Str("rock1".into())),
        "the others stay in place"
    );
}

#[test]
fn unset_removes_the_element_and_keeps_the_order_of_the_rest() {
    let fields = applied(&[edit(&["props[rock1]"], Op::Unset)]).unwrap();
    assert_eq!(props(&fields), [prop("rock2", 7), Value::UInt(99)]);
}

#[test]
fn numbers_match_integer_identifiers() {
    let mut fields = vec![s(
        "slots",
        Value::List(vec![
            Value::Struct(vec![s("id", Value::UInt(7)), s("v", Value::Int(1))]),
            Value::Struct(vec![s("id", Value::Int(-2)), s("v", Value::Int(2))]),
        ]),
    )];
    apply_edit(
        &mut fields,
        "f.atl",
        &edit(&["slots[7]", "v"], Op::Set(Value::Int(10))),
    )
    .unwrap();
    let Value::List(items) = &fields[0].1 else {
        panic!("a list")
    };
    assert_eq!(items[0].field("v"), Some(&Value::Int(10)));
    assert_eq!(items[1].field("v"), Some(&Value::Int(2)));
}

#[test]
fn edits_that_cannot_apply_are_refused_and_say_why() {
    let missing = error(applied(&[edit(&["props[rock9]"], Op::Unset)]));
    assert!(
        missing.contains("ATL-FORMAT-0012") && missing.contains("no element with id `rock9`"),
        "{missing}"
    );
    let deep = error(applied(&[edit(
        &["props[rock9]", "hp"],
        Op::Set(Value::UInt(1)),
    )]));
    assert!(deep.contains("no element with id `rock9`"), "{deep}");
    let wrong_id = error(applied(&[edit(
        &["props[rock3]"],
        Op::Set(prop("rock4", 1)),
    )]));
    assert!(wrong_id.contains("`id: rock3`"), "{wrong_id}");
    let no_id = error(applied(&[edit(
        &["props[rock3]"],
        Op::Set(Value::Struct(vec![s("hp", Value::UInt(1))])),
    )]));
    assert!(no_id.contains("`id: rock3`"), "{no_id}");
    let not_a_struct = error(applied(&[edit(&["props[rock3]"], Op::Set(Value::UInt(1)))]));
    assert!(not_a_struct.contains("must be a struct"), "{not_a_struct}");
    let not_a_list = error({
        let mut fields = vec![s("n", Value::UInt(1))];
        apply_edit(&mut fields, "f.atl", &edit(&["n[a]"], Op::Unset)).map(|()| fields)
    });
    assert!(not_a_list.contains("is not a list"), "{not_a_list}");
    let absent_list = error({
        let mut fields = vec![];
        apply_edit(&mut fields, "f.atl", &edit(&["nope[a]"], Op::Unset)).map(|()| fields)
    });
    assert!(
        absent_list.contains("`nope` does not exist"),
        "{absent_list}"
    );
}

#[test]
fn an_existing_element_keeps_its_identity_whatever_the_edit_says() {
    for op in [
        Op::Set(prop("other", 1)),
        Op::Replace(prop("other", 1)),
        Op::Replace(Value::Struct(vec![s("hp", Value::UInt(1))])),
        Op::Set(Value::UInt(1)),
        Op::Replace(Value::UInt(1)),
    ] {
        let message = error(applied(&[edit(&["props[rock1]"], op.clone())]));
        assert!(message.contains("ATL-FORMAT-0012"), "{op:?}: {message}");
    }
}

#[test]
fn negative_identifiers_and_a_missing_list_work() {
    let mut fields = vec![s(
        "slots",
        Value::List(vec![Value::Struct(vec![
            s("id", Value::Int(-2)),
            s("v", Value::Int(2)),
        ])]),
    )];
    apply_edit(
        &mut fields,
        "f.atl",
        &edit(&["slots[-2]", "v"], Op::Set(Value::Int(20))),
    )
    .unwrap();
    let Value::List(items) = &fields[0].1 else {
        panic!("a list")
    };
    assert_eq!(items[0].field("v"), Some(&Value::Int(20)));

    let mut empty = Vec::new();
    apply_edit(
        &mut empty,
        "f.atl",
        &edit(&["xs[a]"], Op::Set(prop("a", 1))),
    )
    .unwrap();
    assert_eq!(
        empty,
        vec![s("xs", Value::List(vec![prop("a", 1)]))],
        "the first element creates the list"
    );
}

#[test]
fn two_elements_with_one_identifier_make_an_edit_ambiguous() {
    let mut fields = vec![s("xs", Value::List(vec![prop("a", 1), prop("a", 2)]))];
    let result = apply_edit(
        &mut fields,
        "f.atl",
        &edit(&["xs[a]", "hp"], Op::Set(Value::UInt(0))),
    );
    assert!(error(result).contains("two elements have id `a`"));
}

fn layer_text(body: &str) -> String {
    format!("//! atlas level 1\n{body}\n")
}

#[test]
fn the_text_form_reads_and_writes_keyed_paths_canonically() {
    let text = layer_text(
        "{\n  props[rock1].hp: 5,\n  replace props[rock2]: { id: \"rock2\", hp: 1 },\n  unset props[rock3],\n  slots[7]: { id: 7 },\n}",
    );
    let layer = parse_layer("l.atl", &text, &Limits::default()).unwrap();
    assert_eq!(layer.edits[0].path, ["props[rock1]", "hp"]);
    assert_eq!(layer.edits[1].path, ["props[rock2]"]);
    assert_eq!(layer.edits[2].op, Op::Unset);
    assert_eq!(layer.edits[3].path, ["slots[7]"]);
    let written = layer_to_text(&layer).unwrap();
    let again = parse_layer("l.atl", &written, &Limits::default()).unwrap();
    assert_eq!(again, layer);
    assert_eq!(layer_to_text(&again).unwrap(), written, "canonical");
}

#[test]
fn a_bad_key_is_a_syntax_error_pointing_at_it() {
    for body in [
        "{ props[]: 1 }",
        "{ props[a b]: 1 }",
        "{ props[a: 1 }",
        "{ props[a]x: 1 }",
        "{ props[\"a\"]: 1 }",
    ] {
        let result = parse_layer("l.atl", &layer_text(body), &Limits::default());
        let message = error(result);
        assert!(message.contains("ATL-FORMAT-0001"), "{body}: {message}");
    }
    let long = format!("{{ xs[{}]: 1 }}", "a".repeat(200));
    let message = error(parse_layer("l.atl", &layer_text(&long), &Limits::default()));
    assert!(message.contains("ATL-FORMAT-0002"), "{message}");
}

#[test]
fn a_key_that_is_not_writable_is_refused() {
    let mut layer = parse_layer("l.atl", &layer_text("{ a: 1 }"), &Limits::default()).unwrap();
    for bad in ["a[b c]", "a[]", "a[b]c", "[b]"] {
        layer.edits[0].path = vec![bad.to_owned()];
        let message = error(layer_to_text(&layer));
        assert!(message.contains("ATL-FORMAT-0008"), "{bad}: {message}");
    }
}

#[test]
fn an_override_by_identifier_survives_an_insertion_in_the_parent() {
    let source = MemorySource(
        [
            (
                "base.atl",
                layer_text(
                    "{ props: [ { id: \"a\", hp: 1 }, { id: \"b\", hp: 2 } ] }",
                ),
            ),
            (
                "mid.atl",
                "//! atlas level 1\nextends \"base.atl\"\n{ props[c]: { id: \"c\", hp: 3 }, unset props[a] }\n".to_owned(),
            ),
            (
                "top.atl",
                "//! atlas level 1\nextends \"mid.atl\"\n{ props[b].hp: 20, props[c].hp: 30 }\n".to_owned(),
            ),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect(),
    );
    let document = resolve(
        &source,
        "top.atl",
        &Limits::default(),
        &ComposeLimits::default(),
    )
    .unwrap();
    let Some(Value::List(items)) = document.value.field("props") else {
        panic!("a list")
    };
    assert_eq!(items, &[prop("b", 20), prop("c", 30)]);
}
