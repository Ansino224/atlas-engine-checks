//! The console line (CN-1): classification in the order of the design, argument mapping onto a
//! schema, round trips of every registered example, and untrusted text that never panics.

use std::collections::BTreeMap;

use atlas_core::fuzz::mutations;
use atlas_core::AtlasError;
use atlas_reflect::Value;
use proptest::prelude::*;

use crate::line::{args_for, classify, parse, Atom, Builtin, Class, Statement, Word};
use crate::test_support::{registry, Doc};
use crate::{CommandSpec, Done, Field, Registry, Schema, Tier};

const KEYS: [&str; 3] = ["render.vsync", "editor.font_size", "clear"];

fn code(e: &AtlasError) -> String {
    e.code().to_string()
}

fn one(text: &str) -> Statement {
    let line = parse(text);
    assert_eq!(line.statements.len(), 1, "{text}");
    line.statements[0].clone()
}

/// Every spec of the shared fake registry plus specs over every kind of schema.
fn rich() -> Registry<Doc> {
    let mut r = registry();
    let s = |v: &str| Value::Str(v.into());
    let specs = [
        CommandSpec::new(
            "scene.entity.make",
            "Make an entity",
            Tier::Edit,
            Schema::Object(vec![
                Field::required("name", Schema::Str),
                Field::optional("size", Schema::Float),
                Field::optional("count", Schema::Int),
                Field::optional("visible", Schema::Bool),
                Field::optional("tags", Schema::List(Box::new(Schema::Str))),
            ]),
            Schema::Any,
            Value::Struct(vec![
                ("name".into(), s("Box crate")),
                ("size".into(), Value::Float(2.5)),
                ("tags".into(), Value::List(vec![s("a"), s("b c")])),
            ]),
        ),
        CommandSpec::new(
            "scene.move",
            "Move an entity",
            Tier::Edit,
            Schema::Object(vec![
                Field::required("target", Schema::Str),
                Field::required("to", Schema::List(Box::new(Schema::Float))),
            ]),
            Schema::Any,
            Value::Struct(vec![
                (
                    "to".into(),
                    Value::List(vec![Value::Float(1.0), Value::Int(-2), Value::Float(0.5)]),
                ),
                ("target".into(), s("ent_e1")),
            ]),
        ),
        CommandSpec::new(
            "data.put",
            "Store anything",
            Tier::Edit,
            Schema::Object(vec![Field::required("value", Schema::Any)]),
            Schema::Any,
            Value::Struct(vec![(
                "value".into(),
                Value::Struct(vec![
                    ("a".into(), Value::List(vec![Value::Int(1), s("x")])),
                    ("b c".into(), Value::Null),
                    ("d".into(), Value::Float(1e-300)),
                ]),
            )]),
        ),
        CommandSpec::new(
            "data.nested",
            "Nested object",
            Tier::Edit,
            Schema::Object(vec![Field::required(
                "inner",
                Schema::Object(vec![
                    Field::required("x", Schema::Int),
                    Field::optional("label", Schema::Str),
                ]),
            )]),
            Schema::Any,
            Value::Struct(vec![(
                "inner".into(),
                Value::Struct(vec![
                    ("x".into(), Value::Int(i64::MIN)),
                    ("label".into(), s("q\"uote\\ \n\ttab; [x]")),
                ]),
            )]),
        ),
        CommandSpec::new(
            "echo.text",
            "Echo one text",
            Tier::Read,
            Schema::Str,
            Schema::Str,
            s("hi there"),
        ),
        CommandSpec::new(
            "flag.set",
            "Set a flag",
            Tier::Edit,
            Schema::Object(vec![
                Field::required("on", Schema::Bool),
                Field::optional("note", Schema::Str),
            ]),
            Schema::Any,
            Value::Struct(vec![
                ("on".into(), Value::Bool(false)),
                ("note".into(), Value::Null),
            ]),
        ),
    ];
    for spec in specs {
        r.register(spec, |_, _| Ok(Done::new(Value::Null))).unwrap();
    }
    r
}

