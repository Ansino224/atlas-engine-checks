use std::collections::BTreeSet;

use atlas_script_as::{parse, NodeKind as N};

use super::common::{assert_lossless, SAMPLES};

/// The node kinds each sample must contain (what its row of grammar section 8 promises).
fn promised(file: &str) -> Vec<N> {
    match file {
        "declarations.as" => vec![
            N::Namespace,
            N::Enum,
            N::EnumValue,
            N::Typedef,
            N::Funcdef,
            N::Import,
            N::Var,
            N::Declarator,
            N::Func,
            N::ParamList,
            N::Param,
            N::InitList,
            N::ArgList,
        ],
        "classes.as" => vec![
            N::Interface,
            N::InterfaceMethod,
            N::BaseList,
            N::Mixin,
            N::Class,
            N::VirtProp,
            N::Accessor,
            N::Func,
            N::Funcdef,
            N::Var,
        ],
        "statements.as" => vec![
            N::Block,
            N::If,
            N::For,
            N::While,
            N::DoWhile,
            N::Switch,
            N::Case,
            N::Return,
            N::Break,
            N::Continue,
            N::Try,
            N::ExprStat,
            N::Var,
        ],
        "expressions.as" => vec![
            N::Assign,
            N::Cond,
            N::Binary,
            N::Prefix,
            N::Postfix,
            N::Member,
            N::Index,
            N::Call,
            N::ArgList,
            N::Arg,
            N::Cast,
            N::Lambda,
            N::LambdaParam,
            N::Literal,
            N::Name,
            N::Paren,
            N::InitList,
        ],
        "types.as" => vec![N::Type, N::Scope, N::TemplateArgs, N::Param],
        "literals.as" => vec![N::Literal, N::Binary, N::Var],
        _ => Vec::new(),
    }
}

#[test]
fn parser_builds_cst_for_every_grammar_sample() {
    for (file, text) in SAMPLES {
        let parsed = parse(file, text);
        let messages: Vec<String> = parsed
            .diagnostics
            .iter()
            .map(|d| {
                format!(
                    "{} at {:?}: {}",
                    d.code,
                    d.span.as_ref().map(|s| s.start),
                    d.message
                )
            })
            .collect();
        assert!(messages.is_empty(), "{file}: {messages:#?}");
        assert_lossless(&parsed.tree);
        let kinds: BTreeSet<N> = parsed
            .tree
            .root
            .descendants()
            .iter()
            .map(|n| n.kind)
            .collect();
        assert!(!kinds.contains(&N::Error), "{file} has an error node");
        for kind in promised(file) {
            assert!(kinds.contains(&kind), "{file} has no {kind:?} node");
        }
    }
}

