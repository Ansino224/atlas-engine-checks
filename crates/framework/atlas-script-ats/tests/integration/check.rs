//! What the checker says of a file that reads well and means nothing: names, types and conditions.

use super::common::{fixed, line};
use super::world::{message, said, HEADER};

const HEADS: &str = "const LIMIT = 5\nshared var total = 0\nshared var name = \"a\"\n"; // three lines

#[test]
fn comparing_with_one_equals_sign_says_what_to_write() {
    let lines = "func f(score: int):\n    if score = 10:\n        pass\n";
    let said = said(lines);
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(
        said[0].message,
        "`=` stores a value. To compare, write `score == 10`"
    );
    let text = format!("{HEADER}{lines}");
    assert!(fixed(&text, &said).contains("if score == 10:"));
}

#[test]
fn a_number_is_not_a_condition() {
    let of = |condition: &str| {
        message(&format!(
            "func f(lives: int, part: float):\n    if {condition}:\n        pass\n"
        ))
    };
    assert_eq!(
        of("lives"),
        "A condition is true or false, and `lives` is an `int`. Write `lives > 0`"
    );
    assert!(of("part").contains("`part` is a `float`"));
    assert!(of("lives + 1").contains("Write `lives + 1 > 0`"));
    assert!(of("not lives").contains("`lives` is an `int`"));
    assert!(of("lives > 0 and part").contains("`part` is a `float`"));
    let choice = "func f(n: int) -> int:\n    return if n then 1 else 2\n";
    assert!(message(choice).contains("`n` is an `int`"));
    assert!(message("func f(n: int):\n    while n:\n        pass\n").contains("`n` is an `int`"));
}

#[test]
fn hiding_a_name_names_both_lines() {
    let said_of = |lines: &str| {
        let said = said(lines);
        assert_eq!(said.len(), 1, "{said:?}");
        (
            line(&format!("{HEADER}{lines}"), &said[0]),
            said[0].message.clone(),
        )
    };
    let inner = "func f(n: int):\n    let hp = n\n    if n > 0:\n        let hp = 2\n";
    assert_eq!(
        said_of(inner),
        (
            5,
            "Line 5 names `hp` again, and line 3 already did".to_owned()
        )
    );
    let parameter = "shared var total = 0\nfunc f(total: int):\n    pass\n";
    assert_eq!(said_of(parameter).0, 3);
    let turn = "func f(i: int):\n    for i in range(3):\n        pass\n";
    assert_eq!(said_of(turn).0, 3);
    let twice = "func f():\n    pass\nfunc f():\n    pass\n";
    assert!(said_of(twice).1.contains("line 2"));
    // One after the other, neither is in reach of the other.
    let beside =
        "func f(n: int):\n    if n > 0:\n        let hp = 1\n    else:\n        let hp = 2\n";
    assert_eq!(said(beside), []);
}

/// The one message about a line of a system with a view it writes, one it reads and some names.
fn wrong(line: &str) -> String {
    let lines = format!(
        "{HEADS}func twice(n: int) -> int:\n    return n * 2\nsystem run(var m: Mover, s: Stunned):\n    \
         let fixed = 3\n    var x = 1.5\n    {line}\n"
    );
    message(&lines)
}

#[test]
fn a_value_goes_only_where_its_type_does() {
    for (line, says) in [
        ("m.count = m.at", "`m.at` is a `float`, and here goes an `int`. Write `round(m.at)`, `floor(m.at)` or `ceil(m.at)`"),
        ("m.count = 2.5", "`Mover.count` is an `int` and `2.5` has a fraction"),
        ("m.count = -2.5", "Use `float`, or `round(-2.5)`"),
        ("m.count = x / 2", "Write `round(x / 2)`"),
        ("m.count += 1.5", "is a `float`, and here goes an `int`"),
        ("m.count /= 2", "is a `float`, and here goes an `int`"),
        ("m.on = 1", "`1` is an `int`, and here goes a `bool`"),
        ("m.at = m.on", "`m.on` is a `bool`, and here goes a `float`"),
        ("m.at = dt", "`dt` is a `duration`, and here goes a `float`. Write `dt.seconds`"),
        ("m.at = name", "Write `float(name)`"),
        ("m.id = m.count", "Write `u64(m.count)`"),
        ("m.count = m.id", "Write `int(m.id)`"),
        ("name = fixed", "Write `\"{fixed}\"`"),
        ("m.count = twice(x)", "Write `round(x)`"),
        ("m.count = twice(1, 2)", "`twice` takes 1 value, and here it gets 2"),
        ("m.count = twice", "A function as a value"),
        ("total = 1.0", "`total` is an `int` and `1.0` has a fraction"),
        ("m.at = 9_007_199_254_740_993", "`9007199254740993` does not fit in a `float`"),
        ("m.id = -1", "`-1` does not fit in a `u64`"),
        ("m.count = 9_223_372_036_854_775_808", "does not fit in an `int`"),
        ("m.count = 99_999_999_999_999_999_999_999_999_999_999_999_999_999", "does not fit in an `int`"),
        ("m.count = if m.on then 1 else 2.5", "is a `float`, and here goes an `int`"),
        ("m.on = if m.on then true else 2", "`2` is an `int`, and here goes a `bool`"),
        ("return 5", "`run` gives nothing, and this `return` has a value"),
        ("let y: f32 = 1.0", "`f32` only says how a field keeps its number. Here use `float`"),
        ("let y: i8 = 1", "Here use `int`"),
        ("let y: duration = 1", "A time is not built yet: package ATS-4"),
        ("let y: Vec3 = 1", "A value of several numbers is not built yet: package ATS-4"),
        ("let y: Movr = 1", "There is no type `Movr`"),
    ] {
        let found = wrong(line);
        assert!(found.contains(says), "{line}: {found}");
    }
}

