//! Property tests of the edits: the text edit equals the same edit of the model, and the rest of
//! the text is kept.

use atlas_reflect::Value;
use proptest::prelude::*;

use crate::{parse, to_text, Document, Editor, Limits, Position, Step};

fn leaf() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        (-1000_i64..-1).prop_map(Value::Int),
        (0_u64..100_000).prop_map(Value::UInt),
        (-4000_i32..4000).prop_map(|n| Value::Float(f64::from(n) / 4.0 + 0.5)),
        "[a-z ]{0,6}".prop_map(Value::Str),
    ]
}

fn value() -> impl Strategy<Value = Value> {
    leaf().prop_recursive(3, 24, 4, |inner| {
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
    prop::collection::vec(value(), 1..5).prop_map(|items| {
        Value::Struct(
            items
                .into_iter()
                .enumerate()
                .map(|(i, v)| (format!("f{i}"), v))
                .collect(),
        )
    })
}

fn document(value: &Value) -> Document {
    Document::new("config", 1, value.clone())
}

/// Every path of the value, with the value there.
fn paths<'a>(v: &'a Value, here: &mut Vec<Step>, out: &mut Vec<(Vec<Step>, &'a Value)>) {
    out.push((here.clone(), v));
    match v {
        Value::Struct(fields) => {
            for (name, child) in fields {
                here.push(Step::Field(name.clone()));
                paths(child, here, out);
                here.pop();
            }
        }
        Value::List(items) => {
            for (i, child) in items.iter().enumerate() {
                here.push(Step::Index(i));
                paths(child, here, out);
                here.pop();
            }
        }
        _ => {}
    }
}

fn at_mut<'a>(v: &'a mut Value, path: &[Step]) -> &'a mut Value {
    let Some((first, rest)) = path.split_first() else {
        return v;
    };
    let child = match (first, v) {
        (Step::Field(name), Value::Struct(fields)) => {
            &mut fields.iter_mut().find(|(n, _)| n == name).expect("field").1
        }
        (Step::Index(i), Value::List(items)) => &mut items[*i],
        _ => panic!("path"),
    };
    at_mut(child, rest)
}

/// The canonical text with a comment line before some lines, optionally CRLF.
fn decorate(value: &Value, marks: &[bool], crlf: bool) -> String {
    let canonical = to_text(&document(value)).unwrap();
    let mut out = String::new();
    for (i, line) in canonical.lines().enumerate() {
        if i > 0 && marks.get(i).copied().unwrap_or(false) {
            out.push_str("// note\n");
        }
        out.push_str(line);
        if i > 0 && marks.get(i + 1).copied().unwrap_or(false) && line.ends_with(',') {
            out.push_str(" // tail");
        }
        out.push('\n');
    }
    if crlf {
        out = out.replace('\n', "\r\n");
    }
    out
}

fn is_subsequence(small: &str, big: &str) -> bool {
    let mut rest = small.bytes().peekable();
    for b in big.bytes() {
        if rest.peek() == Some(&b) {
            rest.next();
        }
    }
    rest.peek().is_none()
}

fn same(text: &str, model: &Value) {
    let read = parse("p.atl", text, &Limits::default()).expect("the edit parses");
    assert_eq!(
        to_text(&read).unwrap(),
        to_text(&document(model)).unwrap(),
        "{text}"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn edit_equals_model_edit_and_leaves_the_rest_byte_identical(
        base in root(),
        marks in prop::collection::vec(any::<bool>(), 64),
        crlf in any::<bool>(),
        pick in any::<usize>(),
        kind in 0_u8..5,
        new in value(),
    ) {
        let text = decorate(&base, &marks, crlf);
        let mut all = Vec::new();
        paths(&base, &mut Vec::new(), &mut all);
        let (path, here) = &all[pick % all.len()];
        let ed = Editor::new("p.atl");
        let mut model = base.clone();
        let out = match (kind, here) {
            (0, _) => {
                *at_mut(&mut model, path) = new.clone();
                ed.set(&text, path, &new)
            }
            (1, Value::Struct(_)) => {
                let Value::Struct(fields) = at_mut(&mut model, path) else { unreachable!() };
                fields.push(("zz".into(), new.clone()));
                ed.insert_field(&text, path, "zz", &new)
            }
            (2, Value::List(items)) => {
                let index = pick % (items.len() + 1);
                let Value::List(list) = at_mut(&mut model, path) else { unreachable!() };
                list.insert(index, new.clone());
                ed.insert_element(&text, path, &Position::Index(index), &new)
            }
            (3, _) if matches!(path.last(), Some(Step::Field(_))) => {
                let (Some(Step::Field(name)), parent) = (path.last(), &path[..path.len() - 1]) else { unreachable!() };
                let Value::Struct(fields) = at_mut(&mut model, parent) else { unreachable!() };
                fields.retain(|(n, _)| n != name);
                ed.remove_field(&text, path)
            }
            (4, _) if matches!(path.last(), Some(Step::Index(_))) => {
                let (Some(Step::Index(i)), parent) = (path.last(), &path[..path.len() - 1]) else { unreachable!() };
                let Value::List(list) = at_mut(&mut model, parent) else { unreachable!() };
                list.remove(*i);
                ed.remove_element(&text, path)
            }
            _ => return Ok(()),
        };
        let out = out.expect("a valid edit applies");
        same(&out, &model);
        if crlf {
            prop_assert!(!out.replace("\r\n", "").contains('\n'));
        }
        match kind {
            1 | 2 => prop_assert!(is_subsequence(&text, &out), "old bytes lost"),
            3 | 4 => prop_assert!(is_subsequence(&out, &text), "new bytes appeared"),
            _ => {
                if !matches!(here, Value::List(_) | Value::Struct(_))
                    && !matches!(new, Value::List(_) | Value::Struct(_))
                {
                    let canonical = to_text(&document(here)).unwrap();
                    let old_token = canonical.lines().nth(1).unwrap_or("").len();
                    let (o, n) = (text.as_bytes(), out.as_bytes());
                    let prefix = o.iter().zip(n).take_while(|(a, b)| a == b).count();
                    let suffix = o[prefix..].iter().rev().zip(n[prefix..].iter().rev())
                        .take_while(|(a, b)| a == b).count();
                    prop_assert!(o.len() - prefix - suffix <= old_token, "changed too much");
                    prop_assert_eq!(text.matches("// ").count(), out.matches("// ").count());
                }
            }
        }
    }

    #[test]
    fn setting_the_value_it_has_returns_the_identical_text(
        base in root(),
        marks in prop::collection::vec(any::<bool>(), 64),
        pick in any::<usize>(),
    ) {
        let text = decorate(&base, &marks, false);
        let mut all = Vec::new();
        paths(&base, &mut Vec::new(), &mut all);
        let (path, here) = &all[pick % all.len()];
        let out = Editor::new("p.atl").set(&text, path, here).unwrap();
        prop_assert_eq!(out, text);
    }
}