fn ids(r: &Registry<Doc>) -> Vec<String> {
    r.specs().map(|s| s.id.clone()).collect()
}

/// Writes a value the way a person types it.
fn render(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Int(n) => n.to_string(),
        Value::UInt(n) => n.to_string(),
        Value::Float(x) => format!("{x:?}"),
        Value::Str(text) => quote(text),
        Value::List(items) => {
            let inner: Vec<String> = items.iter().map(render).collect();
            format!("[{}]", inner.join(", "))
        }
        Value::Struct(fields) => {
            let inner: Vec<String> = fields
                .iter()
                .map(|(k, v)| format!("{}: {}", key(k), render(v)))
                .collect();
            format!("{{{}}}", inner.join(", "))
        }
    }
}

fn key(name: &str) -> String {
    let bare = name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if bare {
        name.to_owned()
    } else {
        quote(name)
    }
}

fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// Field order and integer width do not matter to a schema; compare without them.
fn norm(value: &Value) -> Value {
    match value {
        Value::UInt(n) => i64::try_from(*n).map_or(Value::UInt(*n), Value::Int),
        Value::List(items) => Value::List(items.iter().map(norm).collect()),
        Value::Struct(fields) => {
            let mut sorted: Vec<(String, Value)> =
                fields.iter().map(|(k, v)| (k.clone(), norm(v))).collect();
            sorted.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Struct(sorted)
        }
        other => other.clone(),
    }
}

/// Runs a whole command line through parse, classify and the mapping.
fn run_line(r: &Registry<Doc>, text: &str) -> Result<Value, AtlasError> {
    let statement = one(text);
    match classify(&statement, &ids(r), &KEYS)? {
        Class::Command(id, words) => match r.spec(&id) {
            Some(spec) => args_for(spec, &words),
            None => panic!("classified an unknown id {id}"),
        },
        other => panic!("not a command: {other:?}"),
    }
}

fn words(text: &str) -> Vec<Word> {
    one(&format!("x.y {text}")).words().unwrap()
}

#[test]
fn builtins_win_over_commands() {
    let r = rich();
    let help = classify(&one("help doc.add"), &ids(&r), &KEYS).unwrap();
    match help {
        Class::Builtin(Builtin::Help, w) => assert_eq!(w, words("doc.add")),
        other => panic!("{other:?}"),
    }
    // `clear` is also a settings key here: the built-in comes first.
    let clear = classify(&one("clear"), &ids(&r), &KEYS).unwrap();
    assert_eq!(clear, Class::Builtin(Builtin::Clear, vec![]));
    let set = classify(&one("set render.vsync false"), &ids(&r), &KEYS).unwrap();
    assert!(matches!(set, Class::Builtin(Builtin::Set, ref w) if w.len() == 2));
    for (text, builtin) in [
        ("get render.vsync", Builtin::Get),
        ("reset render.vsync", Builtin::Reset),
        ("explain render.vsync", Builtin::Explain),
        ("list", Builtin::List),
        ("list render", Builtin::List),
        ("history", Builtin::History),
        ("help", Builtin::Help),
    ] {
        let class = classify(&one(text), &ids(&r), &KEYS).unwrap();
        assert!(
            matches!(class, Class::Builtin(b, _) if b == builtin),
            "{text}"
        );
    }
    // A built-in checks how many words it takes.
    for text in [
        "get",
        "set render.vsync",
        "history now",
        "clear all",
        "help a b",
    ] {
        let e = classify(&one(text), &ids(&r), &KEYS).unwrap_err();
        assert_eq!(code(&e), "ATL-CMD-0016", "{text}");
    }
}

#[test]
fn a_command_id_runs_as_a_command() {
    let r = rich();
    let class = classify(&one("doc.add name=hello"), &ids(&r), &KEYS).unwrap();
    assert_eq!(
        class,
        Class::Command("doc.add".into(), words("name=hello")),
        "the words after the id are the arguments"
    );
    let bare = classify(&one("doc.count"), &ids(&r), &KEYS).unwrap();
    assert_eq!(bare, Class::Command("doc.count".into(), vec![]));
}

