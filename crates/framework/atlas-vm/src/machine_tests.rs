use atlas_core::AtlasError;
use atlas_lang::ir::{BlockId, FuncId, Inst, Module, Terminator};
use atlas_lang::{BinOp, CmpOp, Type, Value};

use crate::machine::{refusal_steps, Limits, Machine, FRAME_BYTES, SLOT_BYTES};
use crate::program::{Program, CALL_COST};
use crate::verify_tests::{block, callee, every_instruction, func, l, module};

/// `count(n)`: counts `n` down to zero and returns it; costs `4 n + 7` steps.
#[expect(
    clippy::too_many_lines,
    reason = "a table of IR built by hand, one entry per case"
)]
pub(crate) fn count() -> Module {
    use Type::{Bool, I32};
    let count = func(
        "count",
        1,
        Some(I32),
        &[I32, I32, I32, Bool],
        vec![
            block(
                vec![
                    Inst::Const {
                        dst: l(1),
                        value: Value::I32(0),
                    },
                    Inst::Const {
                        dst: l(2),
                        value: Value::I32(1),
                    },
                ],
                Terminator::Jump(BlockId(1)),
            ),
            block(
                vec![Inst::Compare {
                    op: CmpOp::Gt,
                    ty: I32,
                    dst: l(3),
                    a: l(0),
                    b: l(1),
                }],
                Terminator::Branch {
                    cond: l(3),
                    then: BlockId(2),
                    otherwise: BlockId(3),
                },
            ),
            block(
                vec![Inst::Binary {
                    op: BinOp::Sub,
                    ty: I32,
                    dst: l(0),
                    a: l(0),
                    b: l(2),
                }],
                Terminator::Jump(BlockId(1)),
            ),
            block(vec![], Terminator::Return(Some(l(0)))),
        ],
    );
    // `twice(a)`: `callee(a)`, one call.
    let twice = func(
        "twice",
        1,
        Some(I32),
        &[I32, I32],
        vec![block(
            vec![Inst::Call {
                func: FuncId(0),
                args: vec![l(0)],
                dst: Some(l(1)),
            }],
            Terminator::Return(Some(l(1))),
        )],
    );
    // `divide(a, b)`.
    let divide = func(
        "divide",
        2,
        Some(I32),
        &[I32, I32, I32],
        vec![block(
            vec![Inst::Binary {
                op: BinOp::Div,
                ty: I32,
                dst: l(2),
                a: l(0),
                b: l(1),
            }],
            Terminator::Return(Some(l(2))),
        )],
    );
    // `many()`: calls `callee` 49 times in a loop, one frame at a time.
    let many = func(
        "many",
        0,
        Some(I32),
        &[I32, I32, I32, Bool],
        vec![
            block(
                vec![
                    Inst::Const {
                        dst: l(0),
                        value: Value::I32(50),
                    },
                    Inst::Const {
                        dst: l(1),
                        value: Value::I32(1),
                    },
                ],
                Terminator::Jump(BlockId(1)),
            ),
            block(
                vec![
                    Inst::Call {
                        func: FuncId(0),
                        args: vec![l(0)],
                        dst: Some(l(2)),
                    },
                    Inst::Binary {
                        op: BinOp::Sub,
                        ty: I32,
                        dst: l(0),
                        a: l(0),
                        b: l(1),
                    },
                    Inst::Compare {
                        op: CmpOp::Gt,
                        ty: I32,
                        dst: l(3),
                        a: l(0),
                        b: l(1),
                    },
                ],
                Terminator::Branch {
                    cond: l(3),
                    then: BlockId(1),
                    otherwise: BlockId(2),
                },
            ),
            block(vec![], Terminator::Return(Some(l(2)))),
        ],
    );
    module(vec![callee(), count, twice, divide, many])
}

fn limits(steps: u64, memory: u64, depth: u32) -> Limits {
    Limits {
        steps,
        memory,
        depth,
        ..Limits::default()
    }
}

