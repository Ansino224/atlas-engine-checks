//! What a system does when it runs: numbers, stores, the entities it runs for and shared values.

#![expect(clippy::float_cmp, reason = "the bits are the claim")]

use atlas_ecs::{Entity, World};
use atlas_script::{ScriptHost, ScriptValue};

use super::world::{after, load, shared, tick, tick_on, tried, Goal, Mover, Stunned, DT};

#[test]
fn a_fraction_prints_and_reads_back_the_same() {
    let back = |x: f64| {
        let mover = Mover {
            speed: x,
            ..Mover::default()
        };
        after("m.at = float(\"{m.speed}\")", mover).at
    };
    let mut bits = 0x9e37_79b9_7f4a_7c15_u64;
    let mut tried = vec![
        0.1,
        -0.0,
        0.0,
        1.0 / 3.0,
        5e-324,
        f64::MAX,
        f64::MIN_POSITIVE,
        1e21,
        -2.5,
    ];
    tried.push(f64::INFINITY);
    for _ in 0..500 {
        bits = bits.wrapping_mul(0xd129_0b26_89d4_5a35).wrapping_add(1);
        tried.push(f64::from_bits(bits));
    }
    for x in tried.into_iter().filter(|x| !x.is_nan()) {
        assert_eq!(back(x).to_bits(), x.to_bits(), "{x:?}");
    }
    // The shortest text that reads back, whatever was typed.
    let shown = |text: &str, x: f64| {
        let mover = Mover {
            speed: x,
            ..Mover::default()
        };
        after(&format!("m.on = \"{{m.speed}}\" == \"{text}\""), mover).on
    };
    assert!(shown("0.1", 0.1) && shown("2.0", 2.0) && shown("0.30000000000000004", 0.1 + 0.2));
}

#[test]
fn a_not_a_number_is_never_stored() {
    let mover = Mover {
        at: 7.0,
        ..Mover::default()
    };
    // 0 / 0 in a calculation is a value like another: the store is what fails.
    let (kept, failed) = tried("m.at = m.speed / m.speed", mover.clone());
    assert_eq!(kept, mover, "nothing of the call stays");
    let failed = failed.unwrap();
    assert!(
        failed.contains("Mover.at") && failed.contains("test.ats:3"),
        "{failed}"
    );
    let (kept, failed) = tried("m.at = 1.0\nm.short = m.speed / m.speed", mover.clone());
    assert_eq!(kept, mover);
    assert!(failed.unwrap().contains("Mover.short"));
    let unused = "let x = m.speed / m.speed\nm.on = x == x";
    assert!(!after(unused, mover.clone()).on);
    let infinite = after("m.at = 1.0 / m.speed", mover);
    assert_eq!(infinite.at, f64::INFINITY, "an infinity is allowed");
}

/// `m.count` after a body that starts from this count.
fn counted(body: &str, count: i64) -> i64 {
    let mover = Mover {
        count,
        ..Mover::default()
    };
    after(body, mover).count
}

/// `m.at` after a body that starts from this speed.
fn reached(body: &str, speed: f64) -> f64 {
    let mover = Mover {
        speed,
        ..Mover::default()
    };
    after(body, mover).at
}

fn failure(body: &str, count: i64) -> String {
    let mover = Mover {
        count,
        speed: 1e300,
        ..Mover::default()
    };
    let (kept, failed) = tried(body, mover.clone());
    assert_eq!(kept, mover, "{body}: nothing of the call stays");
    assert!(failed.is_some(), "{body} did not fail");
    failed.unwrap()
}

