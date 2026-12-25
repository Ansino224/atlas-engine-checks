use atlas_core::Result;
use atlas_lang::ir::{
    Block, BlockId, FuncId, Function, Global, GlobalId, Inst, Local, LocalInfo, Module, Terminator,
};
use atlas_lang::{BinOp, CmpOp, Type, UnOp, Value};

use crate::program::{Code, Instr, Program};
use crate::verify::block_costs;

pub(crate) fn l(i: u32) -> Local {
    Local(i)
}

pub(crate) fn func(
    name: &str,
    params: u32,
    ret: Option<Type>,
    locals: &[Type],
    blocks: Vec<Block>,
) -> Function {
    Function {
        name: name.to_owned(),
        params,
        ret,
        locals: locals.iter().map(|&t| LocalInfo::temp(t)).collect(),
        blocks,
    }
}

pub(crate) fn block(insts: Vec<Inst>, term: Terminator) -> Block {
    Block {
        insts,
        marks: vec![],
        term,
    }
}

pub(crate) fn module(functions: Vec<Function>) -> Module {
    Module {
        globals: vec![Global {
            name: "g".to_owned(),
            ty: Type::I32,
        }],
        imports: vec![],
        functions,
        init: None,
    }
}

fn code(result: Result<Program>) -> String {
    result.map_or_else(|e| e.code().to_string(), |_| "accepted".to_owned())
}

/// `callee(a: i32) -> i32` returns `a + a`.
pub(crate) fn callee() -> Function {
    func(
        "callee",
        1,
        Some(Type::I32),
        &[Type::I32, Type::I32],
        vec![block(
            vec![Inst::Binary {
                op: BinOp::Add,
                ty: Type::I32,
                dst: l(1),
                a: l(0),
                b: l(0),
            }],
            Terminator::Return(Some(l(1))),
        )],
    )
}

/// A module that uses every instruction.
#[expect(
    clippy::too_many_lines,
    reason = "a table of IR built by hand, one entry per case"
)]
pub(crate) fn every_instruction() -> Module {
    use Type::{Bool, F64, I32, I64};
    let noop = func(
        "noop",
        0,
        None,
        &[],
        vec![block(vec![], Terminator::Return(None))],
    );
    let all = func(
        "all",
        1,
        Some(Bool),
        &[I64, I64, F64, Bool, I32, I32, Bool],
        vec![
            block(
                vec![
                    Inst::Const {
                        dst: l(1),
                        value: Value::I64(2),
                    },
                    Inst::Copy {
                        dst: l(1),
                        src: l(1),
                    },
                    Inst::Unary {
                        op: UnOp::Neg,
                        ty: I64,
                        dst: l(1),
                        src: l(1),
                    },
                    Inst::Binary {
                        op: BinOp::Mul,
                        ty: I64,
                        dst: l(1),
                        a: l(0),
                        b: l(1),
                    },
                    Inst::Convert {
                        from: I64,
                        to: F64,
                        dst: l(2),
                        src: l(1),
                    },
                    Inst::Compare {
                        op: CmpOp::Lt,
                        ty: F64,
                        dst: l(3),
                        a: l(2),
                        b: l(2),
                    },
                    Inst::Load {
                        dst: l(4),
                        global: GlobalId(0),
                    },
                    Inst::Call {
                        func: FuncId(0),
                        args: vec![l(4)],
                        dst: Some(l(5)),
                    },
                    Inst::Call {
                        func: FuncId(1),
                        args: vec![],
                        dst: None,
                    },
                    Inst::Store {
                        global: GlobalId(0),
                        src: l(5),
                    },
                ],
                Terminator::Branch {
                    cond: l(3),
                    then: BlockId(1),
                    otherwise: BlockId(2),
                },
            ),
            block(vec![], Terminator::Jump(BlockId(2))),
            block(
                vec![Inst::Compare {
                    op: CmpOp::Ne,
                    ty: I32,
                    dst: l(6),
                    a: l(4),
                    b: l(5),
                }],
                Terminator::Return(Some(l(6))),
            ),
        ],
    );
    let init = func(
        "$init",
        0,
        None,
        &[I32],
        vec![block(
            vec![
                Inst::Const {
                    dst: l(0),
                    value: Value::I32(7),
                },
                Inst::Store {
                    global: GlobalId(0),
                    src: l(0),
                },
            ],
            Terminator::Return(None),
        )],
    );
    Module {
        init: Some(FuncId(3)),
        ..module(vec![callee(), noop, all, init])
    }
}

