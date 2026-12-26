//! Host calls: imports linked by a host, checked by the verifier, kept in the byte form; the
//! module variables kept between machines.

use atlas_core::{AtlasError, Result};
use atlas_lang::ir::{BlockId, FuncId, Import, ImportId, Inst, Module, Terminator};
use atlas_lang::{BinOp, CmpOp, Type, Value};

use crate::machine::{refusal_steps, Host, Limits, Machine};
use crate::program::{Program, HOST_COST};
use crate::verify_tests::{block, func, l, module};

fn import(name: &str, params: &[Type], ret: Option<Type>) -> Import {
    Import {
        name: name.to_owned(),
        params: params.to_vec(),
        ret,
    }
}

/// `scale() -> f64`: `get(x) * k` written back through `set`, returns the new value. Imports:
/// 0 `get() -> f64`, 1 `set(f64)`, 2 `k(i32) -> f64`.
fn scaled() -> Module {
    use Type::{F64, I32};
    let scale = func(
        "scale",
        0,
        Some(F64),
        &[F64, I32, F64, F64],
        vec![block(
            vec![
                Inst::Host {
                    import: ImportId(0),
                    args: vec![],
                    dst: Some(l(0)),
                },
                Inst::Const {
                    dst: l(1),
                    value: Value::I32(3),
                },
                Inst::Host {
                    import: ImportId(2),
                    args: vec![l(1)],
                    dst: Some(l(2)),
                },
                Inst::Binary {
                    op: BinOp::Mul,
                    ty: F64,
                    dst: l(3),
                    a: l(0),
                    b: l(2),
                },
                Inst::Host {
                    import: ImportId(1),
                    args: vec![l(3)],
                    dst: None,
                },
            ],
            Terminator::Return(Some(l(3))),
        )],
    );
    Module {
        imports: vec![
            import("get", &[], Some(F64)),
            import("set", &[F64], None),
            import("k", &[I32], Some(F64)),
        ],
        ..module(vec![scale])
    }
}

/// A host over one field: what it was called with, in order.
#[derive(Default)]
struct Field {
    value: f64,
    calls: Vec<(usize, Vec<Value>)>,
}

impl Host for Field {
    fn call(&mut self, index: usize, args: &[Value]) -> Result<Option<Value>> {
        self.calls.push((index, args.to_vec()));
        match (index, args) {
            (0, []) => Ok(Some(Value::F64(self.value))),
            (1, [Value::F64(v)]) => {
                self.value = *v;
                Ok(None)
            }
            (2, [Value::I32(k)]) => Ok(Some(Value::F64(f64::from(*k) * 0.5))),
            _ => Err(AtlasError::InvalidArgument("unexpected call".to_owned())),
        }
    }
}

#[test]
fn host_calls_pass_arguments_and_results_in_order() {
    let program = Program::from_module(&scaled()).unwrap();
    let names: Vec<&str> = program.imports().iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["get", "set", "k"]);
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let mut host = Field {
        value: 4.0,
        ..Field::default()
    };
    let outcome = machine
        .call_with("scale", &[], Limits::default(), &mut host)
        .unwrap();
    assert_eq!(outcome.value, Some(Value::F64(6.0)));
    assert_eq!(host.value.to_bits(), 6.0_f64.to_bits());
    assert_eq!(
        host.calls,
        [
            (0, vec![]),
            (2, vec![Value::I32(3)]),
            (1, vec![Value::F64(6.0)])
        ]
    );
    // One block: three host calls and three simple instructions.
    assert_eq!(outcome.steps, u64::from(3 * HOST_COST + 3));
}

/// The host writes them to a component, and the caller keeps the result.
#[test]
fn a_nan_given_to_the_host_or_the_caller_has_one_pattern() {
    let program = Program::from_module(&scaled()).unwrap();
    for made in [f64::INFINITY * 0.0, f64::from_bits(0xfff8_0000_0000_0007)] {
        let mut machine = Machine::new(&program, Limits::default()).unwrap();
        let mut host = Field {
            value: made,
            ..Field::default()
        };
        let outcome = machine
            .call_with("scale", &[], Limits::default(), &mut host)
            .unwrap();
        assert_eq!(host.value.to_bits(), 0x7ff8_0000_0000_0000);
        let bits = outcome.value.map(|v| v.to_bits());
        assert_eq!(bits, Some(0x7ff8_0000_0000_0000));
    }
}

