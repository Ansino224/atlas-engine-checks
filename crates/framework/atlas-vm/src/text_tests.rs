//! What each operation on texts gives (ASL-1): bytes, characters that take several of them, and
//! numbers as text.

use atlas_lang::{Text, TextOp, Type, Value};
use proptest::prelude::*;

use crate::machine::{Limits, Machine};
use crate::program::Program;
use crate::text::{find, float_text, int_text, part, TextTrap};
use crate::verify_tests::{block, func, l, module};

/// One function for each operation, under its name.
fn program() -> Program {
    let functions = (0..).map_while(TextOp::from_code).map(|op| {
        let mut locals = op.params().to_vec();
        let count = u32::try_from(locals.len()).unwrap();
        locals.push(op.ret());
        let inst = atlas_lang::ir::Inst::Text {
            op,
            args: (0..count).map(l).collect(),
            dst: l(count),
        };
        let end = atlas_lang::ir::Terminator::Return(Some(l(count)));
        let body = vec![block(vec![inst], end)];
        func(op.name(), count, Some(op.ret()), &locals, body)
    });
    Program::from_module(&module(functions.collect())).unwrap()
}

/// The value of `op(args)`, or the code and the text of its refusal.
fn run(op: TextOp, args: &[Value]) -> Result<Value, (String, String)> {
    let program = program();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    machine
        .call(op.name(), args, Limits::default())
        .map(|o| o.value.unwrap())
        .map_err(|e| (e.code().to_string(), e.to_string()))
}

fn text(s: &str) -> Value {
    Value::Str(Text::from(s))
}

#[test]
fn string_substr_out_of_range_is_a_coded_refusal() {
    let sub = |s: &str, start, count| {
        let args = [text(s), Value::U32(start), Value::I32(count)];
        run(TextOp::Sub, &args)
    };
    for (start, count, expected) in [
        (0, -1, "abcdef"),
        (0, 0, ""),
        (2, 3, "cde"),
        (2, -7, "cdef"),
        (2, 99, "cdef"),
        (2, i32::MAX, "cdef"),
        (5, 1, "f"),
        (6, -1, ""),
        (6, 4, ""),
    ] {
        assert_eq!(sub("abcdef", start, count), Ok(text(expected)));
    }
    for start in [7, 8, u32::MAX] {
        let (code, said) = sub("abcdef", start, 0).unwrap_err();
        assert_eq!(code, "ATL-SCR-0014");
        assert!(
            said.contains("substr") && said.contains(&start.to_string()),
            "{said}"
        );
        assert!(said.contains("0 to 6"), "{said}");
    }
    assert_eq!(sub("", 0, -1), Ok(text("")));
    // Places are bytes: a cut inside a character is refused, with the place.
    let accent = "a\u{e9}\u{20ac}b";
    assert_eq!(sub(accent, 1, 2), Ok(text("\u{e9}")));
    assert_eq!(sub(accent, 3, 3), Ok(text("\u{20ac}")));
    for (start, count, at) in [(2, -1, 2), (0, 2, 2), (3, 1, 4), (5, 0, 5)] {
        let (code, said) = sub(accent, start, count).unwrap_err();
        assert_eq!(code, "ATL-SCR-0013", "{start}, {count}");
        assert!(said.contains(&format!("byte {at}")), "{said}");
    }
}

#[test]
fn texts_compare_by_bytes() {
    let compare = |a: &str, b: &str| run(TextOp::Compare, &[text(a), text(b)]).unwrap();
    for (a, b, expected) in [
        ("", "", 0),
        ("", "a", -1),
        ("abc", "abc", 0),
        ("abc", "abd", -1),
        ("b", "abc", 1),
        ("ab", "abc", -1),
        // By bytes, not by the alphabet: `Z` is before `a`, and `\u{e9}` after `z`.
        ("Z", "a", -1),
        ("\u{e9}", "z", 1),
        ("\u{ffff}", "\u{10000}", -1),
    ] {
        assert_eq!(compare(a, b), Value::I32(expected), "{a:?} {b:?}");
        assert_eq!(compare(b, a), Value::I32(-expected), "{b:?} {a:?}");
    }
}