#[test]
fn whole_numbers_are_exact_or_a_bug() {
    for (body, before, is) in [
        ("m.count = m.count // 2", -7, -4),
        ("m.count = m.count % 2", -7, 1),
        ("m.count = m.count // -2", -7, 3),
        (
            "m.count //= 2\nm.count *= 3\nm.count -= 1\nm.count += 5",
            9,
            16,
        ),
        ("m.count %= 4", 11, 3),
        ("m.count = -m.count", 5, -5),
        ("m.count = abs(m.count)", -5, 5),
        ("m.count = abs(m.count)", 5, 5),
        (
            "m.count = min(m.count, 3) + max(m.count, 9) + clamp(m.count, 0, 1)",
            5,
            13,
        ),
        (
            "m.count = m.count.bit_and(6) + m.count.bit_or(8) + m.count.bit_xor(1)",
            5,
            21,
        ),
        ("m.count = m.count.shift_left(3)", 5, 40),
        ("m.count = m.count.shift_right(1)", -5, -3),
        ("m.count = m.count - 2 - 1", 10, 7),
        ("m.count = 2 + m.count * 3", 4, 14),
        ("m.count = 0xFF - 0b11", 0, 252),
        ("m.count = -9_223_372_036_854_775_808", 0, i64::MIN),
    ] {
        assert_eq!(counted(body, before), is, "{body}");
    }
    let most = i64::MAX;
    for (body, count) in [
        ("m.count += 1", most),
        ("m.count = m.count * 2", most),
        ("m.count = m.count - 1", i64::MIN),
        ("m.count = -m.count", i64::MIN),
        ("m.count = abs(m.count)", i64::MIN),
        ("m.count = 1 // m.count", 0),
        ("m.count = 1 % m.count", 0),
    ] {
        let said = failure(&format!("m.on = true\n{body}"), count);
        assert!(said.contains("test.ats:4: "), "{body}: {said}");
    }
    for (body, count, says) in [
        (
            "m.small = m.count",
            1 << 31,
            "2147483648 does not fit in `Mover.small`",
        ),
        ("m.small = m.count", -(1 << 31) - 1, "-2147483649"),
        (
            "m.never_negative = m.count",
            -1,
            "-1 does not fit in `Mover.never_negative`",
        ),
        ("m.never_negative = m.count", 1 << 32, "4294967296"),
        ("m.id = u64(m.count)", -3, "-3 does not fit in a `u64`"),
        (
            "m.count = m.count.shift_left(m.count)",
            64,
            "64 does not fit in a shift",
        ),
        (
            "m.count = m.count.shift_right(m.count)",
            -1,
            "-1 does not fit in a shift",
        ),
        (
            "m.count = round(m.speed)",
            0,
            "1e300 does not fit in an `int`",
        ),
        (
            "m.count = int(-m.speed)",
            0,
            "-1e300 does not fit in an `int`",
        ),
        (
            "m.count = int(u64(m.count).wrapping_sub(1))",
            0,
            "18446744073709551615",
        ),
    ] {
        let said = failure(body, count);
        assert!(said.contains(says) && said.contains("test.ats:3"), "{said}");
    }
}

#[test]
fn a_whole_number_goes_up_to_its_ends() {
    let ends = |body: &str, count| {
        let mover = Mover {
            count,
            ..Mover::default()
        };
        after(body, mover)
    };
    assert_eq!(ends("m.small = m.count", -(1 << 31)).small, i32::MIN);
    assert_eq!(ends("m.small = m.count", (1 << 31) - 1).small, i32::MAX);
    let most = ends("m.never_negative = m.count", (1 << 32) - 1);
    assert_eq!(most.never_negative, u32::MAX);
    assert_eq!(ends("m.id = u64(m.count)", i64::MAX).id, i64::MAX as u64);
    assert_eq!(ends("m.count = m.count.shift_left(63)", 1).count, i64::MIN);
}