#[test]
fn an_operation_works_on_numbers_of_one_type() {
    for (line, says) in [
        (
            "m.on = m.at == m.count",
            "`==` does not work on a `float` and an `int`. Write `float(m.count)`",
        ),
        ("m.on = m.count != x", "Write `float(m.count)`"),
        ("m.on = m.on < true", "Only numbers have an order"),
        ("m.on = name < name", "Only numbers have an order"),
        ("m.on = m.on == 1", "Compare two values of one type"),
        ("m.on = m.id == m.count", "a `u64` and an `int`"),
        ("m.on = dt > 0.1", "Comparing times is not built yet"),
        ("m.at = dt + dt", "Adding times is not built yet"),
        ("m.at = dt // dt", "Dividing times is not built yet"),
        ("m.at = -dt * 2", "A time below zero is not built yet"),
        (
            "m.at = x // 2",
            "`//` does not work on a `float` and an `int`. Write `floor(a / b)`",
        ),
        ("m.at = x % 2.0", "Write `a - b * floor(a / b)`"),
        ("m.on = m.on // 2", "numbers"),
        ("m.on = m.on % m.on", "Both sides are whole numbers"),
        ("m.on = m.on + m.on", "Both sides are numbers"),
        ("name += name", "Write `\"{a}{b}\"`"),
        ("m.id = m.id + m.id", "Write `a.wrapping_add(b)`"),
        ("m.id = m.id - 1", "Write `a.wrapping_sub(b)`"),
        ("m.id = m.id * 3", "Write `a.wrapping_mul(b)`"),
        ("m.id = m.id / 3", "Write `//`"),
        ("m.at = -name", "Only a number has a sign"),
        ("log(\"{dt}\")", "A time in a text"),
        ("log(\"{m.id}\")", "A `u64` in a text"),
        ("while total:\n        pass", "Write `total > 0`"),
        ("while x:\n        pass", "Write `x > 0.0`"),
        ("while name:\n        pass", "Write `name != \"\"`"),
        ("while m.id:\n        pass", "Write `m.id != 0`"),
        ("while dt:\n        pass", "Write `dt.seconds > 0.0`"),
        ("while (total):\n        pass", "`total` is an `int`"),
        (
            "while if m.on then 1 else 2:\n        pass",
            "Write `(if m.on then 1 else 2) > 0`",
        ),
    ] {
        let found = wrong(line);
        assert!(found.contains(says), "{line}: {found}");
    }
}

