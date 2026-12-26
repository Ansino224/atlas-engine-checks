//! The checked operations on whole numbers and the division that goes down (ATS-19), against
//! arithmetic of 128 bits, in the machine, in the verifier and in the byte form.

use atlas_core::Result;
use atlas_lang::ir::{CheckedOp, Inst, Module, Terminator};
use atlas_lang::{BinOp, Type, Value};
use proptest::prelude::*;

use crate::arith::{checked, Trap};
use crate::lines::refusal_line;
use crate::machine::{refusal_steps, Limits, Machine};
use crate::program::{Code, Instr, Program};
use crate::verify_tests::{block, func, l, module};

const OPS: [CheckedOp; 5] = [
    CheckedOp::Add,
    CheckedOp::Sub,
    CheckedOp::Mul,
    CheckedOp::FloorDiv,
    CheckedOp::FloorRem,
];

/// What `x op y` is, with room for every answer; `None` when dividing by zero.
fn exact(op: CheckedOp, x: i128, y: i128) -> Option<i128> {
    let divides = matches!(op, CheckedOp::FloorDiv | CheckedOp::FloorRem);
    if divides && y == 0 {
        return None;
    }
    // The rest has the sign of the divisor, which is what "down" means.
    let rest = || ((x % y) + y) % y;
    Some(match op {
        CheckedOp::Add => x + y,
        CheckedOp::Sub => x - y,
        CheckedOp::Mul => x * y,
        CheckedOp::FloorDiv => (x - rest()) / y,
        CheckedOp::FloorRem => rest(),
    })
}

/// `x op y` of the machine on `i64` against the exact answer.
fn agrees_i64(op: CheckedOp, x: i64, y: i64) {
    let bits = checked(op, Type::I64, x.cast_unsigned(), y.cast_unsigned());
    let expected = match exact(op, i128::from(x), i128::from(y)) {
        None => Err(Trap::DivideByZero),
        Some(v) => i64::try_from(v).map_err(|_| Trap::DoesNotFit),
    };
    assert_eq!(bits.map(u64::cast_signed), expected, "{x} {op:?} {y}");
}

/// The same on `i32`, whose answers are whole slots too.
fn agrees_i32(op: CheckedOp, x: i32, y: i32) {
    let bits = checked(
        op,
        Type::I32,
        Value::I32(x).to_bits(),
        Value::I32(y).to_bits(),
    );
    let expected = match exact(op, i128::from(x), i128::from(y)) {
        None => Err(Trap::DivideByZero),
        Some(v) => i32::try_from(v)
            .map(|v| Value::I32(v).to_bits())
            .map_err(|_| Trap::DoesNotFit),
    };
    assert_eq!(bits, expected, "{x} {op:?} {y}");
}

#[test]
fn every_edge_agrees_with_128_bits() {
    let wide = [
        i64::MIN,
        i64::MIN + 1,
        i64::MIN / 2 - 1,
        i64::MIN / 2,
        -3_037_000_500,
        -7,
        -3,
        -2,
        -1,
        0,
        1,
        2,
        3,
        7,
        3_037_000_499,
        3_037_000_500,
        i64::MAX / 2,
        i64::MAX / 2 + 1,
        i64::MAX - 1,
        i64::MAX,
    ];
    let narrow = [
        i32::MIN,
        i32::MIN + 1,
        i32::MIN / 2 - 1,
        i32::MIN / 2,
        -46_341,
        -7,
        -2,
        -1,
        0,
        1,
        2,
        7,
        46_340,
        46_341,
        i32::MAX / 2 + 1,
        i32::MAX - 1,
        i32::MAX,
    ];
    for op in OPS {
        for x in wide {
            for y in wide {
                agrees_i64(op, x, y);
            }
        }
        for x in narrow {
            for y in narrow {
                agrees_i32(op, x, y);
            }
        }
    }
}

proptest! {
    /// Any two whole numbers, near zero as often as far from it.
    #[test]
    fn checked_numbers_agree_with_128_bits(
        x in any::<i64>(),
        y in prop_oneof![any::<i64>(), -9_i64..10],
        cut in 0_u32..64,
    ) {
        for op in OPS {
            agrees_i64(op, x >> cut, y);
            agrees_i32(op, (x >> cut) as i32, y as i32);
        }
    }
}

