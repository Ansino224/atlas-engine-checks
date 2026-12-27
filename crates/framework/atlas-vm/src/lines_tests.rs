//! The line a refusal names (SDB-1a): every way a call fails, in the function that failed, and
//! nothing of it in the program that is written.

use atlas_core::{AtlasError, Result};
use atlas_lang::ir::{Block, BlockId, FuncId, Import, ImportId, Inst, Mark, Module, Terminator};
use atlas_lang::{BinOp, Text, TextOp, Type, Value};

use crate::lines::refusal_line;
use crate::machine::{Host, Limits, Machine};
use crate::program::Program;
use crate::verify_tests::{block, every_instruction, func, l, module};

/// `block` with marks: `(instruction, line)`.
fn marked(marks: &[(u32, u32)], block: Block) -> Block {
    let marks = marks.iter().map(|&(at, line)| Mark { at, line });
    Block {
        marks: marks.collect(),
        ..block
    }
}

fn divide() -> Inst {
    Inst::Binary {
        op: BinOp::Div,
        ty: Type::I32,
        dst: l(0),
        a: l(0),
        b: l(1),
    }
}

fn one(dst: u32) -> Inst {
    Inst::Const {
        dst: l(dst),
        value: Value::I32(1),
    }
}

fn call_of(func: u32) -> Inst {
    Inst::Call {
        func: FuncId(func),
        args: vec![],
        dst: None,
    }
}

/// A function of two `i32` that returns nothing.
fn plain(name: &str, blocks: Vec<Block>) -> atlas_lang::ir::Function {
    func(name, 0, None, &[Type::I32; 2], blocks)
}

const RETURN: Terminator = Terminator::Return(None);

/// The error of `name()` in `module` within `limits`.
fn refused(module: &Module, name: &str, limits: Limits) -> AtlasError {
    let program = Program::from_module(module).unwrap();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    machine.call(name, &[], limits).unwrap_err()
}

fn line(module: &Module, name: &str, limits: Limits) -> Option<u32> {
    refusal_line(&refused(module, name, limits))
}

/// `outer` calls `inner` on line 20, between two other lines; `inner` divides by zero on line 7
/// and `again` calls itself on line 31.
fn nested() -> Module {
    module(vec![
        plain(
            "outer",
            vec![marked(
                &[(0, 19), (1, 20), (2, 21)],
                block(vec![one(0), call_of(1), one(0)], RETURN),
            )],
        ),
        plain(
            "inner",
            vec![marked(
                &[(0, 6), (1, 7), (2, 8)],
                block(vec![one(0), divide(), one(0)], RETURN),
            )],
        ),
        plain(
            "again",
            vec![marked(
                &[(0, 30), (1, 31), (2, 32)],
                block(vec![one(0), call_of(2)], RETURN),
            )],
        ),
    ])
}

#[test]
fn a_failure_in_a_called_function_names_that_line() {
    let error = refused(&nested(), "outer", Limits::default());
    assert!(error.to_string().contains("in inner"), "{error}");
    assert_eq!(refusal_line(&error), Some(7));
    // After a call that ended well, the caller names its own line again.
    let mut module = nested();
    module.functions[1].blocks[0].insts[1] = one(1);
    module.functions[0].blocks[0].insts[2] = divide();
    // `outer` divides by its own register 1, still zero.
    assert_eq!(line(&module, "outer", Limits::default()), Some(21));
}

#[test]
fn a_call_past_the_depth_or_the_memory_names_the_call() {
    let limits = Limits::default();
    let depth = Limits { depth: 3, ..limits };
    assert_eq!(line(&nested(), "again", depth), Some(31));
    // Room for one frame of two registers and not for a second.
    let memory = Limits {
        memory: 50,
        ..limits
    };
    assert_eq!(line(&nested(), "again", memory), Some(31));
    // Not even the first: the line where the function starts.
    let none = Limits {
        memory: 1,
        ..limits
    };
    assert_eq!(line(&nested(), "again", none), Some(30));
    assert_eq!(line(&nested(), "outer", none), Some(19));
}

#[test]
fn a_budget_that_runs_out_names_the_block_it_did_not_enter() {
    // Block 1 goes round for ever: a jump to itself, on line 5.
    let jump = |to| Terminator::Jump(BlockId(to));
    let module = module(vec![plain(
        "f",
        vec![
            marked(&[(0, 3)], block(vec![one(0)], jump(1))),
            marked(&[(0, 5)], block(vec![], jump(1))),
        ],
    )]);
    let steps = |steps| Limits {
        steps,
        ..Limits::default()
    };
    assert_eq!(line(&module, "f", steps(1)), Some(3));
    assert_eq!(line(&module, "f", steps(2)), Some(5));
    assert_eq!(line(&module, "f", steps(100)), Some(5));
}

/// A host that refuses every call.
struct Refusing;

impl Host for Refusing {
    fn call(&mut self, _: usize, _: &[Value]) -> Result<Option<Value>> {
        Err(atlas_core::err!(
            crate::errors::ARITHMETIC,
            function = "host",
            what = "no"
        ))
    }
}

