//! A machine keeps its buffers from call to call and enters functions by an index resolved at
//! load (audit 2026-11-28 O9); a reused machine gives exactly what a fresh one gives.

use atlas_core::Result;
use atlas_lang::ir::{FuncId, Inst, Module, Terminator};
use atlas_lang::{BinOp, Type, Value};
use proptest::prelude::*;

use crate::machine::{refusal_steps, Host, Limits, Machine};
use crate::machine_tests::count;
use crate::program::Program;
use crate::verify_tests::{block, func, l, module};

/// `same(x: i64)` returns `x`; `same(x: i32)` returns `x + x`; `minus(a, b)` is `a - b`;
/// `outer(a, b)` calls `minus(a, b)`.
fn overloads() -> Module {
    use Type::{I32, I64};
    let same64 = func(
        "same",
        1,
        Some(I64),
        &[I64],
        vec![block(vec![], Terminator::Return(Some(l(0))))],
    );
    let same32 = func(
        "same",
        1,
        Some(I32),
        &[I32, I32],
        vec![block(
            vec![Inst::Binary {
                op: BinOp::Add,
                ty: I32,
                dst: l(1),
                a: l(0),
                b: l(0),
            }],
            Terminator::Return(Some(l(1))),
        )],
    );
    let minus = func(
        "minus",
        2,
        Some(I32),
        &[I32, I32, I32],
        vec![block(
            vec![Inst::Binary {
                op: BinOp::Sub,
                ty: I32,
                dst: l(2),
                a: l(0),
                b: l(1),
            }],
            Terminator::Return(Some(l(2))),
        )],
    );
    let outer = func(
        "outer",
        2,
        Some(I32),
        &[I32, I32, I32],
        vec![block(
            vec![Inst::Call {
                func: FuncId(2),
                args: vec![l(0), l(1)],
                dst: Some(l(2)),
            }],
            Terminator::Return(Some(l(2))),
        )],
    );
    module(vec![same64, same32, minus, outer])
}

#[test]
fn calls_copy_every_argument_and_entries_pick_by_types() {
    let program = Program::from_module(&overloads()).unwrap();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let call = |m: &mut Machine<'_>, name: &str, args: &[Value]| {
        m.call(name, args, Limits::default()).unwrap().value
    };
    // A script call copies both arguments in order.
    let args = [Value::I32(10), Value::I32(3)];
    assert_eq!(call(&mut machine, "outer", &args), Some(Value::I32(7)));
    // Two functions share a name: the one whose parameter types fit is called.
    assert_eq!(
        call(&mut machine, "same", &[Value::I32(4)]),
        Some(Value::I32(8))
    );
    assert_eq!(
        call(&mut machine, "same", &[Value::I64(4)]),
        Some(Value::I64(4))
    );
    assert_ne!(
        program.entry("same", &[Type::I32]),
        program.entry("same", &[Type::I64])
    );
}

fn limits(steps: u64, memory: u64, depth: u32) -> Limits {
    Limits {
        steps,
        memory,
        depth,
        ..Limits::default()
    }
}

#[test]
fn vm_call_reuses_buffers() {
    let program = Program::from_module(&count()).unwrap();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    machine.call("many", &[], Limits::default()).unwrap();
    let warm = machine.buffers();
    assert!(
        warm.stack > 0 && warm.frames >= 2,
        "a call with a nested call fills them: {warm:?}"
    );
    for n in [0, 3, 10] {
        machine
            .call("count", &[Value::I32(n)], Limits::default())
            .unwrap();
        machine
            .call("twice", &[Value::I32(n)], Limits::default())
            .unwrap();
        machine.call("many", &[], Limits::default()).unwrap();
    }
    // A refusal in a nested frame leaves nothing behind for the next call.
    assert!(machine
        .call("twice", &[Value::I32(1)], limits(100, 1 << 20, 1))
        .is_err());
    let outcome = machine
        .call("twice", &[Value::I32(4)], Limits::default())
        .unwrap();
    assert_eq!(outcome.value, Some(Value::I32(8)));
    assert_eq!(
        machine.buffers(),
        warm,
        "the same buffers, never grown again"
    );
}

