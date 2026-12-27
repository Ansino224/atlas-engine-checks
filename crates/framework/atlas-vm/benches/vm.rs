//! Machine cost (target T-53, audit 2026-11-28 O9): a loop of 10 000 iterations with a plain
//! body, with the same body in checked whole numbers, with a script call in the body and with a
//! host call in the body, and 1 000 entries into a small function from the host (what a script
//! system does once per entity). Run with `cargo bench -p atlas-vm --bench vm`.

use atlas_core::Result;
use atlas_lang::ir::{
    Block, BlockId, CheckedOp, FuncId, Function, Import, ImportId, Inst, Local, LocalInfo, Module,
    Terminator,
};
use atlas_lang::{BinOp, CmpOp, Type, Value};
use atlas_vm::{Host, Limits, Machine, Program};

/// Iterations of each loop.
const ITERATIONS: i32 = 10_000; // fixed: large enough that the per-iteration cost dominates
/// Entries into the small function per sample.
const ENTRIES: usize = 1_000; // fixed: a thousand entities of one script system

fn main() {
    divan::main();
}

/// What the loop body does besides counting down.
#[derive(Clone, Copy)]
enum Body {
    Plain,
    /// As `Plain`, the sum and the count in checked operations.
    Checked,
    Call,
    Host,
}

fn l(i: u32) -> Local {
    Local(i)
}

fn func(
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

/// `inc(x) -> x + x`.
fn inc() -> Function {
    func(
        "inc",
        1,
        Some(Type::I32),
        &[Type::I32, Type::I32],
        vec![Block {
            insts: vec![Inst::Binary {
                op: BinOp::Add,
                ty: Type::I32,
                dst: l(1),
                a: l(0),
                b: l(0),
            }],
            marks: vec![],
            term: Terminator::Return(Some(l(1))),
        }],
    )
}

/// `dst = a op b`, checked or wrapping as `body` asks.
fn whole(body: Body, op: (CheckedOp, BinOp), dst: u32, a: u32, b: u32) -> Inst {
    let (ty, dst, a, b) = (Type::I32, l(dst), l(a), l(b));
    match body {
        Body::Checked => Inst::Checked {
            op: op.0,
            ty,
            dst,
            a,
            b,
            line: 1,
        },
        _ => Inst::Binary {
            op: op.1,
            ty,
            dst,
            a,
            b,
        },
    }
}

/// `run(n) -> i32`: counts `n` down, adding what the body gives to an accumulator.
fn looped(body: Body) -> Module {
    use Type::{Bool, I32};
    let step = match body {
        Body::Plain | Body::Checked => Inst::Copy {
            dst: l(5),
            src: l(2),
        },
        Body::Call => Inst::Call {
            func: FuncId(1),
            args: vec![l(2)],
            dst: Some(l(5)),
        },
        Body::Host => Inst::Host {
            import: ImportId(0),
            args: vec![l(2)],
            dst: Some(l(5)),
        },
    };
    let run = func(
        "run",
        1,
        Some(I32),
        &[I32, I32, I32, Bool, I32, I32],
        vec![
            Block {
                insts: vec![
                    Inst::Const {
                        dst: l(1),
                        value: Value::I32(0),
                    },
                    Inst::Const {
                        dst: l(2),
                        value: Value::I32(1),
                    },
                    Inst::Const {
                        dst: l(4),
                        value: Value::I32(0),
                    },
                ],
                marks: vec![],
                term: Terminator::Jump(BlockId(1)),
            },
            Block {
                insts: vec![Inst::Compare {
                    op: CmpOp::Gt,
                    ty: I32,
                    dst: l(3),
                    a: l(0),
                    b: l(1),
                }],
                marks: vec![],
                term: Terminator::Branch {
                    cond: l(3),
                    then: BlockId(2),
                    otherwise: BlockId(3),
                },
            },
            Block {
                insts: vec![
                    step,
                    whole(body, (CheckedOp::Add, BinOp::Add), 4, 4, 5),
                    whole(body, (CheckedOp::Sub, BinOp::Sub), 0, 0, 2),
                ],
                marks: vec![],
                term: Terminator::Jump(BlockId(1)),
            },
            Block {
                insts: vec![],
                marks: vec![],
                term: Terminator::Return(Some(l(4))),
            },
        ],
    );
    Module {
        globals: vec![],
        imports: vec![Import {
            name: "twice".to_owned(),
            params: vec![I32],
            ret: Some(I32),
        }],
        functions: vec![run, inc()],
        init: None,
    }
}

/// The host of the bench: `twice(x) -> 2 x`.
struct Twice;

impl Host for Twice {
    fn call(&mut self, _index: usize, args: &[Value]) -> Result<Option<Value>> {
        Ok(match args {
            [Value::I32(x)] => Some(Value::I32(x.wrapping_mul(2))),
            _ => None,
        })
    }
}

fn program(body: Body) -> Option<Program> {
    match Program::from_module(&looped(body)) {
        Ok(p) => Some(p),
        Err(error) => {
            eprintln!("the bench module does not verify: {error}");
            None
        }
    }
}

fn bench_loop(bencher: divan::Bencher<'_, '_>, body: Body) {
    let Some(program) = program(body) else { return };
    let Ok(mut machine) = Machine::new(&program, Limits::default()) else {
        return;
    };
    let args = [Value::I32(ITERATIONS)];
    bencher.bench_local(|| machine.call_with("run", &args, Limits::default(), &mut Twice));
}

#[divan::bench(sample_count = 20, sample_size = 5)]
fn loop_plain(bencher: divan::Bencher<'_, '_>) {
    bench_loop(bencher, Body::Plain);
}

#[divan::bench(sample_count = 20, sample_size = 5)]
fn loop_checked(bencher: divan::Bencher<'_, '_>) {
    bench_loop(bencher, Body::Checked);
}

#[divan::bench(sample_count = 20, sample_size = 5)]
fn loop_calls(bencher: divan::Bencher<'_, '_>) {
    bench_loop(bencher, Body::Call);
}

#[divan::bench(sample_count = 20, sample_size = 5)]
fn loop_host_calls(bencher: divan::Bencher<'_, '_>) {
    bench_loop(bencher, Body::Host);
}

#[divan::bench(sample_count = 20, sample_size = 5)]
fn entries(bencher: divan::Bencher<'_, '_>) {
    let Some(program) = program(Body::Plain) else {
        return;
    };
    let Ok(mut machine) = Machine::new(&program, Limits::default()) else {
        return;
    };
    let args = [Value::I32(3)];
    bencher.bench_local(|| {
        for _ in 0..ENTRIES {
            let _ = machine.call_with("inc", &args, Limits::default(), &mut Twice);
        }
    });
}
