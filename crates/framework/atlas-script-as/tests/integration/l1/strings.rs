//! Strings (ASL-1): what a script writes, what it gets, and what the analyser refuses.

use atlas_lang::{Text, Value};
use atlas_vm::{Limits, Machine};

use super::common::{call, codes, program, run, value};

fn text(s: &str) -> Value {
    Value::Str(Text::from(s))
}

#[test]
fn string_literal_round_trips_utf8() {
    for (literal, expected) in [
        (r#""""#, ""),
        (r#""plain""#, "plain"),
        (r#""\"q\" \\ \' \t \n \r""#, "\"q\" \\ ' \t \n \r"),
        (r#"'it\'s "one"'"#, "it's \"one\""),
        (r#""another \q stays""#, "another \\q stays"),
        ("\"\u{e9} \u{20ac} \u{1f600}\"", "\u{e9} \u{20ac} \u{1f600}"),
        ("\"\"\"raw \\n\n\"x\" \u{e9}\"\"\"", "raw \\n\n\"x\" \u{e9}"),
        (r#""one" 'two' """three""""#, "onetwothree"),
    ] {
        let source = format!("string f() {{ return {literal}; }}");
        assert_eq!(run(&source, "f"), text(expected), "{literal}");
        // As the initial value of a module variable, and as an argument.
        let source = format!(
            "const string S = {literal};\nstring same(string s) {{ return s; }}\n\
             string f() {{ return same(S); }}"
        );
        assert_eq!(run(&source, "f"), text(expected), "{literal}");
        let length = format!("uint f() {{ return {literal}.length(); }}");
        let bytes = u32::try_from(expected.len()).unwrap();
        assert_eq!(run(&length, "f"), Value::U32(bytes), "{literal}");
    }
}

#[test]
fn string_concat_and_compare_by_bytes() {
    let p = program(
        "string join(string a, string b) { return a + b; }
         string twice(string a) { a += a; return a; }
         bool eq(string a, string b) { return a == b; }
         bool ne(string a, string b) { return a != b; }
         bool lt(string a, string b) { return a < b; }
         bool le(string a, string b) { return a <= b; }
         bool gt(string a, string b) { return a > b; }
         bool ge(string a, string b) { return a >= b; }",
    );
    let two = |name: &str, a: &str, b: &str| value(&p, name, &[text(a), text(b)]);
    assert_eq!(two("join", "caf", "\u{e9}"), text("caf\u{e9}"));
    assert_eq!(two("join", "", ""), text(""));
    assert_eq!(value(&p, "twice", &[text("ab")]), text("abab"));
    for (a, b) in [
        ("", ""),
        ("a", "b"),
        ("b", "a"),
        ("ab", "abc"),
        ("Z", "a"),
        ("\u{e9}", "z"),
        ("same", "same"),
    ] {
        let (x, y) = (a.as_bytes(), b.as_bytes());
        for (name, expected) in [
            ("eq", x == y),
            ("ne", x != y),
            ("lt", x < y),
            ("le", x <= y),
            ("gt", x > y),
            ("ge", x >= y),
        ] {
            assert_eq!(two(name, a, b), Value::Bool(expected), "{name} {a:?} {b:?}");
        }
    }
}

#[test]
fn methods_and_number_texts() {
    for (body, expected) in [
        ("return \"abcdef\".substr(2, 3);", "cde"),
        ("return \"abcdef\".substr(2);", "cdef"),
        (
            "string s = \"a,b\"; return s.substr(s.findFirst(\",\") + 1);",
            "b",
        ),
        ("return (\"a\" + \"b\").substr(1);", "b"),
        ("return formatInt(-42);", "-42"),
        ("return formatInt(255, \"h\");", "ff"),
        ("return formatInt(7, \"0\", 3);", "007"),
        ("uint n = 7; return formatInt(n);", "7"),
        ("return formatFloat(2.5, \"\", 0, 2);", "2.50"),
        ("return formatFloat(2.5, \"\", 6, 1);", "   2.5"),
        ("return formatFloat(3.0);", "3"),
        (
            "int hp = 9; return \"hp \" + formatInt(hp) + \"/10\";",
            "hp 9/10",
        ),
        (
            "string s; for (int i = 0; i < 3; i++) s += formatInt(i); return s;",
            "012",
        ),
        ("return true ? \"yes\" : \"no\";", "yes"),
        ("string a, b = \"x\"; a = b = \"y\"; return a + b;", "yy"),
        ("string s(\"direct\"); return string(s);", "direct"),
    ] {
        let source = format!("string f() {{ {body} }}");
        assert_eq!(run(&source, "f"), text(expected), "{body}");
    }
    for (body, expected) in [
        ("return \"\".isEmpty();", true),
        ("return \"a\".isEmpty();", false),
        ("string s; return s.isEmpty() && s == \"\";", true),
        ("return \"abc\".findFirst(\"c\", 1) == 2;", true),
        ("return \"abc\".findFirst(\"a\", 1) < 0;", true),
        ("return \"abc\".length() == 3;", true),
    ] {
        let source = format!("bool f() {{ {body} }}");
        assert_eq!(run(&source, "f"), Value::Bool(expected), "{body}");
    }
}

#[test]
fn a_function_of_the_script_wins_over_the_one_of_the_language() {
    let source = "string formatInt(int n) { return \"mine\"; }
        string f() { return formatInt(1); }";
    assert_eq!(run(source, "f"), text("mine"));
}

#[test]
fn a_module_variable_starts_with_a_text() {
    let p = program(
        "string empty;
         string first = \"n\" + formatInt(1);
         string both = first + \"!\";
         void add(string s) { first += s; }
         string read() { return empty + first + both; }",
    );
    let mut machine = Machine::new(&p, Limits::default()).unwrap();
    assert_eq!(machine.global("empty"), Some(text("")));
    let mut read = |s: &str| {
        let args = [text(s)];
        machine.call("add", &args, Limits::default()).unwrap();
        let got = machine.call("read", &[], Limits::default()).unwrap();
        got.value.unwrap()
    };
    assert_eq!(read("a"), text("n1an1!"));
    assert_eq!(read("b"), text("n1abn1!"));
}

#[test]
fn a_loop_that_joins_without_end_is_a_coded_refusal() {
    let p = program(
        "string kept = \"as it was\";
         void grow() { string s = \"x\"; while (true) { s += s; kept = s; } }
         void creep() { string s; while (true) { s += \"0123456789\"; kept = s; } }",
    );
    let mut machine = Machine::new(&p, Limits::default()).unwrap();
    for (name, code) in [("grow", "ATL-SCR-0008"), ("creep", "ATL-SCR-0007")] {
        let error = machine.call(name, &[], Limits::default()).unwrap_err();
        assert_eq!(error.code().to_string(), code, "{name}");
        assert_eq!(machine.global("kept"), Some(text("as it was")), "{name}");
    }
}

#[test]
fn a_part_that_is_not_there_names_the_call() {
    let p = program("string f(string s, uint at) { return s.substr(at); }");
    let refused = |s: &str, at| {
        let error = call(&p, "f", &[text(s), Value::U32(at)]).unwrap_err();
        assert!(error.to_string().contains("substr"), "{error}");
        error.code().to_string()
    };
    assert_eq!(refused("abc", 4), "ATL-SCR-0014");
    assert_eq!(refused("\u{e9}", 1), "ATL-SCR-0013");
}

#[test]
fn what_a_string_is_not_used_for() {
    for (body, code) in [
        ("string s = 1;", "ATL-LANG-0011"),
        ("int n = \"1\";", "ATL-LANG-0011"),
        ("bool b = \"\";", "ATL-LANG-0011"),
        ("int n = int(\"1\");", "ATL-LANG-0011"),
        ("string s = string(1);", "ATL-LANG-0011"),
        ("bool b = bool(\"x\");", "ATL-LANG-0011"),
        ("string s = \"a\" + 1;", "ATL-LANG-0016"),
        ("string s = 1.5 + \"a\";", "ATL-LANG-0016"),
        ("string s = \"a\" - \"b\";", "ATL-LANG-0016"),
        ("bool b = \"a\" == 1;", "ATL-LANG-0016"),
        ("bool b = \"a\" ^^ \"b\";", "ATL-LANG-0016"),
        ("bool b = !\"a\";", "ATL-LANG-0016"),
        ("string s; -s;", "ATL-LANG-0016"),
        ("string s; ~s;", "ATL-LANG-0016"),
        ("string s; s++;", "ATL-LANG-0016"),
        ("string s; s -= \"a\";", "ATL-LANG-0016"),
        ("if (\"a\") {}", "ATL-LANG-0011"),
        ("switch (\"a\") { case 1: break; }", "ATL-LANG-0011"),
        ("const string s = \"a\"; s += \"b\";", "ATL-LANG-0015"),
        ("string s = \"a\".upper();", "ATL-LANG-0010"),
        ("uint n = \"a\".length(1);", "ATL-LANG-0014"),
        ("string s = \"a\".substr();", "ATL-LANG-0014"),
        ("string s = \"a\".substr(\"b\");", "ATL-LANG-0011"),
        ("int n = 1; n.length();", "ATL-LANG-0010"),
        ("string s; uint n = s.length;", "ATL-LANG-0012"),
        ("string s = formatInt();", "ATL-LANG-0014"),
        ("string s = formatInt(1.5);", "ATL-LANG-0011"),
        ("string s = null;", "ATL-LANG-0012"),
        ("string@ s;", "ATL-LANG-0012"),
        ("string s; s[0];", "ATL-LANG-0012"),
    ] {
        let source = format!("void f() {{ {body} }}");
        assert_eq!(codes(&source), [code], "{body}");
    }
    for file in [
        "double k = 1.0; double x = k.y;",
        "double k; void f() { k.y = 1.0; }",
    ] {
        assert_eq!(codes(file), ["ATL-LANG-0012"], "{file}");
    }
}
