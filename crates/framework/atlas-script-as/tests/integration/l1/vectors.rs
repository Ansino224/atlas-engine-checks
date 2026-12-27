//! The engine's value types (ASL-6): `Vec2`, `Vec3`, `Vec4` and `Color` as values of a script
//! without an engine around it. A test function takes and gives numbers, as no function returns
//! a value of several numbers yet.

#![expect(clippy::float_cmp, reason = "the values are exact")]

use atlas_lang::Value;
use proptest::prelude::*;

use super::common::{codes, program, run, value};

/// `a x + b y + c z` tells every place of three small numbers apart.
const MIX: &str = "double mix(Vec3 v) { return v.x * 10000.0 + v.y * 100.0 + v.z; }\n";

/// The value of `double f() { body }` after [`MIX`].
fn mixed(body: &str) -> f64 {
    match run(&format!("{MIX}double f() {{ {body} }}"), "f") {
        Value::F64(v) => v,
        // Equal to nothing, so the test that asked fails.
        _ => f64::NAN,
    }
}

fn truth(expr: &str) -> bool {
    run(&format!("bool f() {{ return {expr}; }}"), "f") == Value::Bool(true)
}

/// The codes of the statements `body` inside a function.
fn refused(body: &str) -> Vec<String> {
    codes(&format!("void f() {{ {body} }}"))
}

#[test]
fn vec3_construct_read_and_write_components() {
    assert_eq!(
        mixed("Vec3 v = Vec3(1.0, 2.0, 3.0); return mix(v);"),
        10203.0
    );
    assert_eq!(mixed("Vec3 v(1.0, 2.0, 3.0); return mix(v);"), 10203.0);
    assert_eq!(mixed("Vec3 v; return mix(v) + 1.0;"), 1.0, "starts at zero");
    assert_eq!(mixed("return mix(Vec3(4.0, 5.0, 6.0));"), 40506.0);
    // Each number converts as an argument does: an `int` and a `float` go to `double`.
    assert_eq!(mixed("return mix(Vec3(1, 2.5f, uint(3)));"), 10253.0);
    let parts = "Vec3 v = Vec3(1, 2, 3); v.y = 9.0; v.x += 4; v.z++; (v).z *= 2; return mix(v);";
    assert_eq!(mixed(parts), 50908.0);
    assert_eq!(
        mixed("Vec3 v; double a = v.y = 7.0; return mix(v) + a;"),
        707.0
    );
    // A member of any value, not only of a variable.
    assert_eq!(mixed("return (Vec3(1, 2, 3) + Vec3(0, 5, 0)).y;"), 7.0);
    assert_eq!(mixed("return Vec4(1, 2, 3, 4).w + Vec2(8, 9).y;"), 13.0);
    // A constructor reads its numbers when it is made.
    let later = "double x = 1.0; Vec3 v = Vec3(x, 0, 0) + Vec3(x = 5.0, 0, 0); return v.x;";
    assert_eq!(mixed(later), 6.0);
}

#[test]
fn vec3_module_variables_are_read_and_written() {
    let p = program(
        "Vec3 at = Vec3(1, 2, 3);
         Vec3 rest;
         const Vec3 UP = Vec3(0, 1, 0);
         Vec2 a = Vec2(1, 2), b(3, 4);
         double get() { return at.x * 100.0 + at.y * 10.0 + at.z; }
         double step() { at = at + UP; at.x = 7.0; at.z -= 1.0; at *= 2.0; return get(); }
         double other() { return rest.x + a.x * 1000.0 + a.y * 100.0 + b.x * 10.0 + b.y; }",
    );
    assert_eq!(value(&p, "get", &[]), Value::F64(123.0));
    assert_eq!(value(&p, "step", &[]), Value::F64(1464.0));
    assert_eq!(value(&p, "other", &[]), Value::F64(1234.0));
}