#[test]
fn a_well_formed_module_is_accepted_and_round_trips() {
    let program = Program::from_module(&every_instruction()).unwrap();
    let bytes = program.to_bytes();
    let again = Program::from_bytes(&bytes).unwrap();
    assert_eq!(again, program);
    assert_eq!(again.to_bytes(), bytes);
    let names: Vec<&str> = program.function_names().collect();
    assert_eq!(names, ["callee", "noop", "all", "$init"]);
    assert_eq!(
        program.signature("all"),
        Some((vec![Type::I64], Some(Type::Bool)))
    );
    assert_eq!(program.signature("noop"), Some((vec![], None)));
    assert_eq!(program.signature("missing"), None);
}

/// One function `f` with the given locals and one block, next to `callee`.
fn one(ret: Option<Type>, locals: &[Type], insts: Vec<Inst>, term: Terminator) -> Module {
    module(vec![
        callee(),
        func("f", 0, ret, locals, vec![block(insts, term)]),
    ])
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "a table of IR built by hand, one entry per case"
)]
fn ill_formed_modules_are_refused_with_their_codes() {
    use Type::{Bool, F64, I32, I64};
    let ret = Terminator::Return(None);
    let cases: Vec<(&str, Module, &str)> = vec![
        (
            "local out of range",
            one(
                None,
                &[I32],
                vec![Inst::Copy {
                    dst: l(5),
                    src: l(0),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0070",
        ),
        (
            "more parameters than locals",
            module(vec![func(
                "f",
                3,
                None,
                &[I32],
                vec![block(vec![], ret.clone())],
            )]),
            "ATL-SCR-0070",
        ),
        (
            "jump to no block",
            one(None, &[], vec![], Terminator::Jump(BlockId(4))),
            "ATL-SCR-0072",
        ),
        (
            "branch to no block",
            one(
                None,
                &[Bool],
                vec![],
                Terminator::Branch {
                    cond: l(0),
                    then: BlockId(0),
                    otherwise: BlockId(9),
                },
            ),
            "ATL-SCR-0072",
        ),
        (
            "constant of another type",
            one(
                None,
                &[I32],
                vec![Inst::Const {
                    dst: l(0),
                    value: Value::I64(1),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0071",
        ),
        (
            "constant into no local",
            one(
                None,
                &[],
                vec![Inst::Const {
                    dst: l(0),
                    value: Value::I32(1),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0071",
        ),
        (
            "copy across types",
            one(
                None,
                &[I32, I64],
                vec![Inst::Copy {
                    dst: l(0),
                    src: l(1),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0071",
        ),
        (
            "binary operand type",
            one(
                None,
                &[I32, I64],
                vec![Inst::Binary {
                    op: BinOp::Add,
                    ty: I32,
                    dst: l(0),
                    a: l(0),
                    b: l(1),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0071",
        ),
        (
            "binary result type",
            one(
                None,
                &[I32, I64],
                vec![Inst::Binary {
                    op: BinOp::Add,
                    ty: I32,
                    dst: l(1),
                    a: l(0),
                    b: l(0),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0071",
        ),
        (
            "power of an f32",
            one(
                None,
                &[Type::F32],
                vec![Inst::Binary {
                    op: BinOp::Pow,
                    ty: Type::F32,
                    dst: l(0),
                    a: l(0),
                    b: l(0),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0071",
        ),
        (
            "whole power of an integer",
            one(
                None,
                &[I32],
                vec![Inst::Binary {
                    op: BinOp::PowInt,
                    ty: I32,
                    dst: l(0),
                    a: l(0),
                    b: l(0),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0071",
        ),
        (
            "unary on bool",
            one(
                None,
                &[Bool],
                vec![Inst::Unary {
                    op: UnOp::Neg,
                    ty: Bool,
                    dst: l(0),
                    src: l(0),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0071",
        ),
        (
            "unary operand type",
            one(
                None,
                &[I32, I64],
                vec![Inst::Unary {
                    op: UnOp::Neg,
                    ty: I32,
                    dst: l(0),
                    src: l(1),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0071",
        ),
        (
            "order on bool",
            one(
                None,
                &[Bool],
                vec![Inst::Compare {
                    op: CmpOp::Lt,
                    ty: Bool,
                    dst: l(0),
                    a: l(0),
                    b: l(0),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0071",
        ),
        (
            "comparison into a number",
            one(
                None,
                &[I32],
                vec![Inst::Compare {
                    op: CmpOp::Eq,
                    ty: I32,
                    dst: l(0),
                    a: l(0),
                    b: l(0),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0071",
        ),
        (
            "comparison operand type",
            one(
                None,
                &[I32, Bool, I64],
                vec![Inst::Compare {
                    op: CmpOp::Eq,
                    ty: I32,
                    dst: l(1),
                    a: l(0),
                    b: l(2),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0071",
        ),
        (
            "bool to number",
            one(
                None,
                &[Bool, I32],
                vec![Inst::Convert {
                    from: Bool,
                    to: I32,
                    dst: l(1),
                    src: l(0),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0071",
        ),
        (
            "number to bool",
            one(
                None,
                &[I32, Bool],
                vec![Inst::Convert {
                    from: I32,
                    to: Bool,
                    dst: l(1),
                    src: l(0),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0071",
        ),
        (
            "conversion source type",
            one(
                None,
                &[I64, F64],
                vec![Inst::Convert {
                    from: I32,
                    to: F64,
                    dst: l(1),
                    src: l(0),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0071",
        ),
        (
            "conversion destination type",
            one(
                None,
                &[I32, F64],
                vec![Inst::Convert {
                    from: I32,
                    to: I64,
                    dst: l(1),
                    src: l(0),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0071",
        ),
        (
            "global out of range",
            one(
                None,
                &[I32],
                vec![Inst::Load {
                    dst: l(0),
                    global: GlobalId(3),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0070",
        ),
        (
            "load type",
            one(
                None,
                &[I64],
                vec![Inst::Load {
                    dst: l(0),
                    global: GlobalId(0),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0071",
        ),
        (
            "store type",
            one(
                None,
                &[I64],
                vec![Inst::Store {
                    global: GlobalId(0),
                    src: l(0),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0071",
        ),
        (
            "store out of range",
            one(
                None,
                &[I32],
                vec![Inst::Store {
                    global: GlobalId(1),
                    src: l(0),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0070",
        ),
        (
            "branch on a number",
            one(
                None,
                &[I32],
                vec![],
                Terminator::Branch {
                    cond: l(0),
                    then: BlockId(0),
                    otherwise: BlockId(0),
                },
            ),
            "ATL-SCR-0071",
        ),
        (
            "call of no function",
            one(
                None,
                &[],
                vec![Inst::Call {
                    func: FuncId(7),
                    args: vec![],
                    dst: None,
                }],
                ret.clone(),
            ),
            "ATL-SCR-0070",
        ),
        (
            "call argument count",
            one(
                None,
                &[I32],
                vec![Inst::Call {
                    func: FuncId(0),
                    args: vec![],
                    dst: Some(l(0)),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0076",
        ),
        (
            "call argument type",
            one(
                None,
                &[I64, I32],
                vec![Inst::Call {
                    func: FuncId(0),
                    args: vec![l(0)],
                    dst: Some(l(1)),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0076",
        ),
        (
            "call result type",
            one(
                None,
                &[I32, I64],
                vec![Inst::Call {
                    func: FuncId(0),
                    args: vec![l(0)],
                    dst: Some(l(1)),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0076",
        ),
        (
            "call result dropped",
            one(
                None,
                &[I32],
                vec![Inst::Call {
                    func: FuncId(0),
                    args: vec![l(0)],
                    dst: None,
                }],
                ret.clone(),
            ),
            "ATL-SCR-0076",
        ),
        (
            "void call with a result",
            one(
                None,
                &[I32],
                vec![Inst::Call {
                    func: FuncId(1),
                    args: vec![],
                    dst: Some(l(0)),
                }],
                ret.clone(),
            ),
            "ATL-SCR-0076",
        ),
        (
            "return a value from void",
            one(None, &[I32], vec![], Terminator::Return(Some(l(0)))),
            "ATL-SCR-0076",
        ),
        (
            "return nothing",
            one(Some(I32), &[], vec![], ret.clone()),
            "ATL-SCR-0076",
        ),
        (
            "return another type",
            one(Some(I32), &[I64], vec![], Terminator::Return(Some(l(0)))),
            "ATL-SCR-0076",
        ),
        (
            "return out of range",
            one(Some(I32), &[], vec![], Terminator::Return(Some(l(2)))),
            "ATL-SCR-0070",
        ),
        (
            "initialiser out of range",
            Module {
                init: Some(FuncId(9)),
                ..module(vec![callee()])
            },
            "ATL-SCR-0070",
        ),
        (
            "initialiser with a parameter",
            Module {
                init: Some(FuncId(0)),
                ..module(vec![callee()])
            },
            "ATL-SCR-0076",
        ),
        (
            "initialiser with a result",
            Module {
                init: Some(FuncId(1)),
                ..one(Some(I32), &[I32], vec![], Terminator::Return(Some(l(0))))
            },
            "ATL-SCR-0076",
        ),
    ];
    for (what, module, expected) in cases {
        assert_eq!(code(Program::from_module(&module)), expected, "{what}");
    }
    let void_ok = one(None, &[], vec![], ret);
    assert_eq!(code(Program::from_module(&void_ok)), "accepted");
    let bad_jump = one(None, &[], vec![], Terminator::Jump(BlockId(4)));
    let message = Program::from_module(&bad_jump).unwrap_err().to_string();
    assert!(message.contains("in f, instruction 0"), "{message}");
    let bad_type = one(
        None,
        &[I32, I64],
        vec![Inst::Copy {
            dst: l(0),
            src: l(1),
        }],
        Terminator::Return(None),
    );
    let message = Program::from_module(&bad_type).unwrap_err().to_string();
    assert!(message.contains("in f, instruction 0"), "{message}");
}

fn raw(regs: Vec<Type>, instrs: Vec<Instr>) -> Result<Program> {
    let code = Code {
        name: "raw".to_owned(),
        params: 0,
        ret: None,
        regs,
        instrs,
        costs: Vec::new(),
        lines: Vec::new(),
    };
    Program::verified(Vec::new(), Vec::new(), Vec::new(), vec![code], None)
}

#[test]
fn raw_bytecode_refusals() {
    let ret = Instr::Ret { src: None };
    assert_eq!(code(raw(vec![], vec![])), "ATL-SCR-0072", "no instruction");
    assert_eq!(
        code(raw(vec![Type::I32], vec![Instr::Mov { dst: 0, src: 0 }])),
        "ATL-SCR-0072",
        "runs past the end"
    );
    assert_eq!(
        code(raw(vec![], vec![Instr::Jump { to: 1 }])),
        "ATL-SCR-0072",
        "jump past the end"
    );
    assert_eq!(code(raw(vec![], vec![Instr::Jump { to: 0 }])), "accepted");
    assert_eq!(
        code(raw(
            vec![Type::Bool],
            vec![Instr::JumpIf { cond: 0, to: 2 }, ret.clone()]
        )),
        "ATL-SCR-0072"
    );
    for (ty, bits, expected) in [
        (Type::I32, 0x1_0000_0000, "ATL-SCR-0075"),
        (Type::Bool, 2, "ATL-SCR-0075"),
        (Type::I32, 0xFFFF_FFFF, "accepted"),
        (Type::Bool, 1, "accepted"),
    ] {
        let program = raw(vec![ty], vec![Instr::Const { dst: 0, bits }, ret.clone()]);
        assert_eq!(code(program), expected, "{ty} {bits:#x}");
    }
    assert_eq!(
        code(raw(vec![Type::I32; 65_535], vec![ret.clone()])),
        "ATL-SCR-0070",
        "too many registers"
    );
    assert_eq!(code(raw(vec![Type::I32; 65_534], vec![ret])), "accepted");
}

#[test]
fn block_costs_are_charged_at_each_block_start() {
    let instrs = vec![
        Instr::Const { dst: 0, bits: 0 },
        Instr::Call {
            func: 0,
            args: vec![],
            dst: None,
        },
        Instr::JumpIf { cond: 0, to: 4 },
        Instr::Mov { dst: 0, src: 0 },
        Instr::Mov { dst: 0, src: 0 },
        Instr::Ret { src: None },
        Instr::Mov { dst: 0, src: 0 },
        Instr::Jump { to: 0 },
    ];
    // Blocks: 0..3 (const, call 5, jump-if), 3 (mov), 4..6 (mov, ret), 6..8 (mov, jump).
    assert_eq!(block_costs(&instrs), [7, 0, 0, 1, 2, 0, 2, 0]);
    assert_eq!(block_costs(&[]), Vec::<u32>::new());
}