#[test]
fn a_number_without_sign_wraps_only_in_words() {
    let id = |body: &str, id: u64| {
        let mover = Mover {
            id,
            ..Mover::default()
        };
        after(body, mover).id
    };
    assert_eq!(
        id("m.id = m.id.wrapping_mul(31).wrapping_add(7)", u64::MAX),
        31_u64.wrapping_neg().wrapping_add(7)
    );
    assert_eq!(id("m.id = m.id.wrapping_sub(1)", 0), u64::MAX);
    assert_eq!(
        id("m.id = m.id.bit_xor(m.id.shift_right(63))", 1 << 63),
        (1 << 63) | 1
    );
    assert_eq!(id("m.id = m.id // 3", 0), 0);
    assert_eq!(id("m.id = m.id % 10", u64::MAX), 5);
    assert_eq!(id("m.id = 18_446_744_073_709_551_615", 0), u64::MAX);
    assert_eq!(
        id("if m.id != 0:\n    m.id = if m.id > 5 then 1 else m.id", 9),
        1
    );
}

#[test]
fn a_fraction_becomes_whole_only_by_a_word() {
    for (x, zero, floor, ceil, round) in [
        (2.5, 2, 2, 3, 3),
        (-2.5, -2, -3, -2, -3),
        (2.4, 2, 2, 3, 2),
        (-2.6, -2, -3, -2, -3),
        (0.499_999_999_999_999_94, 0, 0, 1, 0),
        (-0.0, 0, 0, 0, 0),
        (3.0, 3, 3, 3, 3),
        (
            -9_223_372_036_854_775_808.0,
            i64::MIN,
            i64::MIN,
            i64::MIN,
            i64::MIN,
        ),
        (
            4_503_599_627_370_497.0,
            4_503_599_627_370_497,
            4_503_599_627_370_497,
            4_503_599_627_370_497,
            4_503_599_627_370_497,
        ),
    ] {
        let of = |word: &str| {
            let mover = Mover {
                speed: x,
                ..Mover::default()
            };
            after(&format!("m.count = {word}(m.speed)"), mover).count
        };
        let found = (of("int"), of("floor"), of("ceil"), of("round"));
        assert_eq!(found, (zero, floor, ceil, round), "{x:?}");
    }
    let past = Mover {
        speed: 9_223_372_036_854_775_808.0,
        ..Mover::default()
    };
    assert!(tried("m.count = floor(m.speed)", past).1.is_some());
    assert_eq!(counted("m.count = round(m.count) + floor(2)", 4), 6);
}

#[test]
fn fractions_are_those_of_the_machine() {
    let x = 0.1_f64;
    for (body, is) in [
        ("m.at = m.speed * dt", x * DT),
        ("m.at = dt / m.speed", DT / x),
        ("m.at = dt / dt * m.speed", DT / DT * x),
        ("m.at = dt.seconds + m.speed", DT + x),
        ("m.at = 1 / 3 * 1.5", 1.0 / 3.0 * 1.5),
        ("m.at = 1 + m.speed", 1.0 + x),
        ("m.at = m.speed - 1", x - 1.0),
        ("m.at = -m.speed", -x),
        ("m.at = -0.0", -0.0),
        (
            "m.at = sqrt(m.speed) + pow(m.speed, 2)",
            x.sqrt() + atlas_math::det::powf(x, 2.0),
        ),
        ("m.at = max(m.speed, 3)", 3.0),
        ("m.at = clamp(m.speed, 0, 0.05)", 0.05),
        ("m.at = math.floor(m.speed)", 0.0),
        ("m.at = m.count", 0.0),
        ("m.at = float(m.count + 2)", 2.0),
        ("m.at = float(m.id)", 0.0),
        ("m.at = m.short", 0.0),
        ("m.at = if m.speed > 1 then 1 else m.speed", x),
        (
            "m.at += m.speed\nm.at *= 3\nm.at /= 2\nm.at -= dt * 1.0",
            (0.0 + x) * 3.0 / 2.0 - DT,
        ),
    ] {
        assert_eq!(reached(body, x).to_bits(), is.to_bits(), "{body}");
    }
    // A short field is widened and rounded once.
    let mover = Mover {
        short: 0.1,
        ..Mover::default()
    };
    let mover = after("m.short = m.short * 3.0", mover);
    assert_eq!(
        mover.short.to_bits(),
        ((f64::from(0.1_f32) * 3.0) as f32).to_bits()
    );
}