#[test]
fn vec3_assignment_copies() {
    let copy = "Vec3 a = Vec3(1, 2, 3); Vec3 b = a; b.x = 9.0; return mix(a) * 1000000.0 + mix(b);";
    assert_eq!(mixed(copy), 10203.0 * 1_000_000.0 + 90203.0);
    let chain = "Vec3 a; Vec3 b; a = b = Vec3(1, 2, 3); b.y = 0.0; return mix(a);";
    assert_eq!(mixed(chain), 10203.0);
    // A parameter is a copy too.
    let text = "void change(Vec3 v) { v.x = 9.0; }
        double f() { Vec3 a = Vec3(1, 2, 3); change(a); return a.x; }";
    assert_eq!(run(text, "f"), Value::F64(1.0));
    // The same value on both sides.
    assert_eq!(
        mixed("Vec3 v = Vec3(1, 2, 3); v = Vec3(v.y, v.x, v.z); return mix(v);"),
        20103.0
    );
    assert_eq!(
        mixed("Vec3 v = Vec3(1, 2, 3); v += v; return mix(v);"),
        20406.0
    );
    assert_eq!(
        mixed("Vec3 v = Vec3(1, 2, 3); v = v; return mix(v);"),
        10203.0
    );
    let turned = "Vec3 v = Vec3(1, 2, 3); v = true ? Vec3(v.z, v.x, v.y) : v; return mix(v);";
    assert_eq!(mixed(turned), 30102.0);
    let of_module = "Vec3 g = Vec3(1, 2, 3);
        double f() { g = Vec3(g.z, g.x, g.y); return g.x * 100.0 + g.y * 10.0 + g.z; }";
    assert_eq!(run(of_module, "f"), Value::F64(312.0));
}

#[test]
fn vec3_arithmetic_is_componentwise() {
    let ab = "Vec3 a = Vec3(8, 6, 4); Vec3 b = Vec3(1, 2, 3); ";
    for (expr, expected) in [
        ("a + b", 90807.0),
        ("a - b", 70401.0),
        ("-b", -10203.0),
        ("b * 2.0", 20406.0),
        ("b * 2", 20406.0),
        ("2.0 * b", 20406.0),
        ("a / 2.0f", 40302.0),
        ("true ? a : b", 80604.0),
        ("false ? a : b", 10203.0),
        ("(a + b) * 2 - b", 171_411.0),
    ] {
        assert_eq!(
            mixed(&format!("{ab} return mix({expr});")),
            expected,
            "{expr}"
        );
    }
    for (step, expected) in [
        ("a += b", 90807.0),
        ("a -= b", 70401.0),
        ("a *= 0.5", 40302.0),
        ("a /= 2", 40302.0),
    ] {
        assert_eq!(
            mixed(&format!("{ab} {step}; return mix(a);")),
            expected,
            "{step}"
        );
    }
}

#[test]
fn a_right_side_with_an_effect_runs_once() {
    let text = "int calls = 0;
        double next() { calls++; return double(calls); }
        Vec3 g;
        int f() { Vec3 v; v = Vec3(next(), next(), next()); v += Vec3(next(), 0, 0) * next();
            g = v; g *= next(); return calls * 1000 + int(g.x) * 10 + int(g.z); }";
    // v = (1 + 4 * 5, 2, 3) and g = 6 v, after six calls in the order they are written.
    assert_eq!(run(text, "f"), Value::I32(6000 + 1260 + 18));
}

#[test]
fn values_are_equal_as_their_numbers_are() {
    assert!(truth("Vec3(1, 2, 3) == Vec3(1, 2, 3)"));
    assert!(!truth("Vec3(1, 2, 3) != Vec3(1, 2, 3)"));
    for other in ["Vec3(0, 2, 3)", "Vec3(1, 0, 3)", "Vec3(1, 2, 0)"] {
        assert!(!truth(&format!("Vec3(1, 2, 3) == {other}")), "{other}");
        assert!(truth(&format!("Vec3(1, 2, 3) != {other}")), "{other}");
    }
    // As for numbers: zero is minus zero, and a number that is none is not itself.
    assert!(truth("Vec3(0, 0, 0) == -Vec3(0, 0, 0)"));
    let none = "Vec2 v = Vec2(1, 0.0 / 0.0);";
    let same = |op: &str| run(&format!("bool f() {{ {none} return v {op} v; }}"), "f");
    assert_eq!(same("=="), Value::Bool(false));
    assert_eq!(same("!="), Value::Bool(true));
    // Inside a condition and beside another block.
    assert_eq!(
        mixed("int n = 0; while (Vec2(n, 0) != Vec2(3, 0)) n++; return n;"),
        3.0
    );
}

