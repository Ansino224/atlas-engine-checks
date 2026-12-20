//! Laws of the batch edit and of the element move, on random documents with hand layouts
//! (inline and multi-line lists, comments above and after items, both line endings).

use std::fmt::Write as _;

use atlas_reflect::Value;

use crate::{parse, Editor, ElementEdit, Limits, Position, Step};

/// A small own generator (xorshift64*): no dependency, same sequence for the same seed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % (n.max(1) as u64)).unwrap_or(0)
    }
}

fn random_value(rng: &mut Rng, depth: usize) -> Value {
    match rng.below(if depth == 0 { 3 } else { 6 }) {
        0 => Value::UInt(rng.below(1000) as u64),
        1 => Value::Str(format!("s{}", rng.below(100))),
        2 => Value::Bool(rng.below(2) == 0),
        3 | 4 => Value::List(
            (0..rng.below(4))
                .map(|_| random_value(rng, depth - 1))
                .collect(),
        ),
        _ => Value::Struct(
            (0..rng.below(4))
                .map(|i| (format!("f{i}"), random_value(rng, depth - 1)))
                .collect(),
        ),
    }
}

/// Writes `value` with a random layout.
fn layout(value: &Value, rng: &mut Rng, indent: usize, inline: bool, eol: &str, out: &mut String) {
    let (open, close, items): (char, char, Vec<(Option<&str>, &Value)>) = match value {
        Value::List(items) => ('[', ']', items.iter().map(|v| (None, v)).collect()),
        Value::Struct(fields) => (
            '{',
            '}',
            fields.iter().map(|(n, v)| (Some(n.as_str()), v)).collect(),
        ),
        Value::Str(s) => {
            let _ = write!(out, "\"{s}\"");
            return;
        }
        Value::Bool(b) => return out.push_str(&b.to_string()),
        Value::UInt(n) => return out.push_str(&n.to_string()),
        other => panic!("not generated: {other:?}"),
    };
    out.push(open);
    let name = |out: &mut String, n: Option<&str>| {
        if let Some(n) = n {
            let _ = write!(out, "{n}: ");
        }
    };
    if inline || rng.below(3) == 0 {
        let pad = if rng.below(2) == 0 { " " } else { "" };
        out.push_str(pad);
        for (k, (n, item)) in items.iter().enumerate() {
            name(out, *n);
            layout(item, rng, indent, true, eol, out);
            if k + 1 < items.len() {
                out.push_str(", ");
            } else if rng.below(3) == 0 {
                out.push(',');
            }
        }
        if !items.is_empty() || pad.is_empty() {
            out.push_str(pad);
        }
        out.push(close);
        return;
    }
    out.push_str(eol);
    let inner = " ".repeat(indent + 2);
    for (k, (n, item)) in items.iter().enumerate() {
        for c in 0..rng.below(3).saturating_sub(1) {
            let _ = write!(out, "{inner}// above {k} {c}{eol}");
        }
        out.push_str(&inner);
        name(out, *n);
        layout(item, rng, indent + 2, false, eol, out);
        if k + 1 < items.len() || rng.below(3) != 0 {
            out.push(',');
        }
        if rng.below(4) == 0 {
            let _ = write!(out, " // after {k}");
        }
        out.push_str(eol);
    }
    if rng.below(5) == 0 {
        let _ = write!(out, "{inner}// before the end{eol}");
    }
    let _ = write!(out, "{}{close}", " ".repeat(indent));
}

fn document(rng: &mut Rng) -> String {
    let eol = if rng.below(4) == 0 { "\r\n" } else { "\n" };
    let fields = (0..=rng.below(4))
        .map(|i| (format!("f{i}"), random_value(rng, 3)))
        .collect();
    let mut out = format!("//! atlas config 1{eol}");
    layout(&Value::Struct(fields), rng, 0, false, eol, &mut out);
    out.push_str(eol);
    out
}

/// The path of every list of the value.
fn lists(v: &Value, here: &mut Vec<Step>, out: &mut Vec<(Vec<Step>, usize)>) {
    match v {
        Value::Struct(fields) => {
            for (name, child) in fields {
                here.push(Step::Field(name.clone()));
                lists(child, here, out);
                here.pop();
            }
        }
        Value::List(items) => {
            out.push((here.clone(), items.len()));
            for (i, child) in items.iter().enumerate() {
                here.push(Step::Index(i));
                lists(child, here, out);
                here.pop();
            }
        }
        _ => {}
    }
}

fn model_mut<'a>(v: &'a mut Value, path: &[Step]) -> &'a mut Vec<Value> {
    let mut at = v;
    for step in path {
        at = match (step, at) {
            (Step::Field(name), Value::Struct(fields)) => {
                &mut fields.iter_mut().find(|f| &f.0 == name).unwrap().1
            }
            (Step::Index(i), Value::List(items)) => &mut items[*i],
            other => panic!("{other:?}"),
        };
    }
    match at {
        Value::List(items) => items,
        other => panic!("{other:?}"),
    }
}