#[test]
fn division_and_rest_go_down() {
    let whole = |op, x: i64, y: i64| {
        checked(op, Type::I64, x.cast_unsigned(), y.cast_unsigned()).map(u64::cast_signed)
    };
    for (x, y, quotient, rest) in [
        (7, 2, 3, 1),
        (-7, 2, -4, 1),
        (7, -2, -4, -1),
        (-7, -2, 3, -1),
        (-8, 2, -4, 0),
        (8, -2, -4, 0),
        (-1, 5, -1, 4),
        (0, -5, 0, 0),
        (i64::MIN, 1, i64::MIN, 0),
        (i64::MIN, i64::MAX, -2, i64::MAX - 1),
    ] {
        assert_eq!(whole(CheckedOp::FloorDiv, x, y), Ok(quotient), "{x} // {y}");
        assert_eq!(whole(CheckedOp::FloorRem, x, y), Ok(rest), "{x} % {y}");
    }
    for x in [i64::MIN, -1, 0, 1, i64::MAX] {
        for op in [CheckedOp::FloorDiv, CheckedOp::FloorRem] {
            assert_eq!(whole(op, x, 0), Err(Trap::DivideByZero), "{x} {op:?} 0");
        }
    }
    let least = whole(CheckedOp::FloorDiv, i64::MIN, -1);
    assert_eq!(least, Err(Trap::DoesNotFit));
    assert_eq!(whole(CheckedOp::FloorRem, i64::MIN, -1), Ok(0));
}

/// `f(a, b)` is `a op b` on line 7 and `negate(a)` is `-a` on line 12, on numbers of type `ty`.
fn whole_module(op: CheckedOp, ty: Type) -> Module {
    let binary = Inst::Checked {
        op,
        ty,
        dst: l(2),
        a: l(0),
        b: l(1),
        line: 7,
    };
    let negate = Inst::CheckedNeg {
        ty,
        dst: l(1),
        src: l(0),
        line: 12,
    };
    module(vec![
        func(
            "f",
            2,
            Some(ty),
            &[ty; 3],
            vec![block(vec![binary], Terminator::Return(Some(l(2))))],
        ),
        func(
            "negate",
            1,
            Some(ty),
            &[ty; 2],
            vec![block(vec![negate], Terminator::Return(Some(l(1))))],
        ),
    ])
}

fn call(program: &Program, name: &str, args: &[Value]) -> Result<Option<Value>> {
    let mut machine = Machine::new(program, Limits::default())?;
    machine
        .call(name, args, Limits::default())
        .map(|outcome| outcome.value)
}

#[test]
fn an_int_that_does_not_fit_traps_with_its_line() {
    use Value::{I32, I64};
    for (op, a, b) in [
        (CheckedOp::Add, I64(i64::MAX), I64(1)),
        (CheckedOp::Sub, I64(i64::MIN), I64(1)),
        (CheckedOp::Mul, I64(3_037_000_500), I64(3_037_000_500)),
        (CheckedOp::FloorDiv, I64(i64::MIN), I64(-1)),
        (CheckedOp::Add, I32(i32::MAX), I32(1)),
        (CheckedOp::FloorDiv, I32(i32::MIN), I32(-1)),
    ] {
        let program = Program::from_module(&whole_module(op, a.ty())).unwrap();
        let error = call(&program, "f", &[a, b]).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-SCR-0002");
        let text = error.to_string();
        assert!(
            text.ends_with("in f: the result does not fit in the whole number"),
            "{text}"
        );
        assert_eq!(refusal_line(&error), Some(7));
        assert_eq!(refusal_steps(&error), Some(2));
    }
    let program = Program::from_module(&whole_module(CheckedOp::FloorRem, Type::I64)).unwrap();
    let error = call(&program, "f", &[I64(1), I64(0)]).unwrap_err();
    assert!(
        error
            .to_string()
            .ends_with("in f: integer division by zero"),
        "{error}"
    );
    assert_eq!(refusal_line(&error), Some(7));
    let error = call(&program, "negate", &[I64(i64::MIN)]).unwrap_err();
    assert_eq!(refusal_line(&error), Some(12));
    for (x, negated) in [(i64::MIN + 1, i64::MAX), (i64::MAX, -i64::MAX), (0, 0)] {
        let value = call(&program, "negate", &[I64(x)]).unwrap();
        assert_eq!(value, Some(I64(negated)));
    }
    let program = Program::from_module(&whole_module(CheckedOp::Sub, Type::I32)).unwrap();
    assert_eq!(
        call(&program, "f", &[I32(3), I32(5)]).unwrap(),
        Some(I32(-2))
    );
    assert_eq!(call(&program, "negate", &[I32(5)]).unwrap(), Some(I32(-5)));
    assert!(call(&program, "negate", &[I32(i32::MIN)]).is_err());
}

/// `f(a, b)` is `a op b` with the operations that wrap.
fn wrapping_module(op: BinOp) -> Module {
    let binary = Inst::Binary {
        op,
        ty: Type::I64,
        dst: l(2),
        a: l(0),
        b: l(1),
    };
    module(vec![func(
        "f",
        2,
        Some(Type::I64),
        &[Type::I64; 3],
        vec![block(vec![binary], Terminator::Return(Some(l(2))))],
    )])
}