#[test]
fn color_is_a_value_type_with_rgba() {
    let p = program(
        "Color tint = Color(0.5f, 1, 0.25f, 1);
         float part(int i) {
             Color c = tint * 2;
             c.a = 0.5f;
             return i == 0 ? c.r : i == 1 ? c.g : i == 2 ? c.b : c.a;
         }",
    );
    for (i, expected) in [(0, 1.0), (1, 2.0), (2, 0.5), (3, 0.5)] {
        assert_eq!(value(&p, "part", &[Value::I32(i)]), Value::F32(expected));
    }
    // Its numbers are `float`: a `double` is converted by hand, as for any `float`.
    assert_eq!(refused("Color c = Color(0.5, 1, 1, 1);"), ["ATL-LANG-0011"]);
    assert_eq!(refused("Color c; c = c * 0.5;"), ["ATL-LANG-0016"]);
    assert_eq!(refused("Color c; Vec4 v = c;"), ["ATL-LANG-0011"]);
}

#[test]
fn returning_a_value_type_names_the_slice_that_brings_it() {
    let text = "Vec3 up() { return Vec3(0, 1, 0); }\nvoid f() { up(); }";
    let compiled = atlas_script_as::compile("test.as", text);
    // Once: the call of the skipped function is not reported again.
    assert_eq!(codes(text), ["ATL-LANG-0029"]);
    let refusal = &compiled.diagnostics[0];
    assert!(refusal.message.contains("up"), "{}", refusal.message);
    assert!(refusal.message.contains("Vec3"), "{}", refusal.message);
    assert!(refusal.message.contains("ATS-4"), "{}", refusal.message);
    let span = refusal.span.clone().unwrap();
    assert_eq!(&text[span.start..span.end], "Vec3");
}

#[test]
fn what_a_value_type_does_not_do_is_a_coded_error() {
    let v = "Vec3 v; Vec2 w;";
    for (body, code) in [
        ("v = 1.0;", "ATL-LANG-0011"),
        ("double d = v;", "ATL-LANG-0011"),
        ("v = w;", "ATL-LANG-0011"),
        ("bool b = v ? true : false;", "ATL-LANG-0011"),
        ("bool b = v && true;", "ATL-LANG-0011"),
        ("v = true ? v : w;", "ATL-LANG-0011"),
        ("v = true ? v : 1.0;", "ATL-LANG-0011"),
        ("switch (v) { default: break; }", "ATL-LANG-0011"),
        ("return v;", "ATL-LANG-0011"),
        ("formatFloat(v);", "ATL-LANG-0011"),
        ("double d = double(v);", "ATL-LANG-0011"),
        ("v = v * v;", "ATL-LANG-0016"),
        ("v = v + 1.0;", "ATL-LANG-0016"),
        ("v = v + w;", "ATL-LANG-0016"),
        ("v = 1.0 / v;", "ATL-LANG-0016"),
        ("v = v * true;", "ATL-LANG-0016"),
        ("v = v % 2;", "ATL-LANG-0016"),
        ("bool b = v < v;", "ATL-LANG-0016"),
        ("bool b = v == w;", "ATL-LANG-0016"),
        ("bool b = v == 1.0;", "ATL-LANG-0016"),
        ("string s = \"at \" + v;", "ATL-LANG-0016"),
        ("bool b = !v;", "ATL-LANG-0016"),
        ("v++;", "ATL-LANG-0016"),
        ("v = Vec3(1, 2);", "ATL-LANG-0014"),
        ("v = Vec3(1, 2, 3, 4);", "ATL-LANG-0014"),
        ("v = Vec3();", "ATL-LANG-0014"),
        ("Vec3 z(1, 2);", "ATL-LANG-0014"),
        ("v = Vec3(true, 1, 2);", "ATL-LANG-0011"),
        ("v = Vec3(v, 1, 2);", "ATL-LANG-0011"),
        ("double d = v.w;", "ATL-LANG-0010"),
        ("v.w = 1.0;", "ATL-LANG-0010"),
        ("v.length();", "ATL-LANG-0010"),
        // A member of a value nobody keeps, and of a constant.
        ("Vec3(1, 2, 3).x = 1.0;", "ATL-LANG-0015"),
        ("(v + v).x = 1.0;", "ATL-LANG-0015"),
        ("(v = v).x += 1.0;", "ATL-LANG-0015"),
        ("(v + v).x++;", "ATL-LANG-0015"),
        ("const Vec3 k = v; k.x = 1.0;", "ATL-LANG-0015"),
        ("const Vec3 k = v; k = v;", "ATL-LANG-0015"),
        // Not a value type yet, and no member of a number.
        ("Quat q;", "ATL-LANG-0012"),
        ("double d = 1.0; d.x = 2.0;", "ATL-LANG-0012"),
    ] {
        assert_eq!(refused(&format!("{v} {body}")), [code], "{body}");
    }
    assert_eq!(
        codes("const Vec3 K = Vec3(1, 2, 3);\nvoid f() { K.y = 0.0; }"),
        ["ATL-LANG-0015"]
    );
    assert_eq!(
        codes("void g(Vec3 v) { }\nvoid f() { g(1.0); }"),
        ["ATL-LANG-0011"]
    );
    // One value is one argument, whatever its numbers.
    assert_eq!(
        codes("void g(Vec3 v) { }\nvoid f() { g(1, 2, 3); }"),
        ["ATL-LANG-0014"]
    );
}