#[test]
fn parser_builds_the_expected_shapes() {
    // Precedence: `*` binds tighter than `+`, `**` is right-associative, assignment is too.
    let tree = parse("p.as", "void f() { a = b = 1 + 2 * 3 ** 4 ** 5; }").tree;
    let shapes: Vec<(N, String)> = tree
        .root
        .descendants()
        .iter()
        .filter(|n| matches!(n.kind, N::Assign | N::Binary))
        .map(|n| (n.kind, tree.node_text(n).trim().to_owned()))
        .collect();
    assert_eq!(
        shapes,
        vec![
            (N::Assign, "a = b = 1 + 2 * 3 ** 4 ** 5".to_owned()),
            (N::Assign, "b = 1 + 2 * 3 ** 4 ** 5".to_owned()),
            (N::Binary, "1 + 2 * 3 ** 4 ** 5".to_owned()),
            (N::Binary, "2 * 3 ** 4 ** 5".to_owned()),
            (N::Binary, "3 ** 4 ** 5".to_owned()),
            (N::Binary, "4 ** 5".to_owned()),
        ]
    );
    // One level per row of the precedence table: equality, comparison, shift, sum.
    let tree = parse("p.as", "void f() { x = a == b < c << d + e; }").tree;
    let binaries: Vec<String> = tree
        .root
        .descendants()
        .iter()
        .filter(|n| n.kind == N::Binary)
        .map(|n| tree.node_text(n).trim().to_owned())
        .collect();
    assert_eq!(
        binaries,
        vec![
            "a == b < c << d + e",
            "b < c << d + e",
            "c << d + e",
            "d + e"
        ]
    );
    // `>>` from two adjacent `>`, and nested template arguments closed by the same characters.
    let tree = parse(
        "p.as",
        "array<array<int>> a; int b = c >> 1; bool d = e > > f;",
    );
    assert_eq!(
        tree.diagnostics.len(),
        1,
        "`> >` with a space is not a shift"
    );
    let tree = tree.tree;
    let args = tree
        .root
        .descendants()
        .iter()
        .filter(|n| n.kind == N::TemplateArgs)
        .count();
    assert_eq!(args, 2);
    // A type and a name start a declaration; anything else is an expression.
    let tree = parse(
        "p.as",
        "void f() { Foo@ h; a.b = 1; x[1] = 2; Point p(1, 2); g(3); }",
    )
    .tree;
    let kinds: Vec<N> = tree
        .root
        .descendants()
        .iter()
        .filter(|n| matches!(n.kind, N::Var | N::ExprStat))
        .map(|n| n.kind)
        .collect();
    assert_eq!(
        kinds,
        vec![N::Var, N::ExprStat, N::ExprStat, N::Var, N::ExprStat]
    );
    // A declared name is a direct identifier child of its declaration.
    let tree = parse("p.as", "class A { int f() const { return 0; } }").tree;
    let func = tree
        .root
        .descendants()
        .into_iter()
        .find(|n| n.kind == N::Func)
        .unwrap();
    let name = func.token(atlas_script_as::TokenKind::Ident).unwrap();
    assert_eq!(tree.text_of(name), "f");
}

#[test]
fn parser_recovers_and_reports_each_syntax_error() {
    let text = "\
int a = 1
void ok() {}
class C { int x int y; }
void g( { }
void h() { if (a { b(); } c = ; }
void last() {}
";
    let parsed = parse("r.as", text);
    let found: Vec<(String, usize)> = parsed
        .diagnostics
        .iter()
        .map(|d| {
            let span = d.span.as_ref().unwrap();
            let (line, _, _) = atlas_core::line_of(text, span.start);
            (d.code.to_string(), line)
        })
        .collect();
    // One error per mistake, in order, each on its own line: none hides the next.
    let lines: Vec<usize> = found.iter().map(|(_, l)| *l).collect();
    assert_eq!(lines, vec![1, 3, 4, 5, 5], "{found:#?}");
    assert!(
        found.iter().all(|(c, _)| c.starts_with("ATL-LANG-")),
        "{found:#?}"
    );
    assert_eq!(found[0].0, "ATL-LANG-0005", "missing `;` after `int a = 1`");
    assert_lossless(&parsed.tree);
    // Every function after an error is still in the tree.
    let names: Vec<&str> = parsed
        .tree
        .root
        .descendants()
        .iter()
        .filter(|n| n.kind == N::Func)
        .filter_map(|n| n.token(atlas_script_as::TokenKind::Ident))
        .map(|t| parsed.tree.text_of(t))
        .collect();
    assert_eq!(names, vec!["ok", "g", "h", "last"]);

    // A missing `)` before `}` is one error, not also a missing `;` at the same place.
    let parsed = parse("c.as", "void f() { x = (1 }");
    let codes: Vec<String> = parsed
        .diagnostics
        .iter()
        .map(|d| d.code.to_string())
        .collect();
    assert_eq!(codes, vec!["ATL-LANG-0005"]);

    // An unclosed brace is reported at the brace that opened it.
    let parsed = parse("u.as", "void f() {\n    int x = 1;\n");
    let codes: Vec<String> = parsed
        .diagnostics
        .iter()
        .map(|d| d.code.to_string())
        .collect();
    assert_eq!(codes, vec!["ATL-LANG-0007"]);
    assert_eq!(parsed.diagnostics[0].span.as_ref().unwrap().start, 9);
}