#[test]
fn a_lone_settings_key_reads_it() {
    let r = rich();
    let class = classify(&one("  render.vsync  "), &ids(&r), &KEYS).unwrap();
    assert_eq!(class, Class::Setting("render.vsync".into()));
    // A key with words after it is not a command: the error says so instead of a snippet.
    let e = classify(&one("render.vsync true"), &ids(&r), &KEYS).unwrap_err();
    assert_eq!(code(&e), "ATL-CMD-0016");
}

#[test]
fn capitalised_text_is_a_snippet() {
    let r = rich();
    for text in [
        "Mover.count = 3",
        "Mover.count",
        "print(\"a; b\")",
        "x = {1, 2}",
        "doc",
        "doc.add(1)",
    ] {
        let class = classify(&one(text), &ids(&r), &KEYS).unwrap();
        assert_eq!(class, Class::Snippet(text.into()), "{text}");
    }
}

#[test]
fn an_unknown_dotted_id_is_an_error_with_the_closest() {
    let r = rich();
    let e = classify(&one("doc.ad name=x"), &ids(&r), &KEYS).unwrap_err();
    assert_eq!(code(&e), "ATL-CMD-0015");
    let d = e.to_diagnostic();
    assert!(d.message.contains("doc.ad"), "{}", d.message);
    let fix = d.fixes.first().expect("a fix with the closest id");
    assert_eq!(fix.edits[0].replacement, "doc.add");
    assert_eq!((fix.edits[0].span.start, fix.edits[0].span.end), (0, 6));
    // Nothing close: no fix rather than a wild guess.
    let far = classify(&one("zz.qqqqqqqqqq"), &ids(&r), &KEYS).unwrap_err();
    assert_eq!(code(&far), "ATL-CMD-0015");
    assert!(far.to_diagnostic().fixes.is_empty());
    // The span is where the word is in the whole line, also after a `;`.
    let line = parse("doc.count; scene.mve");
    let e = classify(&line.statements[1], &ids(&r), &KEYS).unwrap_err();
    let d = e.to_diagnostic();
    assert_eq!(d.fixes[0].edits[0].replacement, "scene.move");
    assert_eq!(d.fixes[0].edits[0].span.start, 11);
}

#[test]
fn positional_words_fill_fields_in_order() {
    let r = rich();
    let v = run_line(&r, "scene.entity.make Crate 1.5 4 true").unwrap();
    assert_eq!(
        v,
        Value::Struct(vec![
            ("name".into(), Value::Str("Crate".into())),
            ("size".into(), Value::Float(1.5)),
            ("count".into(), Value::Int(4)),
            ("visible".into(), Value::Bool(true)),
        ])
    );
    // A named word takes its field out of the positional order.
    let v = run_line(&r, "scene.entity.make size=2 Crate 7").unwrap();
    assert_eq!(
        norm(&v),
        norm(&Value::Struct(vec![
            ("name".into(), Value::Str("Crate".into())),
            ("size".into(), Value::Int(2)),
            ("count".into(), Value::Int(7)),
        ]))
    );
    let e = run_line(&r, "scene.entity.make a 1 2 true [x] extra").unwrap_err();
    assert_eq!(code(&e), "ATL-CMD-0016");
    assert!(e.to_string().contains("extra"), "{e}");
    let e = run_line(&r, "scene.entity.make size=1").unwrap_err();
    assert!(e.to_string().contains("`name`"), "{e}");
}

