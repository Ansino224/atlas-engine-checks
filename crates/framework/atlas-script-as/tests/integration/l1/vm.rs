//! L1 programs run in the VM: exact results, budgets, determinism.

use atlas_lang::Value;
use atlas_vm::{refusal_steps, Limits, Machine, Program};

use super::common::{call, program, run, value};

#[test]
fn vm_runs_fibonacci_with_exact_result() {
    let p = program(
        "int fib(int n) {\n    if (n < 2) return n;\n    return fib(n - 1) + fib(n - 2);\n}\n\n\
         int64 fibIter(int n) {\n    int64 a = 0, b = 1;\n    for (int i = 0; i < n; i++) {\n        \
         int64 t = a + b;\n        a = b;\n        b = t;\n    }\n    return a;\n}\n",
    );
    assert_eq!(value(&p, "fib", &[Value::I32(20)]), Value::I32(6765));
    assert_eq!(value(&p, "fib", &[Value::I32(1)]), Value::I32(1));
    assert_eq!(
        value(&p, "fibIter", &[Value::I32(90)]),
        Value::I64(2_880_067_194_370_816_120)
    );
    assert_eq!(value(&p, "fibIter", &[Value::I32(0)]), Value::I64(0));
}

#[test]
fn vm_integer_and_f64_arithmetic_is_exact() {
    let cases: [(&str, Value); 22] = [
        (
            "int f() { int x = 2147483647; return x + 1; }",
            Value::I32(i32::MIN),
        ),
        (
            "uint f() { uint u = 0; return u - 1; }",
            Value::U32(u32::MAX),
        ),
        (
            "int64 f() { int64 a = 3037000499; return a * a; }",
            Value::I64(9_223_372_030_926_249_001),
        ),
        ("int f() { return -7 / 2; }", Value::I32(-3)),
        ("int f() { return -7 % 2; }", Value::I32(-1)),
        ("int f() { return -1 >> 28; }", Value::I32(15)),
        ("int f() { return -16 >>> 2; }", Value::I32(-4)),
        ("int f() { return 1 << 33; }", Value::I32(2)),
        ("int f() { return 2 ** 10; }", Value::I32(1024)),
        (
            "int f() { return 3 ** 40; }",
            Value::I32(3_i32.wrapping_pow(40)),
        ),
        (
            "uint64 f() { uint64 a = 1; return a << 63; }",
            Value::U64(1 << 63),
        ),
        (
            "double f() { return 0.1 + 0.2; }",
            Value::F64(f64::from_bits(0x3FD3_3333_3333_3334)),
        ),
        ("double f() { return 1.0 / 3.0; }", Value::F64(1.0 / 3.0)),
        (
            "float f() { return 0.1f + 0.2f; }",
            Value::F32(0.1_f32 + 0.2_f32),
        ),
        ("double f() { return 7.5 % 2.0; }", Value::F64(1.5)),
        ("int f() { return int(1e20); }", Value::I32(i32::MAX)),
        ("int f() { return int(-1.5); }", Value::I32(-1)),
        (
            "int f() { double z = 0.0; return int(z / z); }",
            Value::I32(0),
        ),
        ("uint f() { return uint(-1.0); }", Value::U32(0)),
        (
            "double f() { int i = 3; return i / 2 + 0.5; }",
            Value::F64(1.5),
        ),
        (
            "double f() { int64 big = 9007199254740993; return big; }",
            Value::F64(9_007_199_254_740_992.0),
        ),
        (
            "int f() { int a = 7; a *= 3; a -= 1; a /= 4; a <<= 2; a |= 1; a ^= 3; return a; }",
            Value::I32(((((7 * 3 - 1) / 4) << 2) | 1) ^ 3),
        ),
    ];
    for (text, expected) in cases {
        let got = run(text, "f");
        assert_eq!(got, expected, "{text}");
        assert_eq!(got.ty(), expected.ty(), "{text}");
    }
    // Integer division by zero and MIN / -1 are coded arithmetic errors.
    let p = program(
        "int div(int a, int b) { return a / b; }\nint rem(int a, int b) { return a % b; }\n",
    );
    for (name, a, b) in [("div", 1, 0), ("div", i32::MIN, -1), ("rem", 1, 0)] {
        let error = call(&p, name, &[Value::I32(a), Value::I32(b)]).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-SCR-0002", "{name}({a}, {b})");
    }
    assert_eq!(
        value(&p, "rem", &[Value::I32(i32::MIN), Value::I32(-1)]),
        Value::I32(0)
    );
}

