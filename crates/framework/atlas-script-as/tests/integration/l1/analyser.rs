//! The analyser: the L1 subset of the grammar samples, coded type errors with recovery, the IR
//! text.

use atlas_lang::Value;
use atlas_vm::{Limits, Machine, Program};

use super::common::{codes, SAMPLES};

/// The declarations of each sample that are inside the L1 subset (the rest is reported once per
/// declaration as `ATL-LANG-0012` and skipped).
const L1_FUNCTIONS: [(&str, &[&str]); 6] = [
    ("declarations.as", &["main", "noArguments"]),
    ("classes.as", &[]),
    ("statements.as", &["early"]),
    ("expressions.as", &[]),
    ("types.as", &[]),
    ("literals.as", &["commented"]),
];

#[test]
fn l1_samples_type_check() {
    for ((file, text), (expected_file, functions)) in SAMPLES.iter().zip(L1_FUNCTIONS) {
        assert_eq!(*file, expected_file);
        let compiled = atlas_script_as::compile(file, text);
        for d in &compiled.diagnostics {
            assert_eq!(
                d.code.to_string(),
                "ATL-LANG-0012",
                "{file}: only features beyond L1 are reported, got {d}"
            );
        }
        for name in functions {
            assert!(
                compiled.module.function(name).is_some(),
                "{file}: {name} is in the L1 subset"
            );
        }
        let checked: Vec<&str> = compiled
            .module
            .functions
            .iter()
            .map(|f| f.name.as_str())
            .filter(|n| !n.starts_with('$'))
            .collect();
        assert_eq!(checked, *functions, "{file}");
    }
    // The L1 subset of the literals sample runs: its globals get their values.
    let (_, literals) = SAMPLES[5];
    let compiled = atlas_script_as::compile("literals.as", literals);
    let program = Program::from_module(&compiled.module).unwrap();
    let machine = Machine::new(&program, Limits::default()).unwrap();
    let expected = [
        ("dec", Value::I32(123)),
        ("hex", Value::I32(0xFF + 0x1F)),
        ("bin", Value::I32(0b1010 + 0b11)),
        ("oct", Value::I32(0o17 + 0o7)),
        ("decimal", Value::I32(100)),
        ("r1", Value::F64(1.5)),
        ("r2", Value::F64(0.5)),
        ("r3", Value::F64(1.0)),
        ("r4", Value::F64(1e10 + 2.5e-3 + 3e2)),
        ("f1", Value::F32(1.5 + 1e3 + 2.0)),
        ("yes", Value::Bool(true)),
        ("no", Value::Bool(false)),
        ("x", Value::I32(1)),
    ];
    for (name, value) in expected {
        assert_eq!(machine.global(name), Some(value), "{name}");
    }
}

#[test]
fn undefined_name_is_a_coded_error_with_recovery() {
    let text = "int f() {\n    int y = missing + 1;\n    y = other * 2;\n    bool b = 3;\n    return y;\n}\n";
    let compiled = atlas_script_as::compile("test.as", text);
    let found: Vec<(String, &str)> = compiled
        .diagnostics
        .iter()
        .map(|d| {
            let span = d.span.as_ref().expect("a span");
            (d.code.to_string(), &text[span.start..span.end])
        })
        .collect();
    assert_eq!(
        found,
        [
            ("ATL-LANG-0010".to_owned(), "missing"),
            ("ATL-LANG-0010".to_owned(), "other"),
            ("ATL-LANG-0011".to_owned(), "3"),
        ],
        "one error per cause, none cascades, the analysis goes on"
    );
    assert!(compiled.diagnostics[0].message.contains("missing"));
    // A call of an undefined function, and an undefined name in a condition.
    assert_eq!(
        codes("void g() { nothing(1); if (absent) { } while (gone < 2) { } }"),
        ["ATL-LANG-0010", "ATL-LANG-0010", "ATL-LANG-0010"]
    );
    // Later functions are still checked.
    assert_eq!(
        codes("void a() { x = 1; } void b() { int y = true; }"),
        ["ATL-LANG-0010", "ATL-LANG-0011"]
    );
    // A use before the declaration in the same block is undefined; another scope's local too.
    assert_eq!(
        codes("void c() { z = 1; int z = 0; { int w = 1; } w = 2; }"),
        ["ATL-LANG-0010", "ATL-LANG-0010"]
    );
}

