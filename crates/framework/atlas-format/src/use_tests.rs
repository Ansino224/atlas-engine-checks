//! Tests of `use`: fragments with arguments.

use atlas_reflect::Value;

use crate::{
    apply_edit, layer_to_text, parse_layer, resolve, ComposeLimits, Edit, Limits, MemorySource, Op,
    Use,
};

fn files(items: &[(&str, &str)]) -> MemorySource {
    MemorySource(
        items
            .iter()
            .map(|(name, body)| ((*name).to_owned(), format!("//! atlas scene 1\n{body}\n")))
            .collect(),
    )
}

fn run(source: &MemorySource, root: &str) -> atlas_core::Result<Value> {
    resolve(source, root, &Limits::default(), &ComposeLimits::default()).map(|d| d.value)
}

fn run_with(
    source: &MemorySource,
    root: &str,
    max_chain: usize,
    max_files: usize,
) -> atlas_core::Result<Value> {
    let limits = ComposeLimits {
        max_chain,
        max_files,
    };
    resolve(source, root, &Limits::default(), &limits).map(|d| d.value)
}

fn error(result: atlas_core::Result<impl std::fmt::Debug>) -> String {
    result.unwrap_err().to_string()
}

fn s(name: &str, value: Value) -> (String, Value) {
    (name.to_owned(), value)
}

fn flock(count: u64, seed: u64) -> Value {
    Value::Struct(vec![
        s("count", Value::UInt(count)),
        s("seed", Value::UInt(seed)),
        s("name", Value::Str("boids".into())),
    ])
}

const BOIDS: &str = "{ count: 10, seed: 1, name: \"boids\" }";

#[test]
fn a_use_sets_the_field_to_the_fragment_with_its_arguments() {
    let source = files(&[
        ("boids.atl", BOIDS),
        (
            "main.atl",
            "{ flock: use \"boids.atl\" { count: 100000, seed: 42 } }",
        ),
    ]);
    let value = run(&source, "main.atl").unwrap();
    assert_eq!(value.field("flock"), Some(&flock(100_000, 42)));
}

#[test]
fn a_use_without_arguments_or_with_empty_ones_is_the_fragment_itself() {
    for body in [
        "{ flock: use \"boids.atl\" }",
        "{ flock: use \"boids.atl\" {} }",
    ] {
        let source = files(&[("boids.atl", BOIDS), ("main.atl", body)]);
        let value = run(&source, "main.atl").unwrap();
        assert_eq!(value.field("flock"), Some(&flock(10, 1)), "{body}");
    }
}

#[test]
fn the_path_is_relative_to_the_file_that_uses_the_fragment() {
    let source = files(&[
        ("dir/boids.atl", BOIDS),
        ("boids.atl", "{ count: 99 }"),
        ("dir/main.atl", "{ flock: use \"boids.atl\" }"),
        ("top.atl", "{ flock: use \"dir/boids.atl\" }"),
        ("dir/up.atl", "{ flock: use \"../boids.atl\" }"),
    ]);
    assert_eq!(
        run(&source, "dir/main.atl").unwrap().field("flock"),
        Some(&flock(10, 1))
    );
    assert_eq!(
        run(&source, "top.atl").unwrap().field("flock"),
        Some(&flock(10, 1))
    );
    assert_eq!(
        run(&source, "dir/up.atl").unwrap().field("flock"),
        Some(&Value::Struct(vec![s("count", Value::UInt(99))]))
    );
}

#[test]
fn a_use_merges_into_what_a_parent_put_there_and_a_fragment_may_extend_a_base() {
    let source = files(&[
        ("base.atl", "{ count: 5, shape: \"ring\" }"),
        (
            "boids.atl",
            "extends \"base.atl\"\n{ seed: 1, shape: \"disc\" }",
        ),
        ("parent.atl", "{ flock: { extra: true } }"),
        (
            "main.atl",
            "extends \"parent.atl\"\n{ flock: use \"boids.atl\" { count: 7 } }",
        ),
    ]);
    let flock = run(&source, "main.atl").unwrap();
    assert_eq!(
        flock.field("flock"),
        Some(&Value::Struct(vec![
            s("extra", Value::Bool(true)),
            s("count", Value::UInt(7)),
            s("shape", Value::Str("disc".into())),
            s("seed", Value::UInt(1)),
        ]))
    );
}