#[test]
fn only_what_was_made_to_change_changes() {
    for (line, says) in [
        (
            "fixed = 4",
            "`fixed` was made with `let`, so it does not change. Use `var fixed = 3` on line 8",
        ),
        ("LIMIT = 4", "`LIMIT` is no place that keeps a value"),
        ("twice = 4", "A function as a value"),
        ("m = 4", "A component as a value is not built yet"),
        ("dt = 4", "is no place that keeps a value"),
        (
            "s.left = 4.0",
            "`Stunned` is only read here. To change it, write `var s: Stunned`",
        ),
        ("x.y = 4", "A `float` has no `y`"),
        ("m.at.y = 4", "`at` has no `y`"),
        (
            "for i in range(3):\n        i = 4",
            "`i` is the count of the `for` on line 10",
        ),
        ("nothing = 4", "Nothing here is named `nothing`"),
        (
            "let m = 4",
            "Line 10 names `m` again, and line 7 already did",
        ),
        ("let total = 4", "line 3 already did"),
        ("let LIMIT = 4", "begins with"),
        ("let twice = 4", "line 5 already did"),
        ("let max = 4", "`max` is already a name of the engine"),
        ("let dt = 4", "`dt` is already a name of the engine"),
        ("let round = 4", "`round` is already a name of the engine"),
        (
            "for i, j in range(3):\n        pass",
            "anything but `range`",
        ),
        ("for i in name:\n        pass", "anything but `range`"),
        (
            "for i in range():\n        pass",
            "`range` takes 1 or 2 values, and here it gets 0",
        ),
        (
            "for i in range(1, 2.5):\n        pass",
            "An end of `range` is an `int` and `2.5` has a fraction",
        ),
        ("m.on = 1 in name", "`in` as a question"),
        ("m.on = entity == 1", "`entity` as a value"),
        ("m = m", "A component as a value"),
        ("m.on = m", "A component as a value"),
    ] {
        let found = wrong(line);
        assert!(found.contains(says), "{line}: {found}");
    }
    let argument = "func f(n: int):\n    n = 4\n";
    assert!(message(argument)
        .contains("`n` is an argument, so it does not change. Give it to a `var` first"));
    let own = "func f(input: int) -> int:\n    return input\n";
    assert_eq!(said(own), [], "the name of a group is free");
    // One message for a name that never got its value, and none for its uses.
    let once = "func f() -> int:\n    let a = b\n    return a + 1\n";
    assert_eq!(message(once), "Nothing here is named `b`");
    let types = "func f(a: Foo, n: int) -> Bar:\n    return a + n\nfunc g() -> int:\n    var x = f(1, 2)\n    x += 1\n    return x\n";
    let found = said(types);
    assert_eq!(found.len(), 1, "one for each line that is wrong: {found:?}");
    let shared = "shared var a: Foo = 1\nfunc g() -> int:\n    a = 2\n    return a\n";
    assert_eq!(message(shared), "There is no type `Foo`");
}

#[test]
fn a_constant_is_worked_out_before_the_game() {
    for (line, says) in [
        (
            "const A = B\nconst B = A\n",
            "`A` has no value: it is part of its own value",
        ),
        (
            "const A = total\nshared var total = 1\n",
            "`total` is known only while it runs",
        ),
        (
            "const A = f()\nfunc f() -> int:\n    return 1\n",
            "the answer of `f` is known only while it runs",
        ),
        (
            "const A = 0.0 / 0.0\n",
            "`A` has no value: it is the answer of a calculation that has none",
        ),
        (
            "const A = 9_223_372_036_854_775_807 + 1\n",
            "`A` has no value: the result does not fit in the whole number",
        ),
        (
            "const A = round(1e30)\n",
            "`A` has no value: 1e30 does not fit in an `int`",
        ),
        (
            "const A: int = 2.5\n",
            "`A` is an `int` and `2.5` has a fraction",
        ),
        ("const A: i32 = 2\n", "Here use `int`"),
        ("shared var a: i8 = 128\n", "`128` does not fit in `i8`"),
        ("shared var a: u8 = -1\n", "`-1` does not fit in `u8`"),
        ("shared var a: u16 = 65_536\n", "does not fit in `u16`"),
        (
            "@range(0, 5)\nconst A = 2\n",
            "`@range` does nothing here: it is for a field of a component",
        ),
        (
            "func f(n: int = 2):\n    pass\n",
            "A value for an argument that is left out",
        ),
        (
            "func f(n: float) -> flot:\n    return n\n",
            "Did you mean `float`?",
        ),
        (
            "system f(m: Mover, without Mover):\n    pass\n",
            "`Mover` is asked for twice",
        ),
        (
            "system f(m: Mover, with Nothing):\n    pass\n",
            "no component `Nothing`",
        ),
        (
            "func f() -> int:\n    return\n",
            "`f` gives an `int`, and this `return` has no value",
        ),
        (
            "func f() -> int:\n    pass\n",
            "`f` gives an `int`, and one way",
        ),
        (
            "func f(a: int) -> int:\n    while a > 0:\n        return 1\n",
            "one way",
        ),
    ] {
        let found = message(line);
        assert!(found.contains(says), "{line}: {found}");
    }
    for fine in [
        "shared var a: i8 = -128\nshared var b: i8 = 127\nshared var c: u8 = 255\n",
        "shared var a: u16 = 65_535\nshared var b: i16 = -32_768\nshared var c: u32 = 4_294_967_295\n",
        "const A = \"a{1 + 1}\" == \"a2\"\n",
        "func f(a: bool) -> int:\n    if a:\n        return 1\n    else:\n        return 2\n",
    ] {
        assert_eq!(said(fine), [], "{fine}");
    }
}