#[test]
fn angelscript_numbers_still_wrap() {
    for (op, a, b, result) in [
        (BinOp::Add, i64::MAX, 1, i64::MIN),
        (BinOp::Sub, i64::MIN, 1, i64::MAX),
        (BinOp::Mul, i64::MAX, 2, -2),
        (BinOp::Div, -7, 2, -3),
        (BinOp::Rem, -7, 2, -1),
        (BinOp::Rem, i64::MIN, -1, 0),
    ] {
        let program = Program::from_module(&wrapping_module(op)).unwrap();
        let value = call(&program, "f", &[Value::I64(a), Value::I64(b)]).unwrap();
        assert_eq!(value, Some(Value::I64(result)), "{a} {op:?} {b}");
    }
    // The refusals of these name no line when the module has no marks.
    let program = Program::from_module(&wrapping_module(BinOp::Div)).unwrap();
    let error = call(&program, "f", &[Value::I64(i64::MIN), Value::I64(-1)]).unwrap_err();
    let text = error.to_string();
    assert!(text.ends_with("(the minimum divided by -1)"), "{text}");
    assert_eq!(refusal_line(&error), None);
}

fn code(result: Result<Program>) -> String {
    result.map_or_else(|e| e.code().to_string(), |_| "accepted".to_owned())
}

#[test]
fn an_older_program_still_loads() {
    let program = Program::from_module(&wrapping_module(BinOp::Add)).unwrap();
    let written = program.to_bytes();
    assert_eq!(written[4..6], [4, 0]);
    let mut older = written.clone();
    older[4] = 3;
    let read = Program::from_bytes(&older).unwrap();
    assert_eq!(read, program);
    assert_eq!(read.to_bytes(), written, "it is written as this version");
    let args = [Value::I64(i64::MAX), Value::I64(1)];
    assert_eq!(call(&read, "f", &args).unwrap(), Some(Value::I64(i64::MIN)));
    let mut newer = written;
    newer[4] = 5;
    assert_eq!(code(Program::from_bytes(&newer)), "ATL-SCR-0079");
}

/// The bytes of a program with one function of one instruction on `i64`, and a return.
fn one_instruction(instr: Instr) -> Vec<u8> {
    let function = Code {
        name: "f".to_owned(),
        params: 0,
        ret: None,
        regs: vec![Type::I64, Type::I32],
        instrs: vec![instr, Instr::Ret { src: None }],
        costs: Vec::new(),
        lines: Vec::new(),
    };
    let program = Program::verified(vec![], vec![], vec![], vec![function], None);
    program.unwrap().to_bytes()
}

#[test]
fn a_damaged_checked_operation_is_refused() {
    let binary = one_instruction(Instr::Checked {
        op: CheckedOp::FloorRem,
        ty: Type::I64,
        dst: 0,
        a: 0,
        b: 0,
        line: 0x0102_0304,
    });
    let negate = one_instruction(Instr::CheckedNeg {
        ty: Type::I64,
        dst: 0,
        src: 0,
        line: 9,
    });
    // From the end: the return takes 3 bytes, the line 4, each register 2.
    let (op, ty) = (binary.len() - 15, binary.len() - 14);
    assert_eq!(binary[op - 1..=ty], [15, 4, Type::I64.code()]);
    let neg = negate.len() - 13;
    assert_eq!(negate[neg..neg + 2], [16, Type::I64.code()]);
    let changed = |bytes: &[u8], at: usize, value: u8| {
        let mut bytes = bytes.to_vec();
        bytes[at] = value;
        code(Program::from_bytes(&bytes))
    };
    for bytes in [&binary, &negate] {
        let program = Program::from_bytes(bytes).unwrap();
        assert_eq!(program.to_bytes(), *bytes);
        // No program of an older version has one.
        for version in [2, 3] {
            assert_eq!(changed(bytes, 4, version), "ATL-SCR-0079");
        }
        for cut in 1..18 {
            let part = &bytes[..bytes.len() - cut];
            assert_eq!(code(Program::from_bytes(part)), "ATL-SCR-0079", "{cut}");
        }
    }
    assert_eq!(changed(&binary, op, 5), "ATL-SCR-0079");
    // Its type: one that is no signed whole number, then one its registers do not have.
    let others = [
        Type::Bool,
        Type::U32,
        Type::U64,
        Type::F32,
        Type::F64,
        Type::Str,
        Type::I32,
    ];
    for other in others {
        assert_eq!(changed(&binary, ty, other.code()), "ATL-SCR-0071");
        assert_eq!(changed(&negate, neg + 1, other.code()), "ATL-SCR-0071");
    }
    // Each register: one of another type, then one the function has not.
    for (register, refusal) in [(1, "ATL-SCR-0071"), (2, "ATL-SCR-0070")] {
        for at in [ty + 1, ty + 3, ty + 5] {
            assert_eq!(changed(&binary, at, register), refusal);
        }
        for at in [neg + 2, neg + 4] {
            assert_eq!(changed(&negate, at, register), refusal);
        }
    }
}

#[test]
fn a_type_without_a_sign_has_no_checked_operation() {
    for ty in [Type::U32, Type::U64, Type::F64, Type::Bool, Type::Str] {
        for op in OPS {
            let refused = Program::from_module(&whole_module(op, ty));
            assert_eq!(code(refused), "ATL-SCR-0071", "{op:?} {ty}");
        }
    }
}