#[test]
fn vm_recursion_and_early_return() {
    let p = program(
        "int64 factorial(int n) {\n    if (n <= 1) return 1;\n    return n * factorial(n - 1);\n}\n\n\
         int firstDivisor(int n) {\n    for (int d = 2; d * d <= n; d++) {\n        if (n % d == 0) return d;\n    }\n    return n;\n}\n\n\
         int nested() {\n    int count = 0;\n    for (int i = 0; i < 10; i++) {\n        if (i == 7) break;\n        \
         if (i % 2 == 0) continue;\n        int j = 0;\n        while (true) {\n            j++;\n            \
         if (j >= i) break;\n        }\n        count += j;\n    }\n    return count;\n}\n\n\
         int classify(int n) {\n    int r = 0;\n    switch (n) {\n        case 0:\n            r = 10;\n            break;\n        \
         case 1:\n        case 2:\n            r = 20;\n        case 3:\n            r += 1;\n            break;\n        \
         default:\n            r = -1;\n    }\n    return r;\n}\n\n\
         int countDown(int n) {\n    int steps = 0;\n    do {\n        n--;\n        steps++;\n    } while (n > 0);\n    return steps;\n}\n\n\
         bool logic(int a) {\n    return a > 0 && 10 / a > 2 || a == -1;\n}\n\n\
         int magnitude(int a) {\n    return a > 0 ? a : -a;\n}\n\n\
         int counter = 0;\n\n\
         int bump() {\n    counter += 5;\n    return ++counter;\n}\n",
    );
    assert_eq!(
        value(&p, "factorial", &[Value::I32(20)]),
        Value::I64(2_432_902_008_176_640_000)
    );
    assert_eq!(value(&p, "firstDivisor", &[Value::I32(91)]), Value::I32(7));
    assert_eq!(value(&p, "firstDivisor", &[Value::I32(97)]), Value::I32(97));
    assert_eq!(value(&p, "nested", &[]), Value::I32(9));
    for (n, r) in [(0, 10), (1, 21), (2, 21), (3, 1), (9, -1)] {
        assert_eq!(
            value(&p, "classify", &[Value::I32(n)]),
            Value::I32(r),
            "classify({n})"
        );
    }
    assert_eq!(value(&p, "countDown", &[Value::I32(5)]), Value::I32(5));
    assert_eq!(value(&p, "countDown", &[Value::I32(0)]), Value::I32(1));
    for (a, r) in [(0, false), (3, true), (5, false), (-1, true)] {
        assert_eq!(
            value(&p, "logic", &[Value::I32(a)]),
            Value::Bool(r),
            "logic({a})"
        );
    }
    assert_eq!(value(&p, "magnitude", &[Value::I32(-4)]), Value::I32(4));
    let mut machine = Machine::new(&p, Limits::default()).unwrap();
    for expected in [6, 12] {
        let outcome = machine.call("bump", &[], Limits::default()).unwrap();
        assert_eq!(outcome.value, Some(Value::I32(expected)));
    }
    assert_eq!(machine.global("counter"), Some(Value::I32(12)));
    // A wrong entry is a coded usage error.
    let error = machine
        .call("bump", &[Value::I32(1)], Limits::default())
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SCR-0021");
}

