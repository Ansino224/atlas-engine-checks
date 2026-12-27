//! The heap of texts (ASL-1): what a text costs, when the heap is emptied, what a refused call
//! leaves, and the byte form of a program with texts.

use atlas_core::Result;
use atlas_lang::ir::{
    BlockId, FuncId, Global, GlobalId, Import, ImportId, Inst, Local, Module, Terminator,
};
use atlas_lang::{BinOp, CmpOp, Text, TextOp, Type, Value};

use crate::heap::{Heap, TEXT_BYTES};
use crate::machine::{Host, Limits, Machine};
use crate::machine_tests::count;
use crate::program::{Instr, Program};
use crate::verify_tests::{block, func, l, module};

fn text(s: &str) -> Value {
    Value::Str(Text::from(s))
}

fn op(op: TextOp, args: &[u32], dst: u32) -> Inst {
    Inst::Text {
        op,
        args: args.iter().map(|&a| Local(a)).collect(),
        dst: l(dst),
    }
}

/// The module variables `kept: str` and `count: i32`, and the functions of these tests.
#[expect(
    clippy::too_many_lines,
    reason = "a table of IR built by hand, one entry per function"
)]
fn texts() -> Module {
    use Type::{Bool, Str, I32, U32};
    let join = func(
        "join",
        2,
        Some(Str),
        &[Str, Str, Str],
        vec![block(
            vec![op(TextOp::Join, &[0, 1], 2)],
            Terminator::Return(Some(l(2))),
        )],
    );
    // keep(a, d): kept = a + "!"; count = 7; return 10 / d.
    let store = |global, src| Inst::Store {
        global: GlobalId(global),
        src: l(src),
    };
    let set = |dst, value| Inst::Const { dst: l(dst), value };
    let keep = func(
        "keep",
        2,
        Some(I32),
        &[Str, I32, Str, Str, I32, I32, I32],
        vec![block(
            vec![
                set(2, text("!")),
                op(TextOp::Join, &[0, 2], 3),
                store(0, 3),
                set(4, Value::I32(7)),
                store(1, 4),
                set(5, Value::I32(10)),
                Inst::Binary {
                    op: BinOp::Div,
                    ty: I32,
                    dst: l(6),
                    a: l(5),
                    b: l(1),
                },
            ],
            Terminator::Return(Some(l(6))),
        )],
    );
    // grow(n, piece): joins `piece` n times to a text and gives the text.
    let grow = func(
        "grow",
        2,
        Some(Str),
        &[I32, Str, Str, I32, I32, Bool],
        vec![
            block(
                vec![
                    set(2, text("")),
                    set(3, Value::I32(0)),
                    set(4, Value::I32(1)),
                ],
                Terminator::Jump(BlockId(1)),
            ),
            block(
                vec![Inst::Compare {
                    op: CmpOp::Gt,
                    ty: I32,
                    dst: l(5),
                    a: l(0),
                    b: l(3),
                }],
                Terminator::Branch {
                    cond: l(5),
                    then: BlockId(2),
                    otherwise: BlockId(3),
                },
            ),
            block(
                vec![
                    op(TextOp::Join, &[2, 1], 2),
                    Inst::Binary {
                        op: BinOp::Sub,
                        ty: I32,
                        dst: l(0),
                        a: l(0),
                        b: l(4),
                    },
                ],
                Terminator::Jump(BlockId(1)),
            ),
            block(vec![], Terminator::Return(Some(l(2)))),
        ],
    );
    let nothing = func(
        "nothing",
        0,
        None,
        &[],
        vec![block(vec![], Terminator::Return(None))],
    );
    let ask = func(
        "ask",
        1,
        Some(Str),
        &[Str, Str],
        vec![block(
            vec![Inst::Host {
                import: ImportId(0),
                args: vec![l(0)],
                dst: Some(l(1)),
            }],
            Terminator::Return(Some(l(1))),
        )],
    );
    let length = func(
        "length",
        1,
        Some(U32),
        &[Str, U32],
        vec![block(
            vec![op(TextOp::Length, &[0], 1)],
            Terminator::Return(Some(l(1))),
        )],
    );
    // both(): the constant "one" after "two" was read: two texts of the program.
    let both = func(
        "both",
        0,
        Some(Str),
        &[Str, Str, Str],
        vec![block(
            vec![
                set(0, text("one")),
                set(1, text("né")), // lang-ignore
                op(TextOp::Join, &[0, 1], 2),
            ],
            Terminator::Return(Some(l(2))),
        )],
    );
    let init = func(
        "$init",
        0,
        None,
        &[Str],
        vec![block(
            vec![set(0, text("start")), store(0, 0)],
            Terminator::Return(None),
        )],
    );
    Module {
        globals: vec![
            Global {
                name: "kept".to_owned(),
                ty: Str,
            },
            Global {
                name: "count".to_owned(),
                ty: I32,
            },
        ],
        imports: vec![Import {
            name: "ask".to_owned(),
            params: vec![Str],
            ret: Some(Str),
        }],
        functions: vec![join, keep, grow, nothing, ask, length, both, init],
        init: Some(FuncId(7)),
    }
}

