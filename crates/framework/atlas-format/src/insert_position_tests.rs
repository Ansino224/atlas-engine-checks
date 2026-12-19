//! Tests of the position of an inserted list element: `props[rock3]: before rock1 { .. }`,
//! `after <id>` and `at <index>`.

use atlas_core::fuzz::mutations;
use atlas_reflect::Value;
use proptest::prelude::*;

use crate::{
    apply_edit, layer_to_text, parse_layer, resolve, ComposeLimits, Edit, Limits, MemorySource, Op,
    Position,
};

fn s(name: &str, value: Value) -> (String, Value) {
    (name.to_owned(), value)
}

fn el(id: &str) -> Value {
    Value::Struct(vec![s("id", Value::Str(id.into()))])
}

fn list(ids: &[&str]) -> Vec<(String, Value)> {
    vec![s("xs", Value::List(ids.iter().map(|i| el(i)).collect()))]
}

fn edit_of(path: &str, op: Op) -> Edit {
    Edit {
        path: vec![path.to_owned()],
        op,
        span: atlas_core::Span::new("f.atl", 0, 0),
    }
}

fn insert(id: &str, at: Position) -> Edit {
    edit_of(&format!("xs[{id}]"), Op::Insert(at, el(id)))
}

fn ids(fields: &[(String, Value)]) -> Vec<String> {
    let Some(Value::List(items)) = fields.first().map(|f| &f.1) else {
        panic!("a list")
    };
    items
        .iter()
        .map(|i| match i.field("id") {
            Some(Value::Str(t)) => t.clone(),
            other => panic!("id {other:?}"),
        })
        .collect()
}

fn run(base: &[&str], edits: &[Edit]) -> atlas_core::Result<Vec<String>> {
    let mut fields = list(base);
    for e in edits {
        apply_edit(&mut fields, "f.atl", e)?;
    }
    Ok(ids(&fields))
}

fn before(a: &str) -> Position {
    Position::Before(a.into())
}

fn after(a: &str) -> Position {
    Position::After(a.into())
}

#[test]
fn before_after_and_index_place_the_new_element() {
    let base = ["a", "b", "c"];
    assert_eq!(
        run(&base, &[insert("n", before("a"))]).unwrap(),
        ["n", "a", "b", "c"]
    );
    assert_eq!(
        run(&base, &[insert("n", before("b"))]).unwrap(),
        ["a", "n", "b", "c"]
    );
    assert_eq!(
        run(&base, &[insert("n", before("c"))]).unwrap(),
        ["a", "b", "n", "c"]
    );
    assert_eq!(
        run(&base, &[insert("n", after("a"))]).unwrap(),
        ["a", "n", "b", "c"]
    );
    assert_eq!(
        run(&base, &[insert("n", after("c"))]).unwrap(),
        ["a", "b", "c", "n"]
    );
    assert_eq!(
        run(&base, &[insert("n", Position::Index(0))]).unwrap(),
        ["n", "a", "b", "c"]
    );
    assert_eq!(
        run(&base, &[insert("n", Position::Index(2))]).unwrap(),
        ["a", "b", "n", "c"]
    );
    assert_eq!(
        run(&base, &[insert("n", Position::Index(3))]).unwrap(),
        ["a", "b", "c", "n"],
        "an index equal to the length appends"
    );
}

#[test]
fn an_insert_into_a_missing_list_creates_it() {
    let mut fields = Vec::new();
    apply_edit(&mut fields, "f.atl", &insert("n", Position::Index(0))).unwrap();
    assert_eq!(ids(&fields), ["n"]);
}