fn one(editor: &Editor<'_>, text: &str, edit: &ElementEdit) -> atlas_core::Result<String> {
    match edit {
        ElementEdit::Insert { list, index, value } => {
            editor.insert_element(text, list, &Position::Index(*index), value)
        }
        ElementEdit::Remove { list, index } => {
            let mut path = list.clone();
            path.push(Step::Index(*index));
            editor.remove_element(text, &path)
        }
    }
}

/// Random edits, each valid for the document as the ones before it left it; with `spoil`, one
/// of them is made invalid.
fn edits(text: &str, rng: &mut Rng, spoil: bool) -> Vec<ElementEdit> {
    let mut model = parse("t.atl", text, &Limits::default()).unwrap().value;
    let count = 1 + rng.below(10);
    let bad = if spoil { rng.below(count) } else { usize::MAX };
    let mut out = Vec::new();
    for k in 0..count {
        let mut all = Vec::new();
        lists(&model, &mut Vec::new(), &mut all);
        if all.is_empty() {
            if spoil {
                out.push(ElementEdit::Remove {
                    list: vec![Step::Field("missing".into())],
                    index: 0,
                });
            }
            break;
        }
        // Most edits go to one list, so neighbours are touched often.
        let pick = if rng.below(3) == 0 {
            rng.below(all.len())
        } else {
            0
        };
        let (list, len) = all.swap_remove(pick);
        if k == bad {
            out.push(match rng.below(3) {
                0 => ElementEdit::Remove { list, index: len },
                1 => ElementEdit::Insert {
                    list,
                    index: len + 1,
                    value: Value::Bool(true),
                },
                _ => ElementEdit::Remove {
                    list: vec![Step::Field("missing".into())],
                    index: 0,
                },
            });
            break;
        }
        if len > 0 && rng.below(5) < 2 {
            let index = rng.below(len);
            model_mut(&mut model, &list).remove(index);
            out.push(ElementEdit::Remove { list, index });
        } else {
            let index = if rng.below(3) == 0 {
                len
            } else {
                rng.below(len + 1)
            };
            let value = random_value(rng, 2);
            model_mut(&mut model, &list).insert(index, value.clone());
            out.push(ElementEdit::Insert { list, index, value });
        }
    }
    out
}

fn show<T: std::fmt::Debug>(r: &atlas_core::Result<T>) -> String {
    match r {
        Ok(v) => format!("{v:?}"),
        Err(e) => format!("error {e}"),
    }
}

#[test]
fn a_batch_gives_the_bytes_of_the_same_edits_applied_one_at_a_time() {
    let editor = Editor::new("t.atl");
    let (mut inserts, mut removes) = (0, 0);
    for seed in 1..=4000_u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let text = document(&mut rng);
        let list = edits(&text, &mut rng, false);
        let mut expected = Ok(text.clone());
        for edit in &list {
            expected = expected.and_then(|t| one(&editor, &t, edit));
            match edit {
                ElementEdit::Insert { .. } => inserts += 1,
                ElementEdit::Remove { .. } => removes += 1,
            }
        }
        let batch = editor.edit_elements(&text, &list);
        assert_eq!(
            show(&batch),
            show(&expected),
            "seed {seed}\n{text}\n{list:?}"
        );
        assert!(batch.is_ok(), "seed {seed}: valid edits are accepted");
    }
    assert!(inserts > 5000 && removes > 2000, "{inserts} {removes}");
}

#[test]
fn an_invalid_edit_refuses_the_whole_batch_with_the_error_of_the_single_edit() {
    let editor = Editor::new("t.atl");
    for seed in 1..=1500_u64 {
        let mut rng = Rng(seed.wrapping_mul(0xD1B5_4A32_D192_ED03) | 1);
        let text = document(&mut rng);
        let list = edits(&text, &mut rng, true);
        let mut expected = Ok(text.clone());
        for edit in &list {
            expected = expected.and_then(|t| one(&editor, &t, edit));
        }
        let batch = editor.edit_elements(&text, &list);
        let Err(error) = &batch else {
            panic!("seed {seed}: accepted\n{text}\n{list:?}");
        };
        assert_eq!(error.code().to_string(), "ATL-FORMAT-0012");
        assert_eq!(
            show(&batch),
            show(&expected),
            "seed {seed}\n{text}\n{list:?}"
        );
    }
}

#[test]
fn an_empty_batch_returns_the_text_and_bad_text_is_the_parser_error() {
    let editor = Editor::new("t.atl");
    let text = "//! atlas config 1\n{ a: [1, 2] }\n";
    assert_eq!(editor.edit_elements(text, &[]).unwrap(), text);
    let bad = editor.edit_elements("//! atlas config 1\n{ a: [1, 2 }\n", &[]);
    assert_ne!(bad.unwrap_err().code().to_string(), "ATL-FORMAT-0012");
}