#[test]
fn a_copy_may_be_written_as_a_constructor() {
    assert_eq!(
        mixed("Vec3 a = Vec3(1, 2, 3); Vec3 b(a); b.x = 0; return mix(a + b);"),
        10406.0
    );
    assert_eq!(
        mixed("Vec3 a = Vec3(1, 2, 3); return mix(Vec3(a));"),
        10203.0
    );
    // The copy is made there: what happens to `a` after it does not reach it.
    assert_eq!(
        mixed("Vec3 a = Vec3(1, 2, 3); return mix(Vec3(a) + (a = Vec3(5, 5, 5)));"),
        60708.0
    );
}

#[test]
fn a_name_the_script_declares_wins_over_a_value_type() {
    let own = "float Color(float x) { return x; }\nfloat f() { return Color(2); }";
    assert_eq!(run(own, "f"), Value::F32(2.0));
    let variable = "int Vec3 = 4;\nint f() { int Color = 3; return Vec3 + Color; }";
    assert_eq!(run(variable, "f"), Value::I32(7));
    // The type keeps its name where only a type can be.
    let both = "float Color(float x) { return x; }
        float f() { Color c; c.g = Color(2); return c.g; }";
    assert_eq!(run(both, "f"), Value::F32(2.0));
    // A class of the script is the type its name means, so it is beyond L1 as before.
    let class = "class Vec3 { int x; }\nvoid f() { Vec3 v; }\nint g() { return 1; }";
    assert_eq!(codes(class), ["ATL-LANG-0012", "ATL-LANG-0012"]);
}

#[test]
fn a_value_is_kept_as_one_local_and_one_variable_for_each_number() {
    let text = "Vec2 g;\nvoid f(Vec2 p) { Color c; g = p; }";
    let module = atlas_script_as::compile("test.as", text)
        .into_module()
        .unwrap();
    let globals: Vec<&str> = module.globals.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(globals, ["g.x", "g.y"]);
    let f = module.function("f").unwrap();
    assert_eq!(f.params, 2);
    let named: Vec<&str> = f.locals.iter().filter_map(|l| l.name.as_deref()).collect();
    assert_eq!(named, ["p.x", "p.y", "c.r", "c.g", "c.b", "c.a"]);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Over any numbers, a value does to each of its numbers what the script does to one.
    #[test]
    fn a_value_does_what_its_numbers_do(
        a in prop::array::uniform4(any::<f64>()),
        b in prop::array::uniform4(any::<f64>()),
        s in any::<f64>(),
    ) {
        for (op, scalar) in [("+", false), ("-", false), ("*", true), ("/", true)] {
            let whole = if scalar { "s" } else { "b" };
            let text = format!(
                "double f(Vec4 a, Vec4 b, double s, int i) {{
                    Vec4 r = a {op} {whole};
                    return i == 0 ? r.x : i == 1 ? r.y : i == 2 ? r.z : r.w;
                }}
                double g(double a, double b) {{ return a {op} b; }}
                bool same(Vec4 a, Vec4 b) {{ return a == b; }}"
            );
            let p = program(&text);
            let mut args: Vec<Value> = a.iter().chain(&b).map(|&v| Value::F64(v)).collect();
            let same = a.iter().zip(&b).all(|(x, y)| x == y);
            prop_assert_eq!(value(&p, "same", &args), Value::Bool(same));
            args.push(Value::F64(s));
            for i in 0..4 {
                let other = if scalar { s } else { b[i] };
                let one = value(&p, "g", &[Value::F64(a[i]), Value::F64(other)]);
                let mut args = args.clone();
                args.push(Value::I32(i32::try_from(i).unwrap()));
                prop_assert_eq!(value(&p, "f", &args).to_bits(), one.to_bits(), "{} {}", op, i);
            }
        }
    }
}