fn code(error: &AtlasError) -> String {
    error.code().to_string()
}

#[test]
fn default_limits_are_the_documented_ones() {
    assert_eq!(Limits::default(), limits(1_000_000, 1 << 20, 512));
    assert_eq!((FRAME_BYTES, SLOT_BYTES, CALL_COST), (32, 8, 5));
}

#[test]
fn steps_are_charged_per_block_exactly() {
    let program = Program::from_module(&count()).unwrap();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    for n in [0, 1, 10] {
        let outcome = machine
            .call("count", &[Value::I32(n)], Limits::default())
            .unwrap();
        assert_eq!(outcome.value, Some(Value::I32(0)));
        assert_eq!(outcome.steps, 4 * n as u64 + 7, "count({n})");
    }
    let outcome = machine
        .call("twice", &[Value::I32(21)], Limits::default())
        .unwrap();
    assert_eq!(outcome.value, Some(Value::I32(42)));
    assert_eq!(outcome.steps, u64::from(CALL_COST) + 1 + 2);
}

#[test]
fn the_step_budget_is_exact() {
    let program = Program::from_module(&count()).unwrap();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let args = [Value::I32(10)];
    let enough = machine
        .call("count", &args, limits(47, 1 << 20, 8))
        .unwrap();
    assert_eq!(enough.steps, 47);
    let error = machine
        .call("count", &args, limits(46, 1 << 20, 8))
        .unwrap_err();
    assert_eq!(code(&error), "ATL-SCR-0001");
    // The last block (return, 1 step) does not fit: everything before it was charged.
    assert_eq!(refusal_steps(&error), Some(46));
    assert!(error.to_string().contains("46") && error.to_string().contains("count"));
    let error = machine
        .call("count", &args, limits(0, 1 << 20, 8))
        .unwrap_err();
    assert_eq!(refusal_steps(&error), Some(0));
    assert_eq!(refusal_steps(&AtlasError::Internal(String::new())), None);
}

#[test]
fn depth_and_memory_limits_are_exact() {
    let program = Program::from_module(&count()).unwrap();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let args = [Value::I32(3)];
    let frame = FRAME_BYTES + 2 * SLOT_BYTES;
    assert!(machine
        .call("twice", &args, limits(100, 2 * frame, 2))
        .is_ok());
    let deep = machine
        .call("twice", &args, limits(100, 1 << 20, 1))
        .unwrap_err();
    assert_eq!(code(&deep), "ATL-SCR-0003");
    assert!(deep.to_string().contains("call depth"));
    assert_eq!(refusal_steps(&deep), Some(u64::from(CALL_COST) + 1));
    let none = machine
        .call("twice", &args, limits(100, 1 << 20, 0))
        .unwrap_err();
    assert_eq!(code(&none), "ATL-SCR-0003");
    let full = machine
        .call("twice", &args, limits(100, 2 * frame - 1, 2))
        .unwrap_err();
    assert_eq!(code(&full), "ATL-SCR-0003");
    assert!(full.to_string().contains("memory"));
    let first = machine
        .call("twice", &args, limits(100, frame - 1, 2))
        .unwrap_err();
    assert_eq!(code(&first), "ATL-SCR-0003");
    assert_eq!(refusal_steps(&first), Some(0));
    // A returned frame gives its memory back: 49 calls in a row fit in two frames.
    let many = FRAME_BYTES + 4 * SLOT_BYTES;
    let outcome = machine
        .call("many", &[], limits(10_000, many + frame, 2))
        .unwrap();
    assert_eq!(outcome.value, Some(Value::I32(4)));
}