#[test]
fn edits_address_the_document_the_earlier_edits_left() {
    let editor = Editor::new("t.atl");
    let text =
        "//! atlas config 1\n{\n  a: [\n    // one\n    1,\n    2, // two\n  ],\n  b: [],\n}\n";
    let list = |name: &str| vec![Step::Field(name.to_owned())];
    let out = editor
        .edit_elements(
            text,
            &[
                ElementEdit::Insert {
                    list: list("a"),
                    index: 2,
                    value: Value::UInt(3),
                },
                ElementEdit::Insert {
                    list: list("a"),
                    index: 3,
                    value: Value::UInt(4),
                },
                ElementEdit::Remove {
                    list: list("a"),
                    index: 0,
                },
                ElementEdit::Insert {
                    list: list("b"),
                    index: 0,
                    value: Value::UInt(9),
                },
                ElementEdit::Insert {
                    list: list("b"),
                    index: 0,
                    value: Value::UInt(8),
                },
                ElementEdit::Insert {
                    list: vec![Step::Field("a".into())],
                    index: 0,
                    value: Value::List(vec![]),
                },
                ElementEdit::Insert {
                    list: vec![Step::Field("a".into()), Step::Index(0)],
                    index: 0,
                    value: Value::UInt(7),
                },
            ],
        )
        .unwrap();
    assert_eq!(
        out,
        "//! atlas config 1\n{\n  a: [\n    [ 7 ],\n    2, // two\n    3,\n    4,\n  ],\n  b: [ 8, 9 ],\n}\n"
    );
}

fn comment_lines(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .lines()
        .filter_map(|l| l.find("//").map(|at| l[at..].trim_end().to_owned()))
        .collect();
    out.sort();
    out
}

#[test]
fn a_move_keeps_the_text_of_the_element_and_its_comments() {
    let editor = Editor::new("t.atl");
    let text = "//! atlas config 1\n{\n  a: [\n    // the first\n    { id: 1 }, // one\n    {\n      id: 2, // inside\n    },\n    { id: 3 }\n  ],\n}\n";
    let a = [Step::Field("a".into())];
    let out = editor.move_element(text, &a, 1, 0).unwrap();
    assert_eq!(
        out,
        "//! atlas config 1\n{\n  a: [\n    {\n      id: 2, // inside\n    },\n    // the first\n    { id: 1 }, // one\n    { id: 3 }\n  ],\n}\n"
    );
    let out = editor.move_element(text, &a, 0, 2).unwrap();
    assert_eq!(
        out,
        "//! atlas config 1\n{\n  a: [\n    {\n      id: 2, // inside\n    },\n    { id: 3 },\n    // the first\n    { id: 1 } // one\n  ],\n}\n"
    );
    let out = editor.move_element(text, &a, 2, 0).unwrap();
    assert_eq!(
        out,
        "//! atlas config 1\n{\n  a: [\n    { id: 3 },\n    // the first\n    { id: 1 }, // one\n    {\n      id: 2, // inside\n    }\n  ],\n}\n"
    );
    assert_eq!(editor.move_element(text, &a, 1, 1).unwrap(), text);
    let inline = "//! atlas config 1\n{ a: [1, [2, 3], 4] }\n";
    assert_eq!(
        editor.move_element(inline, &a, 1, 2).unwrap(),
        "//! atlas config 1\n{ a: [1, 4, [2, 3]] }\n"
    );
    for (from, to) in [(3, 0), (0, 3)] {
        let refused = editor.move_element(text, &a, from, to).unwrap_err();
        assert_eq!(refused.code().to_string(), "ATL-FORMAT-0012", "{from} {to}");
    }
    let not_a_list = editor.move_element(text, &[], 0, 0).unwrap_err();
    assert_eq!(not_a_list.code().to_string(), "ATL-FORMAT-0012");
}

#[test]
fn a_move_equals_the_move_of_the_model_and_loses_no_comment_of_a_list_on_lines() {
    let editor = Editor::new("t.atl");
    let mut moved = 0;
    for seed in 1..=6000_u64 {
        let mut rng = Rng(seed.wrapping_mul(0xA24B_AED4_963E_E407) | 1);
        let text = document(&mut rng);
        let mut model = parse("t.atl", &text, &Limits::default()).unwrap().value;
        let mut all = Vec::new();
        lists(&model, &mut Vec::new(), &mut all);
        all.retain(|(_, len)| *len > 0);
        if all.is_empty() {
            continue;
        }
        let (list, len) = all.swap_remove(rng.below(all.len()));
        let (from, to) = (rng.below(len), rng.below(len));
        let out = editor
            .move_element(&text, &list, from, to)
            .unwrap_or_else(|e| panic!("seed {seed}: {e}\n{text}\n{list:?} {from} {to}"));
        let items = model_mut(&mut model, &list);
        let item = items.remove(from);
        items.insert(to, item);
        let read = parse("t.atl", &out, &Limits::default()).unwrap().value;
        assert_eq!(
            read, model,
            "seed {seed}\n{text}\n{list:?} {from} {to}\n{out}"
        );
        // A list written on one line shares its lines; only there may a line comment go.
        let on_lines = !text.lines().any(|l| l.matches(['[', '{']).count() > 1);
        if on_lines {
            assert_eq!(
                comment_lines(&out),
                comment_lines(&text),
                "seed {seed}\n{text}\n{list:?} {from} {to}\n{out}"
            );
        }
        if from == to {
            assert_eq!(out, text);
        } else {
            moved += 1;
        }
    }
    assert!(moved > 1000, "{moved}");
}