#[test]
fn a_narrow_nan_and_a_number_near_it_leave_the_machine_as_they_should() {
    use Type::F32;
    let give = func(
        "give",
        1,
        Some(F32),
        &[F32],
        vec![block(vec![], Terminator::Return(Some(l(0))))],
    );
    let program = Program::from_module(&module(vec![give])).unwrap();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    for (given, wanted) in [
        (0xffc0_0007, 0x7fc0_0000),
        (0x7f80_0001, 0x7fc0_0000),
        (0xff80_0000, 0xff80_0000),
        (0x8000_0000, 0x8000_0000),
        (0x3f80_0000, 0x3f80_0000),
    ] {
        let args = [Value::F32(f32::from_bits(given))];
        let outcome = machine.call("give", &args, Limits::default()).unwrap();
        assert_eq!(
            outcome.value.map(|v| v.to_bits()),
            Some(wanted),
            "{given:x}"
        );
    }
}

#[test]
fn a_call_without_a_host_is_refused_naming_the_import() {
    let program = Program::from_module(&scaled()).unwrap();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let error = machine.call("scale", &[], Limits::default()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SCR-0077");
    assert!(error.to_string().contains("calls get,"), "{error}");
}

/// A host that refuses everything with a coded error.
struct Refusing;

impl Host for Refusing {
    fn call(&mut self, _index: usize, _args: &[Value]) -> Result<Option<Value>> {
        Err(atlas_core::err!(
            crate::errors::ARITHMETIC,
            function = "host",
            what = "no"
        ))
    }
}

/// A host whose results do not match the declared types.
struct Lying;

impl Host for Lying {
    fn call(&mut self, index: usize, _args: &[Value]) -> Result<Option<Value>> {
        Ok(if index == 0 {
            Some(Value::I32(1))
        } else {
            None
        })
    }
}

/// A host that gives a value to a `void` import.
struct Talkative;

impl Host for Talkative {
    fn call(&mut self, _index: usize, _args: &[Value]) -> Result<Option<Value>> {
        Ok(Some(Value::F64(1.0)))
    }
}

#[test]
fn host_refusals_and_wrong_results_stop_the_call() {
    let program = Program::from_module(&scaled()).unwrap();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let limits = Limits::default();
    let error = machine
        .call_with("scale", &[], limits, &mut Refusing)
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SCR-0002");
    assert_eq!(refusal_steps(&error), Some(u64::from(3 * HOST_COST + 3)));
    let error = machine
        .call_with("scale", &[], limits, &mut Lying)
        .unwrap_err();
    assert!(matches!(error, AtlasError::Internal(_)), "{error}");
    assert!(error.to_string().contains("for get"), "{error}");
    // `get` and `k` answer, then `set` is given a value back.
    let error = machine
        .call_with("scale", &[], limits, &mut Talkative)
        .unwrap_err();
    assert!(error.to_string().contains("for set"), "{error}");
}

#[test]
fn the_verifier_checks_host_calls_against_their_imports() {
    use Type::{F64, I32};
    let with = |inst: Inst, locals: &[Type]| Module {
        imports: vec![import("get", &[], Some(F64)), import("set", &[F64], None)],
        ..module(vec![func(
            "f",
            0,
            None,
            locals,
            vec![block(vec![inst], Terminator::Return(None))],
        )])
    };
    let code = |m: Module| {
        Program::from_module(&m).map_or_else(|e| e.code().to_string(), |_| "accepted".to_owned())
    };
    let host = |import: u32, args: Vec<u32>, dst: Option<u32>| Inst::Host {
        import: ImportId(import),
        args: args.into_iter().map(l).collect(),
        dst: dst.map(l),
    };
    let cases = [
        (
            "accepted get",
            host(0, vec![], Some(0)),
            &[F64][..],
            "accepted",
        ),
        ("accepted set", host(1, vec![0], None), &[F64], "accepted"),
        (
            "import out of range",
            host(2, vec![], None),
            &[F64],
            "ATL-SCR-0070",
        ),
        (
            "result of the wrong type",
            host(0, vec![], Some(0)),
            &[I32],
            "ATL-SCR-0076",
        ),
        (
            "result of a void import",
            host(1, vec![0], Some(0)),
            &[F64],
            "ATL-SCR-0076",
        ),
        (
            "no result register",
            host(0, vec![], None),
            &[F64],
            "ATL-SCR-0076",
        ),
        (
            "too few arguments",
            host(1, vec![], None),
            &[F64],
            "ATL-SCR-0076",
        ),
        (
            "too many arguments",
            host(0, vec![0], Some(0)),
            &[F64],
            "ATL-SCR-0076",
        ),
        (
            "argument of the wrong type",
            host(1, vec![0], None),
            &[I32],
            "ATL-SCR-0076",
        ),
        (
            "argument out of range",
            host(1, vec![4], None),
            &[F64],
            "ATL-SCR-0070",
        ),
    ];
    for (what, inst, locals, expected) in cases {
        assert_eq!(code(with(inst, locals)), expected, "{what}");
    }
}

#[test]
fn imports_survive_the_byte_form_and_damage_is_refused() {
    let program = Program::from_module(&scaled()).unwrap();
    let bytes = program.to_bytes();
    let again = Program::from_bytes(&bytes).unwrap();
    assert_eq!(again, program);
    assert_eq!(again.imports(), program.imports());
    // The type code of the first import's result (after "ATVM", the version, the global `g`,
    // the import count, the name "get" and its parameter count).
    let at = 4 + 2 + 4 + (2 + 1 + 1) + 4 + (2 + 3) + 2;
    assert_eq!(bytes[at], Type::F64.code());
    let mut damaged = bytes.clone();
    damaged[at] = 0x7F;
    let error = Program::from_bytes(&damaged).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SCR-0079");
    assert!(error.to_string().contains("unknown result type"), "{error}");
    let mut parameter = bytes.clone();
    // The second import "set" takes one f64: its parameter type code.
    let set = at + 1 + 2 + 3 + 2;
    assert_eq!(parameter[set], Type::F64.code());
    parameter[set] = 0x7F;
    assert_eq!(
        Program::from_bytes(&parameter)
            .unwrap_err()
            .code()
            .to_string(),
        "ATL-SCR-0079"
    );
}

/// `bump() -> i32`: adds one to the module variable `g` and returns it.
fn bump() -> Module {
    use Type::{Bool, I32};
    let bump = func(
        "bump",
        0,
        Some(I32),
        &[I32, I32, Bool],
        vec![
            block(
                vec![
                    Inst::Load {
                        dst: l(0),
                        global: atlas_lang::ir::GlobalId(0),
                    },
                    Inst::Const {
                        dst: l(1),
                        value: Value::I32(1),
                    },
                    Inst::Binary {
                        op: BinOp::Add,
                        ty: I32,
                        dst: l(0),
                        a: l(0),
                        b: l(1),
                    },
                    Inst::Store {
                        global: atlas_lang::ir::GlobalId(0),
                        src: l(0),
                    },
                    Inst::Compare {
                        op: CmpOp::Gt,
                        ty: I32,
                        dst: l(2),
                        a: l(0),
                        b: l(1),
                    },
                ],
                Terminator::Branch {
                    cond: l(2),
                    then: BlockId(1),
                    otherwise: BlockId(1),
                },
            ),
            block(vec![], Terminator::Return(Some(l(0)))),
        ],
    );
    module(vec![bump])
}

#[test]
fn module_variables_carry_from_one_machine_to_the_next() {
    let program = Program::from_module(&bump()).unwrap();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    machine.call("bump", &[], Limits::default()).unwrap();
    machine.call("bump", &[], Limits::default()).unwrap();
    let globals = machine.into_globals();
    let mut next = Machine::with_globals(&program, globals.clone()).unwrap();
    assert_eq!(next.global("g"), Some(Value::I32(2)));
    let outcome = next.call("bump", &[], Limits::default()).unwrap();
    assert_eq!(outcome.value, Some(Value::I32(3)));
    let other = Program::from_module(&Module {
        globals: vec![],
        ..scaled()
    })
    .unwrap();
    let error = Machine::with_globals(&other, globals).unwrap_err();
    assert!(matches!(error, AtlasError::InvalidArgument(_)), "{error}");
    assert!(error
        .to_string()
        .contains("1 module variables given, the program has 0"));
}

/// A host that answers from a list, one answer a call, and counts the calls.
struct Script {
    answers: Vec<Result<Option<Value>>>,
    calls: Vec<(usize, Vec<Value>)>,
}

impl Script {
    fn new(mut answers: Vec<Result<Option<Value>>>) -> Self {
        answers.reverse();
        Self {
            answers,
            calls: Vec::new(),
        }
    }
}

impl Host for Script {
    fn call(&mut self, index: usize, args: &[Value]) -> Result<Option<Value>> {
        self.calls.push((index, args.to_vec()));
        self.answers.pop().unwrap()
    }
}

fn host_inst(import: u32, args: &[u32], dst: Option<u32>) -> Inst {
    Inst::Host {
        import: ImportId(import),
        args: args.iter().map(|&a| l(a)).collect(),
        dst: dst.map(l),
    }
}

/// `outer() -> f64` gives `inner() + get()`; `inner` gives `k(3)`. Three blocks in `outer`, so that the budget can end between host calls.
fn nested() -> Module {
    use Type::{F64, I32};
    let outer = func(
        "outer",
        0,
        Some(F64),
        &[F64, F64, F64],
        vec![
            block(
                vec![Inst::Call {
                    func: FuncId(1),
                    args: vec![],
                    dst: Some(l(0)),
                }],
                Terminator::Jump(BlockId(1)),
            ),
            block(
                vec![host_inst(0, &[], Some(1))],
                Terminator::Jump(BlockId(2)),
            ),
            block(
                vec![
                    Inst::Binary {
                        op: BinOp::Add,
                        ty: F64,
                        dst: l(2),
                        a: l(0),
                        b: l(1),
                    },
                    host_inst(1, &[2], None),
                ],
                Terminator::Return(Some(l(2))),
            ),
        ],
    );
    let inner = func(
        "inner",
        0,
        Some(F64),
        &[I32, F64],
        vec![block(
            vec![
                Inst::Const {
                    dst: l(0),
                    value: Value::I32(3),
                },
                host_inst(2, &[0], Some(1)),
            ],
            Terminator::Return(Some(l(1))),
        )],
    );
    Module {
        imports: scaled().imports,
        ..module(vec![outer, inner])
    }
}

/// What the budget lets `nested` do: the steps charged before each block, and the host calls
/// made by then.
#[test]
fn the_step_budget_ends_a_call_before_the_block_that_does_not_fit() {
    let program = Program::from_module(&nested()).unwrap();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let host = u64::from(HOST_COST);
    // outer 0: call, jump; inner: const, host, return; outer 1: host, jump; outer 2: add, host,
    // return.
    let blocks = [
        (u64::from(crate::program::CALL_COST) + 1, 0, "outer"),
        (host + 2, 0, "inner"),
        (host + 1, 1, "outer"),
        (host + 2, 2, "outer"),
    ];
    let total: u64 = blocks.iter().map(|(cost, ..)| cost).sum();
    for steps in 0..=total {
        let mut answers = Script::new(vec![
            Ok(Some(Value::F64(1.5))),
            Ok(Some(Value::F64(4.0))),
            Ok(None),
        ]);
        let limits = Limits {
            steps,
            ..Limits::default()
        };
        let result = machine.call_with("outer", &[], limits, &mut answers);
        let mut charged = 0;
        let stopped = blocks.iter().find(|(cost, ..)| {
            let fits = charged + cost <= steps;
            charged += if fits { *cost } else { 0 };
            !fits
        });
        if let Some((_, calls, function)) = stopped {
            let error = result.unwrap_err();
            assert_eq!(error.code().to_string(), "ATL-SCR-0001", "{steps}");
            assert_eq!(refusal_steps(&error), Some(charged), "{steps}");
            assert_eq!(answers.calls.len(), *calls, "{steps}");
            assert!(error.to_string().contains(function), "{steps}: {error}");
        } else {
            let outcome = result.unwrap();
            assert_eq!(
                (outcome.value, outcome.steps),
                (Some(Value::F64(5.5)), total)
            );
            assert_eq!(
                answers.calls,
                [
                    (2, vec![Value::I32(3)]),
                    (0, vec![]),
                    (1, vec![Value::F64(5.5)])
                ]
            );
        }
    }
}

#[test]
fn a_host_error_in_a_nested_call_stops_there_and_leaves_the_machine_usable() {
    let program = Program::from_module(&nested()).unwrap();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let plain = || Err(AtlasError::InvalidArgument("no such field".to_owned()));
    let value = |v| Ok(Some(Value::F64(v)));
    // The refusal of each of the three host calls, with the calls made by then. An error without
    // a code keeps its text: there is no context to add the steps to.
    let answers = [
        vec![plain()],
        vec![value(1.0), plain()],
        vec![value(1.0), value(2.0), plain()],
    ];
    for (before, answers) in answers.into_iter().enumerate() {
        let mut host = Script::new(answers);
        let error = machine
            .call_with("outer", &[], Limits::default(), &mut host)
            .unwrap_err();
        assert!(matches!(&error, AtlasError::InvalidArgument(t) if t == "no such field"));
        assert_eq!(host.calls.len(), before + 1);
        let mut host = Script::new(vec![value(1.0), value(2.0), Ok(None)]);
        let outcome = machine
            .call_with("outer", &[], Limits::default(), &mut host)
            .unwrap();
        assert_eq!(outcome.value, Some(Value::F64(3.0)));
    }
}

#[test]
fn each_wrong_result_of_a_host_names_what_it_gave_and_what_was_declared() {
    let program = Program::from_module(&nested()).unwrap();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let mut wrong = |answers: Vec<Option<Value>>| {
        let mut host = Script::new(answers.into_iter().map(Ok).collect());
        let limits = Limits::default();
        let error = machine.call_with("outer", &[], limits, &mut host);
        error.unwrap_err().to_string()
    };
    let one = Some(Value::F64(1.0));
    for (answers, text) in [
        (vec![None], "the host gave None for k, declared Some(F64)"),
        (
            vec![Some(Value::U64(1))],
            "the host gave Some(U64(1)) for k, declared Some(F64)",
        ),
        (
            vec![one.clone(), Some(Value::F32(1.0))],
            "the host gave Some(F32(1.0)) for get, declared Some(F64)",
        ),
        (
            vec![one.clone(), one.clone(), one],
            "the host gave Some(F64(1.0)) for set, declared None",
        ),
    ] {
        let error = wrong(answers);
        assert!(error.contains(text), "{error}");
    }
}

/// Every type and more arguments than a call usually has, in order, and each type as a result.
#[test]
fn host_calls_carry_every_type_both_ways() {
    let values = [
        Value::Bool(true),
        Value::I32(-7),
        Value::I64(i64::MIN),
        Value::U32(u32::MAX),
        Value::U64(u64::MAX),
        Value::F32(-0.5),
        Value::F64(f64::MAX),
    ];
    let types: Vec<Type> = values.iter().map(Value::ty).collect();
    let args: Vec<u32> = (0..7).collect();
    for value in values.clone() {
        let params = u32::try_from(types.len()).unwrap();
        let mut locals = types.clone();
        locals.push(value.ty());
        let f = func(
            "f",
            params,
            Some(value.ty()),
            &locals,
            vec![block(
                vec![host_inst(0, &args, Some(params))],
                Terminator::Return(Some(l(params))),
            )],
        );
        let program = Program::from_module(&Module {
            imports: vec![import("mix", &types, Some(value.ty()))],
            ..module(vec![f])
        })
        .unwrap();
        let mut machine = Machine::new(&program, Limits::default()).unwrap();
        let mut host = Script::new(vec![Ok(Some(value.clone()))]);
        let outcome = machine
            .call_with("f", &values, Limits::default(), &mut host)
            .unwrap();
        assert_eq!(outcome.value, Some(value));
        assert_eq!(host.calls, [(0, values.to_vec())]);
    }
}