fn program() -> Program {
    Program::from_module(&texts()).unwrap()
}

fn code<T>(result: Result<T>) -> String {
    result.map_or_else(|e| e.code().to_string(), |_| "accepted".to_owned())
}

fn heap(bytes: u64) -> Limits {
    Limits {
        heap: bytes,
        ..Limits::default()
    }
}

#[test]
fn string_heap_is_collected_between_calls_only() {
    let program = program();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    assert_eq!(machine.held(), (0, 0), "a literal takes no place");
    let grow = [Value::I32(10), text("ab")];
    // The argument and one text for each join but the first (nothing and the piece is the
    // piece), all of them held until the next call.
    let bytes = TEXT_BYTES + 2 + (2..=10).map(|n| TEXT_BYTES + 2 * n).sum::<u64>();
    for _ in 0..3 {
        let got = machine.call("grow", &grow, heap(bytes)).unwrap();
        assert_eq!(got.value, Some(text(&"ab".repeat(10))));
        assert_eq!(machine.held(), (10, bytes));
    }
    // One byte less and the last join has no room, though nine of the texts are of no use.
    assert_eq!(
        code(machine.call("grow", &grow, heap(bytes - 1))),
        "ATL-SCR-0007"
    );
    machine.call("nothing", &[], Limits::default()).unwrap();
    assert_eq!(machine.held(), (0, 0));
    // What a module variable holds stays, however many calls pass.
    let keep = [text("long live"), Value::I32(1)];
    machine.call("keep", &keep, Limits::default()).unwrap();
    for n in 0..5 {
        machine.call("nothing", &[], Limits::default()).unwrap();
        assert_eq!(machine.held(), (1, TEXT_BYTES + 10));
        machine
            .call("grow", &[Value::I32(n), text("x")], Limits::default())
            .unwrap();
        assert_eq!(machine.global("kept"), Some(text("long live!")));
    }
}

#[test]
fn string_bytes_count_against_the_heap_limit() {
    let program = program();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let args = [text("abc"), text("de")];
    let bytes = 3 * TEXT_BYTES + 3 + 2 + 5;
    let mut join = |limit| machine.call("join", &args, heap(limit));
    assert_eq!(join(bytes).unwrap().value, Some(text("abcde")));
    let error = join(bytes - 1).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SCR-0007");
    let said = error.to_string();
    assert!(
        said.contains("join") && said.contains(&(bytes - 1).to_string()),
        "{said}"
    );
    // An argument counts like any other text, and an empty text costs nothing.
    assert_eq!(code(join(TEXT_BYTES)), "ATL-SCR-0007");
    let empty = [text(""), text("")];
    let got = machine.call("join", &empty, heap(0)).unwrap();
    assert_eq!(got.value, Some(text("")));
    // A loop that joins without end stops at the limit and does not take more than it.
    let grow = [Value::I32(i32::MAX), text("0123456789abcdef")];
    let limits = Limits {
        steps: u64::MAX,
        ..Limits::default()
    };
    assert_eq!(code(machine.call("grow", &grow, limits)), "ATL-SCR-0007");
    assert!(machine.held().1 <= limits.heap);
}

#[test]
fn string_longer_than_the_limit_is_atl_scr_0008() {
    let program = program();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let limits = Limits {
        text: 8,
        ..Limits::default()
    };
    let mut call = |name: &str, args: &[Value]| machine.call(name, args, limits);
    let got = call("join", &[text("abcd"), text("efgh")]).unwrap();
    assert_eq!(got.value, Some(text("abcdefgh")));
    let error = call("join", &[text("abcd"), text("efghi")]).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SCR-0008");
    let said = error.to_string();
    assert!(said.contains('9') && said.contains('8'), "{said}");
    // An argument and the answer of the host are texts too.
    assert_eq!(code(call("length", &[text("12345678")])), "accepted");
    assert_eq!(code(call("length", &[text("123456789")])), "ATL-SCR-0008");
    let mut host = Twice;
    let mut ask = |given: &str| machine.call_with("ask", &[text(given)], limits, &mut host);
    assert_eq!(ask("abcd").unwrap().value, Some(text("abcdabcd")));
    assert_eq!(code(ask("abcde")), "ATL-SCR-0008");
}

/// A host whose one function gives its text twice.
struct Twice;