#[test]
fn a_line_runs_when_its_condition_holds() {
    let grade = "if m.count > 10:\n    m.at = 3.0\nelif m.count > 5:\n    m.at = 2.0\nelif m.count == 5:\n    pass\nelse:\n    m.at = 1.0\nm.on = m.count >= 5";
    for (count, at, on) in [
        (11, 3.0, true),
        (6, 2.0, true),
        (5, 0.0, true),
        (4, 1.0, false),
    ] {
        let mover = after(
            grade,
            Mover {
                count,
                ..Mover::default()
            },
        );
        assert_eq!((mover.at, mover.on), (at, on), "{count}");
    }
    // The right side is asked only when the left one leaves it open.
    let asks = "m.on = m.count == 0 or 10 // m.count > 4";
    assert!(after(asks, Mover::default()).on);
    let asks = "m.on = m.count != 0 and 10 // m.count > 4 and not (m.count > 2)";
    assert!(!after(asks, Mover::default()).on);
    let of = |count, body: &str| {
        let mover = Mover {
            count,
            ..Mover::default()
        };
        after(body, mover).on
    };
    assert!(of(2, asks) && !of(5, asks));
    // A value that is asked for in its own place keeps what it was until the end.
    let own = "var x = m.count > 0\nx = m.count > 1 or x\nvar y = 5\ny = if y > 4 then y + 1 else y\nm.on = x and y == 6";
    assert!(of(1, own) && of(2, own) && !of(0, own));
    let texts = "m.on = \"a\" == \"a\" and \"a\" != \"b\" and not (true == false)";
    assert!(of(0, texts));
    let order = "m.on = m.count < 2 and m.count <= 1 and not (m.count > 1) and m.count >= 1";
    assert!(of(1, order) && !of(0, order));
}

#[test]
fn loops_count_leave_and_go_on() {
    for (body, is) in [
        ("for i in range(5):\n    m.count += i", 10),
        ("for i in range(2, 5):\n    m.count += i", 9),
        ("for i in range(5, 2):\n    m.count += i", 0),
        ("for i in range(-2):\n    m.count += 1", 0),
        ("for i in range(9):\n    if i == 2:\n        skip\n    if i == 4:\n        stop\n    m.count += i", 4),
        ("for i in range(3):\n    for j in range(3):\n        if j > i:\n            stop\n        m.count += 1", 6),
        // The ends are worked out once.
        ("var n = 3\nfor i in range(n):\n    n += 1\nm.count = n", 6),
        ("var n = 0\nwhile n < 10:\n    n += 3\n    if n == 6:\n        skip\n    m.count += n", 24),
        ("var n = 0\nwhile true:\n    n += 1\n    if n > 4:\n        stop\nm.count = n", 5),
        ("for i in range(9_223_372_036_854_775_806, 9_223_372_036_854_775_807):\n    m.count += 1", 1),
        ("m.count = 1\nif m.count == 1:\n    return\nm.count = 2", 1),
    ] {
        assert_eq!(counted(body, 0), is, "{body}");
    }
    let said = failure("m.on = true\nwhile true:\n    pass", 0);
    assert!(said.contains("ATL-SCR-0001"), "{said}");
}