#[test]
fn key_value_names_a_field() {
    let r = rich();
    let v = run_line(
        &r,
        r#"scene.entity.make tags=["a b", c] name="x y" visible=false"#,
    )
    .unwrap();
    assert_eq!(
        v,
        Value::Struct(vec![
            ("name".into(), Value::Str("x y".into())),
            ("visible".into(), Value::Bool(false)),
            (
                "tags".into(),
                Value::List(vec![Value::Str("a b".into()), Value::Str("c".into())])
            ),
        ])
    );
    for bad in [
        "scene.entity.make name=a name=b",
        "scene.entity.make name=a colour=red",
    ] {
        let e = run_line(&r, bad).unwrap_err();
        assert_eq!(code(&e), "ATL-CMD-0016", "{bad}");
    }
    // A whole object in the text format is the arguments as they are.
    let v = run_line(&r, r#"scene.move {target: "ent_a", to: [1, 2.5, -3]}"#).unwrap();
    assert_eq!(
        norm(&v),
        norm(&Value::Struct(vec![
            ("target".into(), Value::Str("ent_a".into())),
            (
                "to".into(),
                Value::List(vec![Value::Int(1), Value::Float(2.5), Value::Int(-3)])
            ),
        ]))
    );
    // `null` leaves an optional field empty; quoted it is text.
    let v = run_line(&r, "flag.set on=true note=null").unwrap();
    assert_eq!(v.field("note"), Some(&Value::Null));
    let v = run_line(&r, "flag.set on=true note=\"null\"").unwrap();
    assert_eq!(v.field("note"), Some(&Value::Str("null".into())));
}

#[test]
fn a_wrong_word_names_its_field_and_type() {
    let r = rich();
    for (text, field, expected) in [
        ("scene.entity.make a size=big", "size", "a number"),
        ("scene.entity.make a count=1.5", "count", "an integer"),
        ("scene.entity.make a count=\"3\"", "count", "an integer"),
        (
            "scene.entity.make a visible=yes",
            "visible",
            "true or false",
        ),
        ("scene.entity.make a tags=x", "tags", "a list"),
        ("scene.move ent_a [1, x]", "to[1]", "a number"),
        ("scene.entity.make a size=inf", "size", "a number"),
        ("scene.entity.make a size=1e999", "size", "a number"),
        ("data.nested {x: 1}", "x", "no such field"),
        ("data.nested inner=5", "inner", "an object"),
        (
            "data.nested {inner: {x: 1, y: 2}}",
            "inner.y",
            "no such field",
        ),
        ("scene.entity.make null", "name", "text"),
    ] {
        let e = run_line(&r, text).unwrap_err();
        assert_eq!(code(&e), "ATL-CMD-0016", "{text}");
        let message = e.to_string();
        assert!(message.contains(&format!("`{field}`")), "{text}: {message}");
        assert!(message.contains(expected), "{text}: {message}");
    }
}

#[test]
fn every_spec_example_round_trips_as_a_line() {
    let r = rich();
    let mut checked = 0;
    for spec in r.specs() {
        let mut forms = vec![];
        match (&spec.args, &spec.example) {
            (Schema::Object(fields), Value::Struct(given)) => {
                let named: Vec<String> = given
                    .iter()
                    .map(|(k, v)| format!("{k}={}", render(v)))
                    .collect();
                forms.push(format!("{} {}", spec.id, named.join(" ")));
                forms.push(format!("{} {}", spec.id, render(&spec.example)));
                // Positional when the example gives the first fields in declared order.
                let prefix = fields
                    .iter()
                    .take(given.len())
                    .all(|f| given.iter().any(|(k, _)| *k == f.name));
                // A lone object word is the whole arguments, so it cannot stand for the first field.
                let lone_object = given.len() == 1 && matches!(given[0].1, Value::Struct(_));
                if prefix && !given.is_empty() && !lone_object {
                    let words: Vec<String> = fields
                        .iter()
                        .take(given.len())
                        .filter_map(|f| given.iter().find(|(k, _)| *k == f.name))
                        .map(|(_, v)| render(v))
                        .collect();
                    forms.push(format!("{} {}", spec.id, words.join(" ")));
                }
            }
            (_, example) => forms.push(format!("{} {}", spec.id, render(example))),
        }
        for line in forms {
            let value = run_line(&r, line.trim_end()).unwrap_or_else(|e| panic!("{line}: {e}"));
            assert_eq!(norm(&value), norm(&spec.example), "{line}");
            spec.args.validate(&value).unwrap();
            checked += 1;
        }
    }
    assert!(checked >= 20, "{checked}");
}

#[test]
fn semicolons_split_statements_outside_quotes_and_brackets() {
    let line = parse(r#" doc.add name="a;b" ; ; f(x; y) ;Mover.count {a; b}"#);
    let texts: Vec<&str> = line.statements.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(
        texts,
        ["doc.add name=\"a;b\"", "f(x; y)", "Mover.count {a; b}"]
    );
    let starts: Vec<usize> = line.statements.iter().map(|s| s.start).collect();
    assert_eq!(starts, [1, 24, 33]);
    assert_eq!(line.statements[0].first_word(), "doc.add");
    assert!(parse("   ").statements.is_empty());
    assert!(parse("").statements.is_empty());
}

#[test]
fn quotes_escapes_and_groups_are_read_as_written() {
    assert_eq!(
        words(r#"'it''s' "a\"b\\c\n" x=[] y={} 'q"'"#),
        vec![
            Word {
                name: None,
                value: Atom::Text {
                    text: "its".into(),
                    quoted: true
                }
            },
            Word {
                name: None,
                value: Atom::Text {
                    text: "a\"b\\c\n".into(),
                    quoted: true
                }
            },
            Word {
                name: Some("x".into()),
                value: Atom::List(vec![])
            },
            Word {
                name: Some("y".into()),
                value: Atom::Object(vec![])
            },
            Word {
                name: None,
                value: Atom::Text {
                    text: "q\"".into(),
                    quoted: true
                }
            },
        ]
    );
    // `a.b=1` is not a field name (dotted), so it stays one text word.
    assert_eq!(
        words("a.b=1"),
        vec![Word {
            name: None,
            value: Atom::Text {
                text: "a.b=1".into(),
                quoted: false
            }
        }]
    );
    for (bad, at) in [
        ("x.y \"open", 4),
        ("x.y [1, 2", 4),
        ("x.y {a 1}", 7),
        ("x.y \"\\q\"", 5),
        ("x.y [1]x", 7),
        ("x.y [1,, 2]", 7),
    ] {
        let e = one(bad).words().unwrap_err();
        assert_eq!(code(&e), "ATL-CMD-0017", "{bad}");
        assert!(e.to_string().contains(&format!("byte {at}")), "{bad}: {e}");
    }
}

#[test]
fn nesting_is_bounded() {
    let deep = format!("x.y {}{}", "[".repeat(5_000), "]".repeat(5_000));
    let e = one(&deep).words().unwrap_err();
    assert_eq!(code(&e), "ATL-CMD-0017");
    let fine = format!("x.y {}{}", "[".repeat(8), "]".repeat(8));
    assert!(one(&fine).words().is_ok());
    // Exactly the limit is read; one more is refused.
    let nest = |n: usize| format!("x.y {}{}", "[".repeat(n), "]".repeat(n));
    assert!(one(&nest(crate::MAX_DEPTH)).words().is_ok());
    assert!(one(&nest(crate::MAX_DEPTH + 1)).words().is_err());
}

#[test]
fn boundaries_of_the_reader_and_the_errors() {
    let r = rich();
    // Items need a comma between them; a wrong closing bracket is not a separator.
    for bad in ["x.y [1 2]", "x.y [1}", "x.y {a: 1]"] {
        let e = one(bad).words().unwrap_err();
        assert_eq!(code(&e), "ATL-CMD-0017", "{bad}");
    }
    assert_eq!(
        words(r#""\r""#),
        vec![Word {
            name: None,
            value: Atom::Text {
                text: "\r".into(),
                quoted: true
            }
        }]
    );
    // A field name has underscores and digits, but does not start with a digit.
    let named: Vec<Option<String>> = words("a_b=1 x2=3 2x=4")
        .into_iter()
        .map(|w| w.name)
        .collect();
    assert_eq!(named, [Some("a_b".into()), Some("x2".into()), None]);
    // A number may start with a point.
    let v = run_line(&r, "scene.entity.make a size=.5").unwrap();
    assert_eq!(v.field("size"), Some(&Value::Float(0.5)));
    // A long word is cut in the message; a short one is not.
    let long = "z".repeat(60);
    let e = run_line(&r, &format!("scene.entity.make a size={long}")).unwrap_err();
    assert!(e.to_string().contains("..."), "{e}");
    let e = run_line(&r, "scene.entity.make a size=big").unwrap_err();
    assert!(!e.to_string().contains("..."), "{e}");
    // The extra word is named by its place.
    let e = run_line(&r, "scene.entity.make a 1 2 true [x] extra").unwrap_err();
    assert!(e.to_string().contains("`word 6`"), "{e}");
    // Digits and underscores are part of the command-id form.
    for typo in ["scene.entity_mak", "scene.mov2"] {
        let e = classify(&one(typo), &ids(&r), &KEYS).unwrap_err();
        assert_eq!(code(&e), "ATL-CMD-0015", "{typo}");
    }
    // The closest id may be up to a third of the word away.
    let e = classify(&one("scenx.mov"), &ids(&r), &KEYS).unwrap_err();
    let fixes = e.to_diagnostic().fixes;
    assert_eq!(fixes[0].edits[0].replacement, "scene.move");
}

#[test]
fn edit_distance_counts_each_change() {
    use crate::line::distance;
    for (a, b, d) in [
        ("kitten", "sitting", 3),
        ("", "abc", 3),
        ("abc", "", 3),
        ("abc", "abc", 0),
        ("ab", "ba", 2),
        ("a", "b", 1),
        ("abcd", "abd", 1),
        ("abd", "abcd", 1),
    ] {
        assert_eq!(distance(a, b), d, "{a} {b}");
    }
}

fn value_strategy() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::Int),
        any::<f64>()
            .prop_filter("finite", |x| x.is_finite())
            .prop_map(Value::Float),
        any::<String>().prop_map(Value::Str),
    ];
    leaf.prop_recursive(4, 32, 6, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::List),
            prop::collection::btree_map(any::<String>(), inner, 0..6)
                .prop_map(|m: BTreeMap<String, Value>| Value::Struct(m.into_iter().collect())),
        ]
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Law: any value written as a line maps back to itself under an `Any` field.
    #[test]
    fn any_value_round_trips_through_a_line(value in value_strategy()) {
        let r = rich();
        let line = format!("data.put value={}", render(&value));
        let back = run_line(&r, &line).map_err(|e| TestCaseError::fail(format!("{line}: {e}")))?;
        prop_assert_eq!(norm(&back), norm(&Value::Struct(vec![("value".into(), value)])));
    }

    /// Untrusted text: every step either answers or refuses with a code, never panics.
    #[test]
    fn random_lines_never_panic(text in any::<String>()) {
        exercise(&rich(), &text);
    }
}