#[test]
fn a_missing_anchor_or_a_bad_index_is_coded_and_names_it() {
    let missing = run(&["a"], &[insert("n", before("zz"))])
        .unwrap_err()
        .to_string();
    assert!(
        missing.contains("ATL-FORMAT-0012") && missing.contains("no element with id `zz`"),
        "{missing}"
    );
    let after_missing = run(&["a"], &[insert("n", after("zz"))])
        .unwrap_err()
        .to_string();
    assert!(
        after_missing.contains("no element with id `zz`"),
        "{after_missing}"
    );
    let far = run(&["a", "b"], &[insert("n", Position::Index(3))])
        .unwrap_err()
        .to_string();
    assert!(
        far.contains("ATL-FORMAT-0012") && far.contains("index 3") && far.contains("2 elements"),
        "{far}"
    );
    let empty = run(&[], &[insert("n", Position::Index(1))])
        .unwrap_err()
        .to_string();
    assert!(empty.contains("index 1"), "{empty}");
    let ambiguous = run(&["a", "a"], &[insert("n", before("a"))])
        .unwrap_err()
        .to_string();
    assert!(
        ambiguous.contains("two elements have id `a`"),
        "{ambiguous}"
    );
}

#[test]
fn an_element_that_exists_is_merged_and_does_not_move() {
    let mut fields = list(&["a", "b", "c"]);
    let edit = edit_of(
        "xs[b]",
        Op::Insert(
            Position::Index(0),
            Value::Struct(vec![s("hp", Value::UInt(3))]),
        ),
    );
    apply_edit(&mut fields, "f.atl", &edit).unwrap();
    assert_eq!(ids(&fields), ["a", "b", "c"]);
    let Value::List(items) = &fields[0].1 else {
        panic!()
    };
    assert_eq!(items[1].field("hp"), Some(&Value::UInt(3)));
    // The position is not checked when the element exists (today's behaviour is kept).
    let ok = run(&["a", "b"], &[insert("b", before("nowhere"))]).unwrap();
    assert_eq!(ok, ["a", "b"]);
}

#[test]
fn the_new_element_must_still_carry_its_id() {
    let mut fields = list(&["a"]);
    let wrong = edit_of("xs[n]", Op::Insert(before("a"), el("other")));
    let message = apply_edit(&mut fields, "f.atl", &wrong)
        .unwrap_err()
        .to_string();
    assert!(message.contains("`id: n`"), "{message}");
    assert_eq!(ids(&fields), ["a"], "nothing changed");
    let plain = edit_of("xs", Op::Insert(Position::Index(0), el("n")));
    let message = apply_edit(&mut fields, "f.atl", &plain)
        .unwrap_err()
        .to_string();
    assert!(
        message.contains("ATL-FORMAT-0012") && message.contains("list element"),
        "{message}"
    );
}

#[test]
fn later_inserts_before_one_anchor_sit_nearer_to_it() {
    let base = ["r"];
    let out = run(&base, &[insert("x", before("r")), insert("y", before("r"))]).unwrap();
    assert_eq!(out, ["x", "y", "r"]);
    let out = run(&base, &[insert("x", after("r")), insert("y", after("r"))]).unwrap();
    assert_eq!(out, ["r", "y", "x"]);
}

fn layer_text(body: &str) -> String {
    format!("//! atlas level 1\n{body}\n")
}

fn read(body: &str) -> atlas_core::Result<crate::Layer> {
    parse_layer("l.atl", &layer_text(body), &Limits::default())
}

#[test]
fn the_text_form_reads_and_the_writer_is_canonical() {
    let layer = read(
        "{ xs[a]: before b { id: \"a\" }, xs[c]: after b { id: \"c\" }, xs[d]: at 0 { id: \"d\" }, xs[e]: { id: \"e\" } }",
    )
    .unwrap();
    assert_eq!(layer.edits[0].op, Op::Insert(before("b"), el("a")));
    assert_eq!(layer.edits[1].op, Op::Insert(after("b"), el("c")));
    assert_eq!(layer.edits[2].op, Op::Insert(Position::Index(0), el("d")));
    assert_eq!(
        layer.edits[3].op,
        Op::Set(el("e")),
        "no position is the old form"
    );
    let written = layer_to_text(&layer).unwrap();
    assert!(written.contains("xs[a]: before b {"), "{written}");
    assert!(written.contains("xs[c]: after b {"), "{written}");
    assert!(written.contains("xs[d]: at 0 {"), "{written}");
    let again = parse_layer("l.atl", &written, &Limits::default()).unwrap();
    assert_eq!(again, layer);
    assert_eq!(layer_to_text(&again).unwrap(), written);
}

