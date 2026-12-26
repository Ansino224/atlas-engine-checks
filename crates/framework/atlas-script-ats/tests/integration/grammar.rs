//! What the grammar accepts and refuses, and the tree it gives.

use atlas_script_ats::{parse, parse_snippet, unbuilt, NodeKind, SyntaxTree};

use super::common::{assert_lossless, codes, WHOLE};

/// Every kind of node.
const KINDS: [NodeKind; 83] = [
    NodeKind::File,
    NodeKind::Import,
    NodeKind::ImportNames,
    NodeKind::Path,
    NodeKind::Attribute,
    NodeKind::Const,
    NodeKind::Shared,
    NodeKind::Func,
    NodeKind::Generics,
    NodeKind::Generic,
    NodeKind::Params,
    NodeKind::Param,
    NodeKind::Struct,
    NodeKind::Promises,
    NodeKind::Field,
    NodeKind::Enum,
    NodeKind::ErrorType,
    NodeKind::Case,
    NodeKind::Event,
    NodeKind::Component,
    NodeKind::Uses,
    NodeKind::Variable,
    NodeKind::Handler,
    NodeKind::Binding,
    NodeKind::System,
    NodeKind::Views,
    NodeKind::View,
    NodeKind::Interface,
    NodeKind::Signature,
    NodeKind::Test,
    NodeKind::Bench,
    NodeKind::Tool,
    NodeKind::Block,
    NodeKind::Type,
    NodeKind::TypeName,
    NodeKind::TypeArgs,
    NodeKind::FuncType,
    NodeKind::Let,
    NodeKind::Var,
    NodeKind::Assign,
    NodeKind::Return,
    NodeKind::Fail,
    NodeKind::Stop,
    NodeKind::Skip,
    NodeKind::Pass,
    NodeKind::Emit,
    NodeKind::Start,
    NodeKind::Check,
    NodeKind::Require,
    NodeKind::Expression,
    NodeKind::If,
    NodeKind::While,
    NodeKind::For,
    NodeKind::Match,
    NodeKind::Arm,
    NodeKind::Pattern,
    NodeKind::Wait,
    NodeKind::Try,
    NodeKind::Instead,
    NodeKind::Choice,
    NodeKind::Lambda,
    NodeKind::LambdaParams,
    NodeKind::Or,
    NodeKind::And,
    NodeKind::Not,
    NodeKind::Compare,
    NodeKind::IsTest,
    NodeKind::Sum,
    NodeKind::Product,
    NodeKind::Negate,
    NodeKind::Postfix,
    NodeKind::Member,
    NodeKind::Args,
    NodeKind::Argument,
    NodeKind::Index,
    NodeKind::Literal,
    NodeKind::Template,
    NodeKind::Name,
    NodeKind::Paren,
    NodeKind::List,
    NodeKind::Map,
    NodeKind::Entry,
    NodeKind::Error,
];

fn code_of(text: &str) -> Vec<u16> {
    codes(&parse_snippet("g.ats", text))
}

/// Every node, depth first.
fn kinds(tree: &SyntaxTree) -> Vec<NodeKind> {
    let mut out = Vec::new();
    let mut open = vec![&tree.root];
    while let Some(node) = open.pop() {
        out.push(node.kind);
        open.extend(node.nodes().rev());
    }
    out
}

#[test]
fn the_whole_language_is_read() {
    let parsed = parse("whole.ats", WHOLE);
    assert_eq!(parsed.diagnostics, []);
    assert_lossless(&parsed.tree);
    let kinds = kinds(&parsed.tree);
    for kind in KINDS {
        assert_eq!(
            kinds.contains(&kind),
            kind != NodeKind::Error,
            "{kind:?} in whole.ats"
        );
    }
}