#[test]
fn a_refused_host_call_or_text_names_its_line() {
    let part = Inst::Text {
        op: TextOp::Sub,
        args: vec![l(0), l(1), l(2)],
        dst: l(0),
    };
    let text = |value: &str| Value::Str(Text::from(value));
    let cut = func(
        "cut",
        0,
        None,
        &[Type::Str, Type::U32, Type::I32],
        vec![marked(
            &[(0, 40), (3, 42), (4, 43)],
            block(
                vec![
                    Inst::Const {
                        dst: l(0),
                        value: text("\u{e9}"), // lang-ignore
                    },
                    Inst::Const {
                        dst: l(1),
                        value: Value::U32(1),
                    },
                    one(2),
                    part,
                ],
                RETURN,
            ),
        )],
    );
    let ask = Inst::Host {
        import: ImportId(0),
        args: vec![],
        dst: None,
    };
    let host = plain(
        "host",
        vec![marked(
            &[(0, 50), (1, 51), (2, 52)],
            block(vec![one(0), ask], RETURN),
        )],
    );
    let takes = func(
        "takes",
        1,
        None,
        &[Type::Str],
        vec![marked(&[(0, 60)], block(vec![], RETURN))],
    );
    let module = Module {
        imports: vec![Import {
            name: "ask".to_owned(),
            params: vec![],
            ret: None,
        }],
        ..module(vec![cut, host, takes])
    };
    let limits = Limits::default();
    let error = refused(&module, "cut", limits);
    assert_eq!(error.code().to_string(), "ATL-SCR-0013");
    assert_eq!(refusal_line(&error), Some(42));
    // The steps of a text's bytes, which are charged when it runs.
    let long = {
        let mut module = module.clone();
        module.functions[0].blocks[0].insts[0] = Inst::Const {
            dst: l(0),
            value: text(&"a".repeat(1000)),
        };
        module.functions[0].blocks[0].insts[2] = Inst::Const {
            dst: l(2),
            value: Value::I32(900),
        };
        module
    };
    let steps = Limits { steps: 6, ..limits };
    let error = refused(&long, "cut", steps);
    assert_eq!(error.code().to_string(), "ATL-SCR-0001");
    assert_eq!(refusal_line(&error), Some(42));
    // The host's refusal keeps its code; without a host the call is refused there too.
    let program = Program::from_module(&module).unwrap();
    let mut machine = Machine::new(&program, limits).unwrap();
    let error = machine
        .call_with("host", &[], limits, &mut Refusing)
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SCR-0002");
    assert_eq!(refusal_line(&error), Some(51));
    assert_eq!(line(&module, "host", limits), Some(51));
    // A text given to the entry that does not fit names where the function starts.
    let small = Limits { heap: 10, ..limits };
    let error = machine.call("takes", &[text("word")], small).unwrap_err();
    assert_eq!(refusal_line(&error), Some(60));
}

/// The lowering turns a branch into two instructions and lays the blocks one after the other;
/// no pass joins or removes instructions, and one that does must keep this true.
#[test]
fn lines_survive_the_lowering() {
    let branch = Terminator::Branch {
        cond: l(2),
        then: BlockId(2),
        otherwise: BlockId(3),
    };
    let blocks = |fails: usize| {
        let fail = |block: usize| {
            if block == fails {
                vec![one(0), divide()]
            } else {
                vec![one(0), one(0)]
            }
        };
        let next = |to| Terminator::Jump(BlockId(to));
        vec![
            // No mark at the start: its first instruction has no line.
            marked(&[(1, 10)], block(fail(0), next(1))),
            // No mark at all: not the line of the block before.
            block(fail(1), branch.clone()),
            marked(&[(0, 12), (1, 13)], block(fail(2), RETURN)),
            marked(&[(0, 14)], block(fail(3), next(2))),
        ]
    };
    let at = |fails| {
        let locals = [Type::I32, Type::I32, Type::Bool];
        let function = func("f", 0, None, &locals, blocks(fails));
        line(&module(vec![function]), "f", Limits::default())
    };
    assert_eq!([0, 1, 3, 2].map(at), [Some(10), None, Some(14), Some(13)]);
    let steps = Limits {
        steps: 0,
        ..Limits::default()
    };
    let function = func(
        "f",
        0,
        None,
        &[Type::I32; 3],
        vec![marked(&[(1, 10)], block(vec![one(0)], RETURN))],
    );
    assert_eq!(line(&module(vec![function]), "f", steps), None);
}

#[test]
fn the_line_table_does_not_change_the_encoded_program() {
    let without = every_instruction();
    let mut with = without.clone();
    let blocks = with.functions.iter_mut().flat_map(|f| &mut f.blocks);
    for (block, line) in blocks.zip(1..) {
        block.marks = vec![Mark { at: 0, line }];
    }
    let written = Program::from_module(&with).unwrap().to_bytes();
    assert_eq!(written, Program::from_module(&without).unwrap().to_bytes());
    // What was written runs the same and names no line.
    let program = Program::from_module(&nested()).unwrap();
    let read = Program::from_bytes(&program.to_bytes()).unwrap();
    let mut machine = Machine::new(&read, Limits::default()).unwrap();
    let error = machine.call("outer", &[], Limits::default()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SCR-0002");
    assert_eq!(refusal_line(&error), None);
}