fn exercise(r: &Registry<Doc>, text: &str) {
    let ids = ids(r);
    for statement in parse(text).statements {
        assert!(text.get(statement.start..).is_some());
        if let Ok(Class::Command(id, words)) = classify(&statement, &ids, &KEYS) {
            if let Some(spec) = r.spec(&id) {
                if let Ok(value) = args_for(spec, &words) {
                    spec.args.validate(&value).unwrap();
                }
            }
        }
        for spec in r.specs() {
            if let Ok(words) = statement.words() {
                if let Ok(value) = args_for(spec, &words) {
                    assert!(spec.args.validate(&value).is_ok(), "{text}");
                }
            }
        }
    }
}

#[test]
fn line_parser_never_panics() {
    let r = rich();
    let seeds: [&[u8]; 4] = [
        br#"scene.entity.make "Box crate" 2.5 tags=["a", "b c"]; help doc.add"#,
        br#"data.put value={a: [1, "x"], "b c": null, d: 1e-300}"#,
        br#"scene.move {target: "ent_a", to: [1, 2.5, -3]} ; Mover.count = 3"#,
        b"data.nested {inner: {x: -9223372036854775808, label: \"q\\\"\"}}",
    ];
    for seed in seeds {
        for damaged in mutations(seed, 3_000) {
            exercise(&r, &String::from_utf8_lossy(&damaged));
        }
    }
}