#[test]
fn what_is_not_built_names_its_package() {
    let found = unbuilt(&parse("whole.ats", WHOLE).tree);
    assert!(found.iter().all(|d| d.code.number() == 33));
    let said = |what: &str| {
        let message = found
            .iter()
            .find(|d| d.message.to_lowercase().contains(what));
        message.map_or(String::new(), |d| d.message.clone())
    };
    for (what, package) in [
        ("a function", "ATS-2"),
        ("a component", "ATS-3"),
        ("a struct", "ATS-4"),
        ("an enum", "ATS-6"),
        ("a list", "ATS-7"),
        ("an event", "ATS-8"),
        ("`wait`", "ATS-9"),
        ("an import", "ATS-10"),
        ("an interface", "ATS-12"),
        ("a test", "ATS-13"),
        ("a function as a value", "ATS-16"),
        ("a tool", "ATS-17a"),
        ("a bench", "ATS-24"),
    ] {
        assert!(
            said(what).contains(&format!("package {package} ")),
            "{what}: {}",
            said(what)
        );
    }
}

#[test]
fn the_seven_wrong_lines_of_the_grammar_are_refused() {
    for (text, code) in [
        ("if score = 10: pass", 18),
        ("let a = b < c < d", 19),
        ("let a = 1.", 9),
        ("let a = .5", 9),
        ("let a = 1e3s", 9),
        ("if a:\nb()", 20),
        ("func f():\n    return\n    a()", 21),
    ] {
        assert_eq!(code_of(text), [code], "{text}");
    }
}

#[test]
fn numbers_have_the_forms_of_the_grammar() {
    for good in [
        "0",
        "12",
        "1_000_000",
        "0xFF",
        "0xfe_01",
        "0b1010",
        "1.5",
        "1_0.2_5",
        "2.0e-3",
        "1e6",
        "1e+6",
        "1.5s",
        "200ms",
        "3min",
        "2h",
        "1_0s",
        "90deg",
        "2rad",
        "2.5rad",
        "5.max",
        "2s.seconds",
    ] {
        assert_eq!(code_of(&format!("let a = {good}")), [0_u16; 0], "{good}");
    }
    for bad in [
        "1__0", "1_", "0x", "0xG", "0b12", "0o7", "1e", "1x", "1.5e3s", "1_.5", "1._5", "2S",
        "0xFFs", "1e3ms",
    ] {
        assert_eq!(code_of(&format!("let a = {bad}")), [9], "{bad}");
    }
}