#[test]
fn type_mismatch_is_a_coded_error() {
    let cases: [(&str, &str); 12] = [
        ("int x = 1.5;", "ATL-LANG-0011"),
        ("bool b = 1;", "ATL-LANG-0011"),
        ("int f() { if (1) { } return 0; }", "ATL-LANG-0011"),
        ("int f() { return true; }", "ATL-LANG-0011"),
        ("void f() { return 1; }", "ATL-LANG-0011"),
        ("int f() { return; }", "ATL-LANG-0011"),
        ("void f(int a) { } void g() { f(2.5); }", "ATL-LANG-0011"),
        ("int64 big = 1; int small = big;", "ATL-LANG-0011"),
        ("void f(int a) { } void g() { f(1, 2); }", "ATL-LANG-0014"),
        ("bool f() { return 1 + true; }", "ATL-LANG-0016"),
        ("int f(int a, uint b) { return a + b; }", "ATL-LANG-0016"),
        ("const int k = 1; void f() { k = 2; }", "ATL-LANG-0015"),
    ];
    for (text, code) in cases {
        assert_eq!(codes(text), [code], "{text}");
    }
    let compiled = atlas_script_as::compile("test.as", "int x = 1.5;");
    let message = &compiled.diagnostics[0].message;
    assert!(
        message.contains("int") && message.contains("double"),
        "{message}"
    );
    // More rules of the subset.
    let more: [(&str, &str); 8] = [
        ("int f(int n) { if (n > 0) return 1; }", "ATL-LANG-0018"),
        ("void f() { break; }", "ATL-LANG-0017"),
        ("void f() { } void f() { }", "ATL-LANG-0013"),
        (
            "void f(int n) { switch (n) { case 1: case 1: break; } }",
            "ATL-LANG-0019",
        ),
        ("void f() { int v = 0; v(); }", "ATL-LANG-0020"),
        ("uint64 n = 99999999999999999999;", "ATL-LANG-0021"),
        ("class Forward;", "ATL-LANG-0012"),
        ("enum Empty;", "ATL-LANG-0012"),
    ];
    for (text, code) in more {
        assert_eq!(codes(text), [code], "{text}");
    }
    // What converts implicitly: widening, integers to floats, a literal that fits.
    for text in [
        "int64 a = 1; int b = 2; int64 c = b;",
        "double d = 1; float e = 2; double f = e;",
        "uint u = 7; uint64 w = u; float g = 1.5f;",
        "uint64 big = 18446744073709551615; int neg = -2147483648;",
    ] {
        assert_eq!(codes(text), Vec::<String>::new(), "{text}");
    }
}

#[test]
fn ir_of_a_function_is_stable_text() {
    let text = "int add(int a, int b) {\n    return a + b;\n}\n\nint max(int a, int b) {\n    if (a > b) return a;\n    return b;\n}\n";
    let module = atlas_script_as::compile("test.as", text)
        .into_module()
        .unwrap();
    let expected = "\
fn add(%0 a: i32, %1 b: i32) -> i32 {
    let %2: i32
b0:
    %2 = add.i32 %0, %1
    ret %2
}
fn max(%0 a: i32, %1 b: i32) -> i32 {
    let %2: bool
b0:
    %2 = gt.i32 %0, %1
    br %2, b1, b2
b1:
    ret %0
b2:
    ret %1
}
";
    assert_eq!(module.to_text(), expected);
    let again = atlas_script_as::compile("test.as", text)
        .into_module()
        .unwrap();
    assert_eq!(
        again.to_text(),
        expected,
        "the same source gives the same text"
    );
}