#[test]
fn entry_index_resolved_at_load() {
    let program = Program::from_module(&count()).unwrap();
    let count_entry = program.entry("count", &[Type::I32]).unwrap();
    assert_eq!(program.entry("count", &[Type::I64]), None);
    assert_eq!(program.entry("count", &[]), None);
    assert_eq!(program.entry("nothing", &[]), None);
    let divide = program.entry("divide", &[Type::I32, Type::I32]).unwrap();
    assert_ne!(count_entry, divide);
    // The byte form resolves the same entries.
    let read = Program::from_bytes(&program.to_bytes()).unwrap();
    assert_eq!(read.entry("count", &[Type::I32]), Some(count_entry));
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let args = [Value::I32(10)];
    let by_name = machine.call("count", &args, Limits::default()).unwrap();
    let by_entry = machine
        .call_entry(count_entry, &args, Limits::default())
        .unwrap();
    assert_eq!(by_name, by_entry);
    // Arguments that do not fit the entry are refused as a wrong entry.
    let error = machine
        .call_entry(count_entry, &[Value::I64(1)], Limits::default())
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SCR-0021");
    let error = machine
        .call_entry(divide, &[Value::I32(1)], Limits::default())
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SCR-0021");
}

/// One call of a property run: which function, its argument and its limits.
#[derive(Clone, Debug)]
struct Call {
    name: &'static str,
    arg: i32,
    steps: u64,
    memory: u64,
    depth: u32,
}

fn call() -> impl Strategy<Value = Call> {
    (
        prop::sample::select(vec!["count", "twice", "divide", "many"]),
        -3_i32..40,
        prop_oneof![Just(1_000_000_u64), 0_u64..200],
        prop_oneof![Just(1_u64 << 20), 0_u64..200],
        0_u32..4,
    )
        .prop_map(|(name, arg, steps, memory, depth)| Call {
            name,
            arg,
            steps,
            memory,
            depth,
        })
}

/// What a call gave, comparable: the value and steps, or the code and steps of the refusal.
fn run(machine: &mut Machine<'_>, c: &Call) -> Result<(Option<Value>, u64), (String, Option<u64>)> {
    let args: Vec<Value> = match c.name {
        "many" => vec![],
        "divide" => vec![Value::I32(c.arg), Value::I32(c.arg % 5)],
        _ => vec![Value::I32(c.arg)],
    };
    machine
        .call(c.name, &args, limits(c.steps, c.memory, c.depth))
        .map(|o| (o.value, o.steps))
        .map_err(|e| (e.code().to_string(), refusal_steps(&e)))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Any sequence of calls, refusals included, gives on one reused machine what a fresh
    /// machine gives for each call.
    #[test]
    fn a_reused_machine_equals_fresh_machines(calls in prop::collection::vec(call(), 1..12)) {
        let program = Program::from_module(&count()).unwrap();
        let mut reused = Machine::new(&program, Limits::default()).unwrap();
        for c in &calls {
            let mut fresh = Machine::new(&program, Limits::default()).unwrap();
            prop_assert_eq!(run(&mut reused, c), run(&mut fresh, c), "{:?}", c);
        }
    }
}

/// A tick takes no value and gives none: the entry runs as `call_entry_with` runs it, with the
/// same steps, and one with parameters is refused.
#[test]
fn an_entry_without_values_runs_like_a_call() {
    struct Nothing;
    impl Host for Nothing {
        fn call(&mut self, _: usize, _: &[Value]) -> Result<Option<Value>> {
            Ok(None)
        }
    }
    let seven = Inst::Const {
        dst: l(0),
        value: Value::I32(7),
    };
    let mut module = overloads();
    module.functions.push(func(
        "tick",
        0,
        Some(Type::I32),
        &[Type::I32],
        vec![block(vec![seven], Terminator::Return(Some(l(0))))],
    ));
    let program = Program::from_module(&module).unwrap();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let tick = program.entry("tick", &[]).unwrap();
    let outcome = machine.call_entry(tick, &[], Limits::default()).unwrap();
    assert_eq!((outcome.value, outcome.steps), (Some(Value::I32(7)), 2));
    let steps = machine.run_entry_with(tick, Limits::default(), &mut Nothing);
    assert_eq!(steps.unwrap(), 2);
    let short = machine.run_entry_with(tick, limits(1, 1 << 20, 8), &mut Nothing);
    assert_eq!(short.unwrap_err().code().to_string(), "ATL-SCR-0001");
    let minus = program.entry("minus", &[Type::I32, Type::I32]).unwrap();
    let refused = machine.run_entry_with(minus, Limits::default(), &mut Nothing);
    assert_eq!(refused.unwrap_err().code().to_string(), "ATL-SCR-0021");
}