#[test]
fn step_budget_overrun_is_a_coded_refusal() {
    let p = program("void spin() {\n    while (true) {\n    }\n}\n\nint sum(int n) {\n    int s = 0;\n    for (int i = 0; i < n; i++) s += i;\n    return s;\n}\n");
    let limits = Limits {
        steps: 10_000,
        ..Limits::default()
    };
    let mut stop_points = Vec::new();
    for _ in 0..3 {
        let mut machine = Machine::new(&p, limits).unwrap();
        let error = machine.call("spin", &[], limits).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-SCR-0001");
        let steps = refusal_steps(&error).expect("the refusal says where it stopped");
        assert!(steps <= 10_000 && steps > 9_990, "{steps}");
        stop_points.push(steps);
    }
    assert!(
        stop_points.iter().all(|&s| s == stop_points[0]),
        "the same stop point: {stop_points:?}"
    );
    // The budget is exact: the steps a call needs are enough, one less is not.
    let needed = call(&p, "sum", &[Value::I32(100)]).unwrap().steps;
    let mut machine = Machine::new(&p, Limits::default()).unwrap();
    let exact = Limits {
        steps: needed,
        ..Limits::default()
    };
    let outcome = machine.call("sum", &[Value::I32(100)], exact).unwrap();
    assert_eq!(outcome.value, Some(Value::I32(4950)));
    assert_eq!(outcome.steps, needed);
    let short = Limits {
        steps: needed - 1,
        ..Limits::default()
    };
    let error = machine.call("sum", &[Value::I32(100)], short).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SCR-0001");
    assert!(refusal_steps(&error).unwrap() < needed);
}

#[test]
fn memory_budget_overrun_is_a_coded_refusal() {
    let p =
        program("int down(int n) {\n    if (n == 0) return 0;\n    return down(n - 1) + 1;\n}\n");
    assert_eq!(value(&p, "down", &[Value::I32(100)]), Value::I32(100));
    let mut machine = Machine::new(&p, Limits::default()).unwrap();
    let small = Limits {
        memory: 4096,
        ..Limits::default()
    };
    let error = machine
        .call("down", &[Value::I32(1000)], small)
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SCR-0003");
    assert!(error.to_string().contains("memory"), "{error}");
    let shallow = Limits {
        depth: 50,
        ..Limits::default()
    };
    let error = machine
        .call("down", &[Value::I32(100)], shallow)
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SCR-0003");
    assert!(error.to_string().contains("call depth"), "{error}");
    assert_eq!(
        machine
            .call("down", &[Value::I32(49)], shallow)
            .unwrap()
            .value,
        Some(Value::I32(49)),
        "49 recursive calls and the entry fit in 50 frames"
    );
    let none = Limits {
        memory: 8,
        ..Limits::default()
    };
    let error = machine.call("down", &[Value::I32(0)], none).unwrap_err();
    assert_eq!(
        error.code().to_string(),
        "ATL-SCR-0003",
        "even the first frame is refused"
    );
}

#[test]
fn same_program_same_result_and_step_count() {
    let text = "double series(int n) {\n    double s = 0;\n    for (int i = 1; i <= n; i++) {\n        s += 1.0 / (i * i);\n    }\n    return s;\n}\n\n\
                int fib(int n) {\n    if (n < 2) return n;\n    return fib(n - 1) + fib(n - 2);\n}\n";
    let mut runs = Vec::new();
    let mut bytes = Vec::new();
    for _ in 0..3 {
        let p = program(text);
        bytes.push(p.to_bytes());
        let reloaded = Program::from_bytes(&p.to_bytes()).unwrap();
        for program in [&p, &reloaded] {
            let a = call(program, "series", &[Value::I32(1000)]).unwrap();
            let b = call(program, "fib", &[Value::I32(15)]).unwrap();
            let Some(Value::F64(sum)) = a.value else {
                panic!("series returns a double");
            };
            runs.push((sum.to_bits(), a.steps, b.value, b.steps));
        }
    }
    assert!(runs.iter().all(|r| *r == runs[0]), "{runs:?}");
    assert!(bytes.iter().all(|b| *b == bytes[0]), "the same bytecode");
    assert_eq!(runs[0].2, Some(Value::I32(610)));
}