#[test]
fn functions_give_values_and_call_themselves() {
    let mut script = load(
        "\
system run(var m: Mover):
    m.count = fib(10) + sign(-3) + sign(3) + sign(0)
    m.at = half(m.count)
    note(m.at)
    m.on = even(8) and not even(7)

func fib(n: int) -> int:
    return if n < 2 then n else fib(n - 1) + fib(n - 2)

func sign(n: int) -> int:
    if n > 0:
        return 1
    elif n < 0:
        return -1
    else:
        return 0

func half(x: float) -> float:
    return x * HALF

func even(n: int) -> bool:
    return n == 0 or odd(n - 1)

func odd(n: int) -> bool:
    return n != 0 and even(n - 1)

func note(x: float):
    if x > 0.0:
        noted = \"at {x}, {x > 1.0} {{}}\"

shared var noted = \"\"
const HALF: float = TWO / 4
const TWO = 2
",
    );
    let mut world = World::new();
    let entity = world.spawn((Mover::default(),)).unwrap();
    assert_eq!(tick(&mut script, &mut world), []);
    let mover = world.get::<Mover>(entity).unwrap();
    assert_eq!((mover.count, mover.at, mover.on), (55, 27.5, true));
    let noted = ScriptValue::Str("at 27.5, true {}".into());
    assert_eq!(shared(&script), [("noted".to_owned(), noted)]);
    // A function that never ends its calls is a bug of the call, not of the engine.
    let mut endless = load("system run(var m: Mover):\n    m.count = deep(1)\nfunc deep(n: int) -> int:\n    return deep(n + 1)\n");
    let failed = tick(&mut endless, &mut world);
    assert!(failed[0].1.contains("ATL-SCR-0003"), "{failed:?}");
}

#[test]
fn a_shared_value_keeps_its_type_and_what_the_last_good_call_left() {
    let mut script = load(
        "\
shared var small: i8 = 125
shared var part: f32 = 0.1
shared var seen = COUNT * 2
shared var id: u64 = 7
shared var going = not false
const COUNT = max(3, 1 + 1)
system run(var m: Mover):
    m.count = seen
    seen += 1
    small += 1
    part = part * 3.0
    id = id.wrapping_mul(id)
    going = not going
",
    );
    assert!(!script.writes_only_its_entity());
    let mut world = World::new();
    let ids: Vec<Entity> = (0..4)
        .map(|_| world.spawn((Mover::default(),)).unwrap())
        .collect();
    let failed = tick(&mut script, &mut world);
    // 126, 127, and then 128 does not fit: those calls leave nothing.
    assert_eq!(failed.len(), 2);
    assert_eq!(failed[0].0, Some(ids[2]));
    assert!(
        failed[0].1.contains("128 does not fit in `small`"),
        "{failed:?}"
    );
    let counts: Vec<i64> = ids
        .iter()
        .map(|id| world.get::<Mover>(*id).unwrap().count)
        .collect();
    assert_eq!(counts, [6, 7, 0, 0], "one after the other, in entity order");
    let once = |x: f32| (f64::from(x) * 3.0) as f32;
    let left = [
        ("small", ScriptValue::I32(127)),
        ("part", ScriptValue::F32(once(once(0.1)))),
        ("seen", ScriptValue::I64(8)),
        ("id", ScriptValue::U64(7 * 7 * 49)),
        ("going", ScriptValue::Bool(true)),
    ];
    assert_eq!(shared(&script), left.map(|(n, v)| (n.to_owned(), v)));
    let mut bad =
        load("shared var total = 1.0\nsystem run(m: Mover):\n    total = m.speed / m.speed\n");
    let failed = tick(&mut bad, &mut world);
    assert!(
        failed[0].1.contains("`total` would get a not-a-number"),
        "{failed:?}"
    );
}

/// Four entities: a mover alone, one stunned, one with a goal, one with both.
fn four() -> (World, Vec<Entity>) {
    let mut world = World::new();
    let ids = vec![
        world.spawn((Mover::default(),)).unwrap(),
        world
            .spawn((Mover::default(), Stunned { left: 1.0 }))
            .unwrap(),
        world.spawn((Mover::default(), Goal::default())).unwrap(),
        world
            .spawn((Mover::default(), Stunned { left: 2.0 }, Goal::default()))
            .unwrap(),
        world.spawn((Stunned::default(),)).unwrap(),
    ];
    (world, ids)
}