#[test]
fn a_struct_argument_merges_into_the_field_it_names() {
    let source = files(&[
        ("f.atl", "{ cfg: { a: 1, b: 2 } }"),
        ("main.atl", "{ x: use \"f.atl\" { cfg: { a: 9 } } }"),
    ]);
    let value = run(&source, "main.atl").unwrap();
    assert_eq!(
        value.field("x").and_then(|x| x.field("cfg")),
        Some(&Value::Struct(vec![
            s("a", Value::UInt(9)),
            s("b", Value::UInt(2)),
        ]))
    );
}

#[test]
fn the_same_fragment_can_be_used_twice_with_different_arguments() {
    let source = files(&[
        ("boids.atl", BOIDS),
        (
            "main.atl",
            "{ a: use \"boids.atl\" { seed: 2 }, b: use \"boids.atl\" { seed: 3 } }",
        ),
    ]);
    let value = run(&source, "main.atl").unwrap();
    assert_eq!(value.field("a"), Some(&flock(10, 2)));
    assert_eq!(value.field("b"), Some(&flock(10, 3)));
}

#[test]
fn fragments_may_use_fragments() {
    let source = files(&[
        ("leaf.atl", "{ n: 1 }"),
        ("mid.atl", "{ inner: use \"leaf.atl\" { n: 2 }, tag: 1 }"),
        ("main.atl", "{ outer: use \"mid.atl\" }"),
    ]);
    let value = run(&source, "main.atl").unwrap();
    let outer = value.field("outer").unwrap();
    assert_eq!(
        outer.field("inner").and_then(|i| i.field("n")),
        Some(&Value::UInt(2))
    );
    assert_eq!(outer.field("tag"), Some(&Value::UInt(1)));
}

#[test]
fn a_use_can_add_an_element_to_a_keyed_list() {
    let source = files(&[
        ("rock.atl", "{ id: \"rock9\", hp: 3 }"),
        ("main.atl", "{ props[rock9]: use \"rock.atl\" { hp: 8 } }"),
    ]);
    let value = run(&source, "main.atl").unwrap();
    assert_eq!(
        value.field("props"),
        Some(&Value::List(vec![Value::Struct(vec![
            s("id", Value::Str("rock9".into())),
            s("hp", Value::UInt(8)),
        ])]))
    );
}

#[test]
fn an_argument_the_fragment_does_not_define_is_refused_at_the_use() {
    let source = files(&[
        ("boids.atl", BOIDS),
        ("main.atl", "{ flock: use \"boids.atl\" { cuont: 5 } }"),
    ]);
    let message = error(run(&source, "main.atl"));
    assert!(message.contains("ATL-FORMAT-0021"), "{message}");
    assert!(message.contains("`cuont`"), "{message}");
    assert!(
        message.contains("boids.atl") && message.contains("main.atl"),
        "{message}"
    );
}

#[test]
fn a_missing_fragment_and_an_escaping_path_are_refused() {
    let source = files(&[
        ("a.atl", "{ x: use \"nothing.atl\" }"),
        ("b.atl", "{ x: use \"../outside.atl\" }"),
        ("c.atl", "{ x: use \"/abs.atl\" }"),
    ]);
    // The error points at the `use` that caused it, not at nothing.
    for (root, code) in [("a.atl", "0014"), ("b.atl", "0011")] {
        let Err(atlas_core::AtlasError::Coded(diagnostic)) = run(&source, root) else {
            panic!("a coded error for {root}");
        };
        assert!(diagnostic.to_string().contains(code));
        let span = diagnostic.span.expect("a span");
        assert_eq!(span.file, root);
    }
    assert!(error(run(&source, "a.atl")).contains("ATL-FORMAT-0014"));
    assert!(error(run(&source, "b.atl")).contains("ATL-FORMAT-0011"));
    assert!(error(run(&source, "c.atl")).contains("ATL-FORMAT-0011"));
}

#[test]
fn fragments_that_use_each_other_or_themselves_are_a_cycle() {
    let source = files(&[
        ("a.atl", "{ x: use \"b.atl\" }"),
        ("b.atl", "{ y: use \"a.atl\" }"),
        ("self.atl", "{ x: use \"self.atl\" }"),
        ("ext.atl", "extends \"a.atl\"\n{ z: 1 }"),
        ("c.atl", "{ x: use \"ext.atl\" }"),
    ]);
    let message = error(run(&source, "a.atl"));
    assert!(message.contains("ATL-FORMAT-0010"), "{message}");
    assert!(message.contains("a.atl -> b.atl -> a.atl"), "{message}");
    assert!(error(run(&source, "self.atl")).contains("self.atl -> self.atl"));
    // A fragment that extends a file whose own `use` leads back is a cycle too.
    assert!(error(run(&source, "c.atl")).contains("ATL-FORMAT-0010"));
}