#[test]
fn arithmetic_errors_and_wrong_entries_are_coded() {
    let program = Program::from_module(&count()).unwrap();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let error = machine
        .call("divide", &[Value::I32(1), Value::I32(0)], Limits::default())
        .unwrap_err();
    assert_eq!(code(&error), "ATL-SCR-0002");
    assert!(error.to_string().contains("division by zero"));
    assert_eq!(refusal_steps(&error), Some(2));
    let value = machine
        .call(
            "divide",
            &[Value::I32(-9), Value::I32(2)],
            Limits::default(),
        )
        .unwrap()
        .value;
    assert_eq!(value, Some(Value::I32(-4)));
    for (name, args) in [
        ("nothing", vec![]),
        ("divide", vec![Value::I32(1)]),
        ("divide", vec![Value::I32(1), Value::I64(1)]),
        ("divide", vec![Value::I64(1), Value::I32(1)]),
    ] {
        let error = machine.call(name, &args, Limits::default()).unwrap_err();
        assert_eq!(code(&error), "ATL-SCR-0021", "{name}{args:?}");
    }
}

#[test]
fn the_initialiser_runs_and_globals_are_readable() {
    let program = Program::from_module(&every_instruction()).unwrap();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    assert_eq!(machine.global("g"), Some(Value::I32(7)));
    assert_eq!(machine.global("missing"), None);
    let outcome = machine
        .call("all", &[Value::I64(3)], Limits::default())
        .unwrap();
    // g was 7; callee(7) = 14 is stored; 7 != 14.
    assert_eq!(outcome.value, Some(Value::Bool(true)));
    assert_eq!(machine.global("g"), Some(Value::I32(14)));
    let noop = machine.call("noop", &[], Limits::default()).unwrap();
    assert_eq!(noop.value, None);
    assert_eq!(noop.steps, 1);
    let error = Machine::new(&program, limits(1, 1 << 20, 8)).unwrap_err();
    assert_eq!(
        code(&error),
        "ATL-SCR-0001",
        "the initialiser has a budget too"
    );
    let module = Module {
        globals: vec![],
        ..module(vec![callee()])
    };
    let plain = Program::from_module(&module).unwrap();
    assert!(
        Machine::new(&plain, limits(0, 0, 0)).is_ok(),
        "no initialiser, nothing runs"
    );
}

#[test]
fn numbers_go_in_and_out_of_the_variables_by_slot() {
    let global = |name: &str, ty| atlas_lang::ir::Global {
        name: name.to_owned(),
        ty,
    };
    let module = Module {
        globals: vec![
            global("wide", Type::F64),
            global("label", Type::Str),
            global("narrow", Type::F32),
            global("on", Type::Bool),
        ],
        init: None,
        ..module(vec![callee()])
    };
    let program = Program::from_module(&module).unwrap();
    assert!(program.slot("label").is_none(), "a text is no number");
    assert!(program.slot("missing").is_none());
    let slots = ["on", "wide", "narrow"].map(|name| program.slot(name).unwrap());
    assert_eq!(
        slots.map(crate::Slot::ty),
        [Type::Bool, Type::F64, Type::F32]
    );
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let [on, wide, narrow] = slots;
    machine.put_number(on, 1);
    machine.put_number(wide, 2.5_f64.to_bits());
    machine.put_number(narrow, u64::from(0.5_f32.to_bits()));
    assert_eq!(machine.global("on"), Some(Value::Bool(true)));
    assert_eq!(machine.global("wide"), Some(Value::F64(2.5)));
    assert_eq!(machine.global("narrow"), Some(Value::F32(0.5)));
    assert_eq!(machine.global("label"), Some(Value::Str("".into())));
    assert_eq!(machine.number(on), Some(1));
    assert_eq!(machine.number(wide), Some(2.5_f64.to_bits()));
    // Every NaN that comes out is the one NaN.
    machine.put_number(wide, 0xFFF8_0000_0000_1234);
    machine.put_number(narrow, 0xFFC0_1234);
    let one = atlas_math::one_nan_bits(f64::NAN);
    assert_eq!(machine.number(wide), Some(one));
    let one = u64::from(atlas_math::one_nan_bits_f32(f32::NAN));
    assert_eq!(machine.number(narrow), Some(one));
}