impl Host for Twice {
    fn call(&mut self, _: usize, args: &[Value]) -> Result<Option<Value>> {
        Ok(match args {
            [Value::Str(t)] => Some(text(&t.repeat(2))),
            _ => None,
        })
    }
}

#[test]
fn a_refused_call_leaves_no_change_in_a_module_variable() {
    let program = program();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let refused = [text("lost"), Value::I32(0)];
    for _ in 0..3 {
        let error = machine.call("keep", &refused, Limits::default());
        assert_eq!(code(error), "ATL-SCR-0002");
        assert_eq!(machine.global("kept"), Some(text("start")));
        assert_eq!(machine.global("count"), Some(Value::I32(0)));
    }
    let good = [text("won"), Value::I32(5)];
    let got = machine.call("keep", &good, Limits::default()).unwrap();
    assert_eq!(got.value, Some(Value::I32(2)));
    assert_eq!(machine.global("count"), Some(Value::I32(7)));
    // A text of an earlier call comes back whole.
    assert!(machine.call("keep", &refused, Limits::default()).is_err());
    assert_eq!(machine.global("kept"), Some(text("won!")));
    let steps = Limits {
        steps: 3,
        ..Limits::default()
    };
    assert_eq!(code(machine.call("keep", &good, steps)), "ATL-SCR-0001");
    assert_eq!(machine.global("kept"), Some(text("won!")));
}

#[test]
fn module_variables_compare_by_their_texts() {
    let program = program();
    let mut one = Machine::new(&program, Limits::default()).unwrap();
    let mut two = one.clone();
    two.call("grow", &[Value::I32(4), text("x")], Limits::default())
        .unwrap();
    for machine in [&mut one, &mut two] {
        let keep = [text("same"), Value::I32(1)];
        machine.call("keep", &keep, Limits::default()).unwrap();
    }
    let globals = one.into_globals();
    assert_eq!(globals, two.into_globals());
    let values: Vec<_> = globals.values(&program).collect();
    assert_eq!(values, [("kept", text("same!")), ("count", Value::I32(7))]);
    assert_eq!(globals.text_bytes(), 5);
    let again = Machine::with_globals(&program, globals.clone()).unwrap();
    assert_eq!(again.global("kept"), Some(text("same!")));
    assert_eq!(again.into_globals(), globals);
}

#[test]
fn long_texts_are_paid_in_steps() {
    let program = program();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let mut steps = |a: usize| {
        let args = [text(&"a".repeat(a)), text("b")];
        machine
            .call("join", &args, Limits::default())
            .unwrap()
            .steps
    };
    let short = steps(1);
    assert_eq!(short, 3, "two for the operation, one for the return");
    assert_eq!(steps(62), short, "63 bytes");
    assert_eq!(steps(63), short + 1, "64 bytes");
    assert_eq!(steps(6399), short + 100);
    let args = [text(&"a".repeat(6399)), text("b")];
    let limits = Limits {
        steps: short + 99,
        ..Limits::default()
    };
    assert_eq!(code(machine.call("join", &args, limits)), "ATL-SCR-0001");
    let half = text(&"a".repeat(5000));
    let joined = machine.call("join", &[half.clone(), half], Limits::default());
    assert_eq!(joined.unwrap().steps, short + 156, "10 000 bytes fit");
    let exact = Limits {
        steps: short + 100,
        ..limits
    };
    assert_eq!(
        machine.call("join", &args, exact).unwrap().steps,
        short + 100
    );
}

#[test]
fn a_script_without_strings_allocates_nothing() {
    let program = Program::from_module(&count()).unwrap();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    for n in 0..4 {
        machine
            .call("twice", &[Value::I32(n)], Limits::default())
            .unwrap();
        machine.call("many", &[], Limits::default()).unwrap();
    }
    assert_eq!(machine.buffers().texts, 0);
    assert_eq!(machine.held(), (0, 0));
}

#[test]
fn string_program_bytes_verify_and_round_trip() {
    let program = program();
    let bytes = program.to_bytes();
    let again = Program::from_bytes(&bytes).unwrap();
    assert_eq!(again, program);
    assert_eq!(again.to_bytes(), bytes);
    let mut machine = Machine::new(&again, Limits::default()).unwrap();
    let got = machine.call("both", &[], Limits::default()).unwrap();
    assert_eq!(got.value, Some(text("onené"))); // lang-ignore
    assert_eq!(machine.global("kept"), Some(text("start")));

    // Each text is once in the table, with its length before it.
    let at = |needle: &[u8]| {
        let found: Vec<usize> = (0..bytes.len())
            .filter(|&i| bytes[i..].starts_with(needle))
            .collect();
        assert_eq!(found.len(), 1, "{needle:?}");
        found[0]
    };
    let word = at("né".as_bytes()); // lang-ignore
    let refused = |at: usize, value: u8| {
        let mut damaged = bytes.clone();
        damaged[at] = value;
        code(Program::from_bytes(&damaged))
    };
    assert_eq!(refused(word + 1, b'x'), "ATL-SCR-0079", "not UTF-8");
    assert_eq!(
        refused(word - 1, 0xFF),
        "ATL-SCR-0079",
        "a length past the end"
    );
    assert_eq!(refused(word - 4, 2), "ATL-SCR-0079", "a cut character");
}