#[test]
fn texts_hold_values_and_escapes() {
    for good in [
        r#""""#,
        r#""a\n\t\"\\\u{E9}\u{1F600}""#,
        r#""{{}}""#,
        r#""{a}{b:.2}{c:+08.3}{d:02}{f(x: 1):5}""#,
        r#""{a[1]} {m.n(1, [2])}""#,
    ] {
        assert_eq!(code_of(&format!("let a = {good}")), [0_u16; 0], "{good}");
    }
    for (bad, code) in [
        (r#""\q""#, 11),
        (r#""\u{}""#, 11),
        (r#""\u{D800}""#, 11),
        (r#""\u{1234567}""#, 11),
        (r#""\u41""#, 11),
        (r#""a } b""#, 12),
        (r#""a { b""#, 12),
        (r#""{m["a"]}""#, 12),
        (r#""{}""#, 14),
        (r#""{a:x}""#, 13),
        (r#""{a:.}""#, 13),
        (r#""{a:}""#, 13),
        (r#""open"#, 10),
        (r#""end\"#, 10),
    ] {
        assert_eq!(code_of(&format!("let a = {bad}")), [code], "{bad}");
    }
}

#[test]
fn letters_of_any_language_make_a_name() {
    for good in [
        "\u{e1}rbol",
        "\u{43c}\u{438}\u{440}",
        "\u{4e2d}\u{6587}",
        "\u{928}\u{92e}\u{938}\u{94d}\u{924}\u{947}",
    ] {
        assert_eq!(code_of(&format!("let {good} = 1")), [0_u16; 0], "{good}");
    }
    let parsed = parse_snippet("n.ats", "let a\u{301}rbol = 1\n");
    assert_eq!(codes(&parsed), [8]);
    assert_eq!(
        super::common::fixed("let a\u{301}rbol = 1\n", &parsed.diagnostics),
        "let \u{e1}rbol = 1\n"
    );
    assert_eq!(
        code_of("let x\u{301} = 1"),
        [8],
        "a letter that has no joined form"
    );
    assert_eq!(
        code_of("const \u{c1}REA = 1"),
        [0_u16; 0],
        "a capital with an accent"
    );
}

#[test]
fn the_documentation_under_the_header_is_of_the_file() {
    let first_child = |text: &str| {
        parse("d.ats", text)
            .tree
            .root
            .child(NodeKind::Event)
            .unwrap()
            .start
    };
    let file = "#! atlas script 1\n## The file.\n\n## The event.\nevent A\n";
    assert_eq!(first_child(file), file.find("## The event").unwrap());
    let item = "#! atlas script 1\n\n## The event.\nevent A\n";
    assert_eq!(first_child(item), item.find("## The").unwrap());
}

#[test]
fn a_chain_of_equal_operators_is_one_node() {
    let count = |text: &str, kind| {
        kinds(&parse_snippet("c.ats", text).tree)
            .iter()
            .filter(|k| **k == kind)
            .count()
    };
    assert_eq!(count("let a = 1 + 2 - 3 + 4", NodeKind::Sum), 1);
    assert_eq!(count("let a = b.c(1)[2].d", NodeKind::Postfix), 1);
    assert_eq!(count("let a = 1 * 2 + 3 * 4", NodeKind::Product), 2);
}

#[test]
fn structure_is_checked_with_the_grammar() {
    for (text, code) in [
        ("stop", 28),
        ("while a:\n    b()\nskip", 28),
        ("let a = b else:\n    c()", 27),
        (
            "let a = b else:\n    match c:\n        1: return\n        else: pass",
            27,
        ),
        ("f(a: 1, 2)", 25),
        ("wait a() and b() or c()", 26),
        ("a + b", 30),
        ("let component = 1", 23),
        ("let Speed = 1", 24),
        ("struct point:\n    pass", 24),
        ("a = 1 # b\n## c", 22),
        ("var a: func(int) = b", 15),
        ("match a:\n    1: pass\n    b: pass", 14),
        ("let a = b && c", 7),
        ("let a = 'b'", 7),
        ("a();", 7),
        ("if a: if b: c()", 15),
    ] {
        assert_eq!(code_of(text), [code], "{text}");
    }
    for good in [
        "while a: stop",
        "for a in b:\n    let c = d else skip",
        "let a = b else:\n    if c: return\n    else: fail d",
        "let a = b else:\n    match c:\n        1: return\n        else: return",
        "wait until a and b or c",
        "f(1, a: 2)",
        "start = 3\nstart(1)\nstart f(1)\nevent.tick(every)",
    ] {
        assert_eq!(code_of(good), [0_u16; 0], "{good}");
    }
    let file = |body: &str| codes(&parse("f.ats", &format!("#! atlas script 1\n{body}")));
    assert_eq!(file("let a = 1\n"), [29]);
    assert_eq!(file("on tick:\n    pass\n"), [29]);
    assert_eq!(file("event A\nimport a.b\n"), [15]);
    assert_eq!(codes(&parse("f.ats", "event A\n")), [1], "a warning");
    assert!(!parse("f.ats", "event A\n").has_errors());
    assert_eq!(codes(&parse("f.ats", "#! atlas script 2\n")), [3]);
    assert_eq!(codes(&parse("f.ats", "#!atlas script 1\n")), [2]);
    assert_eq!(codes(&parse("f.ats", "\n#! atlas script 1\n")), [2]);
}