#[test]
fn a_word_that_is_not_followed_by_an_identifier_is_still_a_value() {
    let layer = read("{ at: 1, before: null, xs[a]: { id: \"a\", at: 2, before: true } }").unwrap();
    assert_eq!(layer.edits.len(), 3);
    assert!(layer.edits.iter().all(|e| matches!(e.op, Op::Set(_))));
}

#[test]
fn bad_position_syntax_is_a_syntax_error() {
    for body in [
        "{ xs[a]: before { id: \"a\" } }",
        "{ xs[a]: before b }",
        "{ xs[a]: at b { id: \"a\" } }",
        "{ xs[a]: at -1 { id: \"a\" } }",
        "{ xs[a]: at 99999999999999999999999 { id: \"a\" } }",
        "{ xs[a]: after b c { id: \"a\" } }",
        "{ xs: before b { id: \"a\" } }",
        "{ xs.ys: at 0 { id: \"a\" } }",
        "{ replace xs[a]: before b { id: \"a\" } }",
        "{ xs[a]: before b[c] { id: \"a\" } }",
    ] {
        let message = read(body).unwrap_err().to_string();
        assert!(message.contains("ATL-FORMAT-0001"), "{body}: {message}");
    }
    let long = format!("{{ xs[a]: before {} {{ id: \"a\" }} }}", "b".repeat(200));
    assert!(read(&long)
        .unwrap_err()
        .to_string()
        .contains("ATL-FORMAT-0002"));
}

#[test]
fn an_unwritable_position_is_refused() {
    let mut layer = read("{ xs[a]: before b { id: \"a\" } }").unwrap();
    layer.edits[0].op = Op::Insert(before("b c"), el("a"));
    assert!(layer_to_text(&layer)
        .unwrap_err()
        .to_string()
        .contains("ATL-FORMAT-0008"));
    layer.edits[0].op = Op::Insert(before(""), el("a"));
    assert!(layer_to_text(&layer).is_err());
    layer.edits[0].op = Op::Insert(before("b"), el("a"));
    layer.edits[0].path = vec!["xs".into()];
    assert!(
        layer_to_text(&layer).is_err(),
        "a position needs a keyed path"
    );
}

fn files(list: &[(&str, &str)]) -> MemorySource {
    MemorySource(
        list.iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
    )
}

fn resolved(source: &MemorySource, root: &str) -> Vec<String> {
    let document = resolve(source, root, &Limits::default(), &ComposeLimits::default()).unwrap();
    let xs = match document.value.field("h") {
        Some(h) => h.field("xs"),
        None => document.value.field("xs"),
    };
    ids(&[("xs".to_owned(), xs.unwrap().clone())])
}

#[test]
fn extends_chains_apply_positions_in_order_and_later_layers_win_nearer() {
    let source = files(&[
        (
            "base.atl",
            "//! atlas level 1\n{ xs: [ { id: \"a\" }, { id: \"r\" }, { id: \"z\" } ] }\n",
        ),
        (
            "mid.atl",
            "//! atlas level 1\nextends \"base.atl\"\n{ xs[m]: before r { id: \"m\" } }\n",
        ),
        (
            "top.atl",
            "//! atlas level 1\nextends \"mid.atl\"\n{ xs[t]: before r { id: \"t\" }, xs[u]: after m { id: \"u\" }, xs[e]: at 0 { id: \"e\" } }\n",
        ),
    ]);
    assert_eq!(resolved(&source, "mid.atl"), ["a", "m", "r", "z"]);
    // t goes just before r (after m); u goes right after m (before t); e goes first.
    assert_eq!(
        resolved(&source, "top.atl"),
        ["e", "a", "m", "u", "t", "r", "z"]
    );
}

#[test]
fn a_use_fragment_can_be_inserted_into() {
    let source = files(&[
        (
            "frag.atl",
            "//! atlas level 1\n{ xs: [ { id: \"a\" }, { id: \"b\" } ] }\n",
        ),
        (
            "top.atl",
            "//! atlas level 1\n{ h: use \"frag.atl\", h.xs[n]: before b { id: \"n\" } }\n",
        ),
    ]);
    assert_eq!(resolved(&source, "top.atl"), ["a", "n", "b"]);
}