#[test]
fn length_and_find_count_bytes() {
    assert_eq!(run(TextOp::Length, &[text("a\u{e9}")]), Ok(Value::U32(3)));
    let find = |s: &str, what: &str, start| {
        let args = [text(s), text(what), Value::U32(start)];
        run(TextOp::Find, &args).unwrap()
    };
    for (s, what, start, expected) in [
        ("abcabc", "c", 0, 2),
        ("abcabc", "c", 3, 5),
        ("abcabc", "c", 6, -1),
        ("abcabc", "x", 0, -1),
        ("abcabc", "", 4, 4),
        ("abcabc", "", 6, 6),
        ("abcabc", "", 7, -1),
        ("abcabc", "a", u32::MAX, -1),
        ("\u{e9}b", "b", 1, 2),
        ("\u{e9}b", "\u{e9}", 1, -1),
        ("\u{e9}b", "", 1, 2),
        ("", "", 0, 0),
        ("", "a", 0, -1),
    ] {
        assert_eq!(
            find(s, what, start),
            Value::I32(expected),
            "{s:?} {what:?} {start}"
        );
    }
}

#[test]
fn whole_numbers_as_text() {
    for (value, style, width, expected) in [
        (0, "", 0, "0"),
        (-42, "", 0, "-42"),
        (i64::MIN, "", 0, "-9223372036854775808"),
        (42, "", 5, "   42"),
        (42, "l", 5, "42   "),
        (42, "0", 5, "00042"),
        (-42, "0", 5, "-0042"),
        (42, "+0", 5, "+0042"),
        (42, " ", 0, " 42"),
        (-42, " ", 0, "-42"),
        (42, " +", 0, "+42"),
        (42, "l0", 5, "42   "),
        (255, "h", 0, "ff"),
        (255, "H", 0, "FF"),
        (255, "h+0", 6, "0000ff"),
        (-1, "h", 0, "ffffffffffffffff"),
        (12345, "", 3, "12345"),
        (7, "?z", 0, "7"),
    ] {
        assert_eq!(
            int_text(value, style, width),
            expected,
            "{value} {style:?} {width}"
        );
    }
    let args = [Value::I64(-7), text("0"), Value::U32(4)];
    assert_eq!(run(TextOp::Int, &args), Ok(text("-007")));
}

#[test]
fn numbers_with_a_fraction_as_text() {
    for (value, style, width, precision, expected) in [
        (3.75, "", 0, 0, "4"),
        // A tie goes to the even digit, as in C.
        (2.5, "", 0, 0, "2"),
        (0.125, "", 0, 2, "0.12"),
        (0.1, "", 0, 20, "0.10000000000000000555"),
        (-1.5, "", 8, 2, "   -1.50"),
        (-1.5, "0", 8, 2, "-0001.50"),
        (1.5, "l+", 8, 2, "+1.50   "),
        (-0.0, "", 0, 1, "-0.0"),
        (1e21, "", 0, 0, "1000000000000000000000"),
        (12345.678, "e", 0, 2, "1.23e+04"),
        (12345.678, "E", 0, 0, "1E+04"),
        (0.000_012, "e", 10, 1, "   1.2e-05"),
        (1e-300, "e", 0, 0, "1e-300"),
        (0.0, "e", 0, 1, "0.0e+00"),
        (f64::NAN, "0+", 5, 2, "  nan"),
        (-f64::NAN, "", 0, 2, "nan"),
        (f64::INFINITY, "0", 5, 2, "  inf"),
        (f64::NEG_INFINITY, "e", 0, 2, "-inf"),
    ] {
        let got = float_text(value, style, width, precision);
        assert_eq!(got, expected, "{value} {style:?} {width} {precision}");
    }
    // More digits than any number has are zeros, before the exponent too.
    let long = float_text(1.5, "", 0, 70_000);
    assert_eq!(long.len(), 70_002);
    assert!(long.starts_with("1.50") && long.ends_with("00"));
    let long = float_text(1.5, "e", 0, 70_000);
    assert_eq!(long.len(), 70_006);
    assert!(long.ends_with("00e+00"));
    let smallest = f64::from_bits(1);
    assert!(float_text(smallest, "", 0, 1075).ends_with("6250"));
}