#[test]
fn expansions_and_nesting_are_limited() {
    let source = files(&[
        ("f.atl", "{ n: 1 }"),
        (
            "four.atl",
            "{ a: use \"f.atl\", b: use \"f.atl\", c: use \"f.atl\", d: use \"f.atl\" }",
        ),
        (
            "three.atl",
            "{ a: use \"f.atl\", b: use \"f.atl\", c: use \"f.atl\" }",
        ),
        ("l1.atl", "{ x: use \"l2.atl\" }"),
        ("l2.atl", "{ x: use \"l3.atl\" }"),
        ("l3.atl", "{ n: 1 }"),
    ]);
    assert!(run_with(&source, "three.atl", 16, 3).is_ok());
    let message = error(run_with(&source, "four.atl", 16, 3));
    assert!(message.contains("ATL-FORMAT-0002"), "{message}");
    assert!(message.contains("3 fragments"), "{message}");
    // A chain of two files (l1 uses l2) is fine at 2, a third level is not.
    assert!(run_with(&source, "l2.atl", 2, 256).is_ok());
    assert!(error(run_with(&source, "l1.atl", 2, 256)).contains("ATL-FORMAT-0002"));
    assert!(run_with(&source, "l1.atl", 3, 256).is_ok());
}

#[test]
fn a_use_is_written_and_read_back_in_canonical_text() {
    let text = "//! atlas scene 1\n{\n  a: use \"boids.atl\",\n  b: use \"boids.atl\" {\n    count: 1,\n    seed: 2,\n  },\n  use: 5,\n}\n";
    let layer = parse_layer("p", text, &Limits::default()).unwrap();
    assert_eq!(
        layer.edits[0].op,
        Op::Use(Use {
            path: "boids.atl".into(),
            args: vec![],
        })
    );
    assert_eq!(
        layer.edits[1].op,
        Op::Use(Use {
            path: "boids.atl".into(),
            args: vec![s("count", Value::UInt(1)), s("seed", Value::UInt(2))],
        })
    );
    assert_eq!(layer.edits[2].op, Op::Set(Value::UInt(5)));
    let written = layer_to_text(&layer).unwrap();
    assert!(written.contains("a: use \"boids.atl\",\n"), "{written}");
    assert!(written.contains("b: use \"boids.atl\" {"), "{written}");
    let back = parse_layer("p", &written, &Limits::default()).unwrap();
    assert_eq!(back, layer);
    assert_eq!(layer_to_text(&back).unwrap(), written);
}

#[test]
fn use_syntax_errors_say_what_was_expected() {
    let layer = |body: &str| {
        parse_layer(
            "p",
            &format!("//! atlas scene 1\n{{ {body} }}\n"),
            &Limits::default(),
        )
    };
    assert!(error(layer("a: use")).contains("a quoted path after `use`"));
    assert!(error(layer("a: use b")).contains("a quoted path after `use`"));
    // Only a plain `name: use ...` is a use.
    assert!(layer("replace a: use \"f.atl\"").is_err());
    assert!(layer("a: [use \"f.atl\"]").is_err());
    // A name that only starts like the keyword is a name.
    assert!(!error(layer("a: used")).contains("quoted path"));
    let text = "//! atlas scene 1\n{ a: use \"f\\n.atl\" }\n";
    let parsed = parse_layer("p", text, &Limits::default()).unwrap();
    assert!(layer_to_text(&parsed)
        .unwrap_err()
        .to_string()
        .contains("line break"));
}

#[test]
fn applying_a_use_without_resolve_is_refused() {
    let mut fields = Vec::new();
    let edit = Edit {
        path: vec!["a".into()],
        op: Op::Use(Use {
            path: "f.atl".into(),
            args: vec![],
        }),
        span: atlas_core::Span::new("f.atl", 0, 0),
    };
    let message = error(apply_edit(&mut fields, "f.atl", &edit));
    assert!(message.contains("ATL-FORMAT-0012"), "{message}");
    assert!(fields.is_empty());
    // Also under a path and under a list key.
    for path in [vec!["a", "b"], vec!["a[x1]"]] {
        let edit = Edit {
            path: path.iter().map(|p| (*p).to_owned()).collect(),
            ..edit.clone()
        };
        assert!(error(apply_edit(&mut fields, "f.atl", &edit)).contains("ATL-FORMAT-0012"));
    }
    assert!(fields.is_empty(), "a refused edit changes nothing");
}