#[test]
fn a_system_runs_for_the_entities_it_names() {
    for (views, runs) in [
        ("var m: Mover", [true, true, true, true]),
        ("var m: Mover, with Stunned", [false, true, false, true]),
        ("var m: Mover, without Stunned", [true, false, true, false]),
        (
            "var m: Mover, with Goal, without Stunned",
            [false, false, true, false],
        ),
        (
            "var m: Mover, without Goal, without Stunned",
            [true, false, false, false],
        ),
        (
            "var m: Mover, s: Stunned, with Goal",
            [false, false, false, true],
        ),
    ] {
        // On the road of the columns, and one entity after the other.
        for (lines, own) in [("", true), ("    total += 1\n", false)] {
            let text =
                format!("shared var total = 0\nsystem run({views}):\n    m.count += 1\n{lines}");
            let mut script = load(&text);
            assert_eq!(script.writes_only_its_entity(), own);
            let (mut world, ids) = four();
            for _ in 0..2 {
                assert_eq!(tick(&mut script, &mut world), []);
            }
            let ran: Vec<bool> = ids[..4]
                .iter()
                .map(|id| world.get::<Mover>(*id).unwrap().count == 2)
                .collect();
            assert_eq!(ran, runs, "{views} {own}");
        }
    }
    let none = load("system run(with Goal):\n    log(\"one\")\n");
    assert!(none.reads().is_empty() && none.writes().is_empty());
}

#[test]
fn systems_run_in_the_order_of_the_file() {
    let mut script = load(
        "\
system second(m: Mover, var s: Stunned):
    s.left = m.speed
system first(var m: Mover):
    m.speed += 1.0
system third(m: Mover, var g: Goal):
    g.near = m.speed == 1.0
",
    );
    assert_eq!(script.writes(), ["Mover", "Stunned", "Goal"]);
    assert_eq!(script.reads(), [""; 0]);
    assert_eq!(ScriptHost::entries(&script), ["tick"]);
    assert!(script.writes_only_its_entity());
    let (mut world, ids) = four();
    assert_eq!(tick(&mut script, &mut world), []);
    let last = ids[3];
    assert_eq!(
        world.get::<Stunned>(last).unwrap().left,
        0.0,
        "it ran before"
    );
    assert!(world.get::<Goal>(last).unwrap().near, "it ran after");
    // A file with nothing to run is a file like another.
    let mut only = load("const HALF = 0.5\n");
    assert!(ScriptHost::entries(&only).is_empty());
    assert_eq!(tick(&mut only, &mut world), []);
}

#[test]
fn the_world_is_the_same_at_any_number_of_threads() {
    let script_of = |threads: usize| {
        let mut script = load(
            "\
system drift(var m: Mover, without Goal):
    m.speed = m.speed * 1.000_1 + dt * m.count
    m.at += m.speed * dt
    if m.at > 40.0:
        m.at = -m.at / 3
    m.id = m.id.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1)
    m.count = (m.count * 7 + 3) % 1_001
system divide(var m: Mover, s: Stunned):
    m.small = 100 // (m.count - 500)
",
        );
        let mut world = World::new();
        for i in 0..5_000_i64 {
            let mover = Mover {
                speed: i as f64 / 7.0,
                count: i,
                id: i as u64,
                ..Mover::default()
            };
            match i % 5 {
                0 => world.spawn((mover, Goal::default())).unwrap(),
                1 => world.spawn((mover, Stunned::default())).unwrap(),
                _ => world.spawn((mover,)).unwrap(),
            };
        }
        let mut failed = Vec::new();
        for _ in 0..30 {
            failed.extend(tick_on(&mut script, &mut world, threads));
        }
        let mut movers: Vec<_> = world.iter_entities().collect();
        movers.sort_unstable();
        let movers: Vec<Mover> = movers
            .iter()
            .map(|e| world.get::<Mover>(*e).unwrap().clone())
            .collect();
        (movers, failed)
    };
    let one = script_of(1);
    assert!(!one.1.is_empty(), "some calls fail");
    for threads in [2, 4, 8] {
        assert!(script_of(threads) == one, "{threads} threads");
    }
}