#[test]
fn a_width_past_the_limit_is_refused_before_the_text_is_made() {
    let huge = Value::U32(u32::MAX);
    let int = [Value::I64(1), text(""), huge.clone()];
    let wide = [Value::F64(1.0), text(""), huge.clone(), Value::U32(0)];
    let precise = [Value::F64(1.0), text(""), Value::U32(0), huge];
    for (op, args) in [
        (TextOp::Int, int.as_slice()),
        (TextOp::Float, &wide),
        (TextOp::Float, &precise),
    ] {
        let (code, _) = run(op, args).unwrap_err();
        assert_eq!(code, "ATL-SCR-0008", "{}", op.name());
    }
    assert_eq!(TextOp::Float.params().len(), 4);
    assert_eq!(TextOp::Compare.ret(), Type::I32);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Any part of any text is a text, what it should be, or a refusal; never a panic.
    #[test]
    fn a_part_is_the_bytes_asked_for_or_a_refusal(
        s in "[a\u{e9}\u{20ac}\u{1f600}]{0,8}", start in 0_u32..40, count in -3_i32..40,
    ) {
        let from = start as usize;
        let to = usize::try_from(count).map_or(s.len(), |c| s.len().min(from + c));
        match part(&s, start, count) {
            Ok(got) => prop_assert_eq!(got.as_bytes(), &s.as_bytes()[from..to]),
            Err(TextTrap::Range { .. }) => prop_assert!(from > s.len()),
            Err(TextTrap::Cut { at }) => prop_assert!(!s.is_char_boundary(at)),
            Err(other) => prop_assert!(false, "{:?}", other),
        }
    }

    /// The place found holds the text looked for, and no earlier one does.
    #[test]
    fn a_find_gives_the_first_place(
        s in "[a\u{e9}b]{0,10}", what in "[a\u{e9}b]{0,3}", start in 0_u32..14,
    ) {
        let first = (start as usize..=s.len())
            .find(|&i| s.is_char_boundary(i) && s[i..].starts_with(&what));
        let expected = first.map_or(-1, |i| i32::try_from(i).unwrap());
        prop_assert_eq!(find(&s, &what, start), expected);
    }
}

/// One step for every 64 bytes read or made, besides the two of the operation and the return.
#[test]
fn an_operation_costs_the_bytes_it_reads() {
    let program = program();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let long = text(&"a".repeat(130));
    let from = Value::U32(0);
    for (op, args, expected) in [
        (TextOp::Join, vec![long.clone(), text("b")], 2),
        (TextOp::Join, vec![long.clone(), text("")], 0),
        (TextOp::Compare, vec![long.clone(), long.clone()], 2),
        (TextOp::Compare, vec![long.clone(), text("b")], 0),
        (TextOp::Length, vec![long.clone()], 0),
        (
            TextOp::Sub,
            vec![long.clone(), Value::U32(2), Value::I32(-1)],
            2,
        ),
        (TextOp::Find, vec![long.clone(), text("b"), from.clone()], 2),
        (
            TextOp::Find,
            vec![long.clone(), text(&"b".repeat(70)), from.clone()],
            3,
        ),
        (TextOp::Find, vec![text("a"), text("b"), from.clone()], 0),
        (
            TextOp::Int,
            vec![Value::I64(1), text(""), Value::U32(64)],
            1,
        ),
        (TextOp::Int, vec![Value::I64(1), long, from], 2),
    ] {
        let outcome = machine.call(op.name(), &args, Limits::default()).unwrap();
        assert_eq!(outcome.steps, 3 + expected, "{} {args:?}", op.name());
    }
}