#[test]
fn hostile_uses_of_texts_are_refused_by_the_verifier() {
    use Type::{Str, I32, U32};
    let regs = [Str, Str, I32, U32];
    let refused = |instr: Instr| {
        let mut functions = program().functions;
        let hostile = crate::program::Code {
            name: "f".to_owned(),
            params: 0,
            ret: None,
            regs: regs.to_vec(),
            instrs: vec![instr, Instr::Ret { src: None }],
            costs: Vec::new(),
            lines: Vec::new(),
        };
        functions.push(hostile);
        let parts = program();
        let (globals, imports) = (parts.globals, parts.imports);
        code(Program::verified(
            globals,
            imports,
            parts.texts,
            functions,
            None,
        ))
    };
    let known = u32::try_from(program().texts.len()).unwrap();
    assert_eq!(known, 4, "one, two, the mark and the start");
    assert_eq!(
        refused(Instr::Str {
            dst: 0,
            text: known - 1
        }),
        "accepted"
    );
    assert_eq!(
        refused(Instr::Str {
            dst: 0,
            text: known
        }),
        "ATL-SCR-0070"
    );
    assert_eq!(refused(Instr::Str { dst: 2, text: 0 }), "ATL-SCR-0071");
    // The bits of a text are the machine's: a program cannot write them.
    assert_eq!(refused(Instr::Const { dst: 0, bits: 0 }), "accepted");
    for bits in [1, 1 << 63, u64::MAX] {
        assert_eq!(refused(Instr::Const { dst: 0, bits }), "ATL-SCR-0075");
    }
    let convert = |from, to, dst, src| Instr::Convert { from, to, dst, src };
    assert_eq!(refused(convert(I32, Str, 0, 2)), "ATL-SCR-0071");
    assert_eq!(refused(convert(Str, I32, 2, 0)), "ATL-SCR-0071");
    assert_eq!(refused(convert(Str, Str, 0, 1)), "ATL-SCR-0071");
    let add = Instr::Binary {
        op: BinOp::Add,
        ty: Str,
        dst: 0,
        a: 0,
        b: 1,
    };
    assert_eq!(refused(add), "ATL-SCR-0071");
    let call = |op, args: &[u16], dst| Instr::Text {
        op,
        args: args.to_vec(),
        dst,
    };
    assert_eq!(refused(call(TextOp::Join, &[0, 1], 1)), "accepted");
    assert_eq!(refused(call(TextOp::Join, &[0], 1)), "ATL-SCR-0076");
    assert_eq!(refused(call(TextOp::Join, &[0, 2], 1)), "ATL-SCR-0076");
    assert_eq!(refused(call(TextOp::Length, &[0], 2)), "ATL-SCR-0076");
    assert_eq!(refused(call(TextOp::Length, &[0], 9)), "ATL-SCR-0070");
}

#[test]
fn a_program_of_the_version_before_texts_has_none() {
    let mut bytes = Program::from_module(&module(vec![])).unwrap().to_bytes();
    // The version, then the count of module variables, then `g: i32`.
    assert_eq!(bytes[4..6], [4, 0]);
    bytes[4] = 2;
    // The table of texts is not in that version.
    let imports = 4 + 2 + 4 + (2 + 1 + 1) + 4;
    bytes.drain(imports..imports + 4);
    assert_eq!(code(Program::from_bytes(&bytes)), "accepted");
    let ty = 4 + 2 + 4 + 2 + 1;
    assert_eq!(bytes[ty], Type::I32.code());
    bytes[ty] = Type::Str.code();
    assert_eq!(code(Program::from_bytes(&bytes)), "ATL-SCR-0079");
}

/// A place that is used again gives another handle, and the old one names nothing.
#[test]
fn a_freed_handle_names_no_text() {
    let mut heap = Heap::default();
    let mut handles = Vec::new();
    for n in 0..4 {
        let handle = heap.keep(Text::from(format!("text {n}"))).unwrap();
        assert_eq!(heap.get(&[], handle).unwrap().as_str(), format!("text {n}"));
        for old in &handles {
            assert_eq!(heap.get(&[], *old), None);
        }
        handles.push(handle);
        heap.collect([handle].into_iter());
        assert_eq!(heap.held().0, 1);
        heap.collect(std::iter::empty());
        assert!(heap.is_empty());
    }
}