#[derive(Clone, Debug)]
enum Where {
    Before(usize),
    After(usize),
    Index(usize),
    Append,
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn random_inserts_keep_every_element_once_and_match_a_vec_model(
        start in 0_usize..5,
        steps in prop::collection::vec((0_u8..4, any::<usize>()), 0..20),
    ) {
        let mut model: Vec<String> = (0..start).map(|i| format!("s{i}")).collect();
        let mut fields = vec![s("xs", Value::List(model.iter().map(|i| el(i)).collect()))];
        for (n, (kind, pick)) in steps.into_iter().enumerate() {
            let id = format!("n{n}");
            let at = match kind {
                0 if !model.is_empty() => Where::Before(pick % model.len()),
                1 if !model.is_empty() => Where::After(pick % model.len()),
                2 => Where::Index(pick % (model.len() + 1)),
                _ => Where::Append,
            };
            let (position, index) = match &at {
                Where::Before(i) => (Some(before(&model[*i])), *i),
                Where::After(i) => (Some(after(&model[*i])), *i + 1),
                Where::Index(i) => (Some(Position::Index(*i)), *i),
                Where::Append => (None, model.len()),
            };
            let op = match position {
                Some(p) => Op::Insert(p, el(&id)),
                None => Op::Set(el(&id)),
            };
            apply_edit(&mut fields, "p", &edit_of(&format!("xs[{id}]"), op)).unwrap();
            model.insert(index, id);
            prop_assert_eq!(ids(&fields), model.clone());
        }
        let mut sorted = ids(&fields);
        sorted.sort();
        sorted.dedup();
        prop_assert_eq!(sorted.len(), model.len(), "every element exactly once");
    }
}

#[test]
fn damaged_position_syntax_never_panics_and_round_trips_when_it_parses() {
    let seeds = [
        "//! atlas level 1\n{ xs[a]: before b { id: \"a\" }, xs[c]: after b { id: \"c\" }, xs[d]: at 12 { id: \"d\" } }\n",
        "//! atlas level 1\nextends \"base.atl\"\n{ xs[a]: before r { id: \"a\", at: 1 } }\n",
    ];
    let limits = Limits::default();
    let mut parsed = 0_u32;
    for seed in seeds {
        let damaged = mutations(seed.as_bytes(), 4000);
        for bytes in std::iter::once(seed.as_bytes().to_vec()).chain(damaged) {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            match parse_layer("f.atl", &text, &limits) {
                Ok(layer) => {
                    parsed += 1;
                    let written = layer_to_text(&layer).expect("a parsed layer can be written");
                    let again = parse_layer("f.atl", &written, &limits).expect("parses again");
                    assert_eq!(again, layer, "round trip changed {text:?}");
                }
                Err(e) => assert!(e.code().to_string().starts_with("ATL-FORMAT-"), "{text:?}"),
            }
        }
    }
    assert!(parsed > 100, "only {parsed} parsed");
}

#[test]
fn anchors_may_use_underscores_hyphens_and_digits_and_have_a_length_limit() {
    for anchor in ["_x", "-x", "r_1-b", "7", "A9"] {
        let layer = read(&format!("{{ xs[n]: before {anchor} {{ id: \"n\" }} }}")).unwrap();
        assert_eq!(
            layer.edits[0].op,
            Op::Insert(before(anchor), el("n")),
            "{anchor}"
        );
    }
    let limits = Limits::default();
    let longest = "b".repeat(limits.max_name);
    let layer = read(&format!("{{ xs[n]: after {longest} {{ id: \"n\" }} }}")).unwrap();
    assert_eq!(layer.edits[0].op, Op::Insert(after(&longest), el("n")));
    let too_long = "b".repeat(limits.max_name + 1);
    let message = read(&format!("{{ xs[n]: after {too_long} {{ id: \"n\" }} }}"))
        .unwrap_err()
        .to_string();
    assert!(message.contains("ATL-FORMAT-0002"), "{message}");
}
