//! Keeping the module variables of a program across a reload (slice S4b, the global rows of the
//! state migration table of script-debugger-and-hot-reload section 6.3).

use atlas_lang::ir::{FuncId, Global, GlobalId, Inst, Module, Terminator};
use atlas_lang::{Type, Value};

use crate::carry::GlobalCarry;
use crate::machine::{Limits, Machine};
use crate::program::Program;
use crate::verify_tests::{block, func, l};

/// A module whose variables are `globals` (name, type, initial value), set by its initialiser.
fn with_globals(globals: &[(&str, Value)]) -> Module {
    let types: Vec<Type> = globals.iter().map(|(_, v)| v.ty()).collect();
    let mut insts = Vec::new();
    for (i, (_, value)) in globals.iter().enumerate() {
        let i = u32::try_from(i).unwrap();
        insts.push(Inst::Const {
            dst: l(i),
            value: value.clone(),
        });
        insts.push(Inst::Store {
            global: GlobalId(i),
            src: l(i),
        });
    }
    let init = func(
        "$init",
        0,
        None,
        &types,
        vec![block(insts, Terminator::Return(None))],
    );
    Module {
        globals: globals
            .iter()
            .map(|(name, value)| Global {
                name: (*name).to_owned(),
                ty: value.ty(),
            })
            .collect(),
        imports: vec![],
        functions: vec![init],
        init: Some(FuncId(0)),
    }
}

fn program(globals: &[(&str, Value)]) -> Program {
    Program::from_module(&with_globals(globals)).unwrap()
}

fn names(list: &[String]) -> Vec<&str> {
    list.iter().map(String::as_str).collect()
}

#[test]
fn module_variables_with_the_same_name_and_type_keep_their_values() {
    let old = program(&[
        ("score", Value::I32(1)),
        ("speed", Value::F64(2.5)),
        ("gone", Value::I64(9)),
        ("kind", Value::I32(4)),
    ]);
    // The run moved the old values on: what is carried is what the machine holds now.
    let globals = {
        let mut m = Machine::new(&old, Limits::default()).unwrap();
        let moved = program(&[
            ("score", Value::I32(41)),
            ("speed", Value::F64(-0.75)),
            ("gone", Value::I64(9)),
            ("kind", Value::I32(4)),
        ]);
        let source = Machine::new(&moved, Limits::default())
            .unwrap()
            .into_globals();
        let carry = m.keep_globals(&moved, &source).unwrap();
        assert_eq!(carry.kept.len(), 4);
        m.into_globals()
    };
    let new = program(&[
        ("added", Value::U32(3)),
        ("kind", Value::F32(0.5)),
        ("score", Value::I32(0)),
        ("speed", Value::F64(0.0)),
    ]);
    let mut machine = Machine::new(&new, Limits::default()).unwrap();
    let carry = machine.keep_globals(&old, &globals).unwrap();
    assert_eq!(
        carry,
        GlobalCarry {
            kept: vec!["score".to_owned(), "speed".to_owned()],
            reset: vec!["kind".to_owned()],
            added: vec!["added".to_owned()],
            dropped: vec!["gone".to_owned()],
        }
    );
    assert_eq!(
        names(&carry.kept),
        ["score", "speed"],
        "in the new program's order"
    );
    assert_eq!(machine.global("score"), Some(Value::I32(41)));
    assert_eq!(machine.global("speed"), Some(Value::F64(-0.75)));
    assert_eq!(
        machine.global("kind"),
        Some(Value::F32(0.5)),
        "the new type's initial value"
    );
    assert_eq!(
        machine.global("added"),
        Some(Value::U32(3)),
        "its initial value"
    );
    assert_eq!(machine.global("gone"), None);
}

#[test]
fn an_unchanged_program_keeps_every_variable_bit_for_bit() {
    let source = [
        ("a", Value::F64(-0.0)),
        ("b", Value::I64(i64::MIN)),
        ("c", Value::Bool(true)),
    ];
    let old = program(&source);
    let globals = Machine::new(&old, Limits::default())
        .unwrap()
        .into_globals();
    let new = program(&[
        ("a", Value::F64(1.0)),
        ("b", Value::I64(0)),
        ("c", Value::Bool(false)),
    ]);
    let mut machine = Machine::new(&new, Limits::default()).unwrap();
    let carry = machine.keep_globals(&old, &globals).unwrap();
    assert_eq!(names(&carry.kept), ["a", "b", "c"]);
    assert!(carry.reset.is_empty() && carry.added.is_empty() && carry.dropped.is_empty());
    assert_eq!(machine.into_globals(), globals, "the same bits");
}

#[test]
fn globals_of_another_program_are_refused() {
    let old = program(&[("a", Value::I32(1)), ("b", Value::I32(2))]);
    let other = program(&[("a", Value::I32(1))]);
    let wrong = Machine::new(&other, Limits::default())
        .unwrap()
        .into_globals();
    let mut machine = Machine::new(&old, Limits::default()).unwrap();
    let error = machine.keep_globals(&old, &wrong).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("1 module variables given, the program has 2"),
        "{error}"
    );
    assert_eq!(machine.global("b"), Some(Value::I32(2)), "nothing changed");
}

#[test]
fn a_program_without_variables_carries_nothing() {
    let old = program(&[]);
    let globals = Machine::new(&old, Limits::default())
        .unwrap()
        .into_globals();
    let new = program(&[("x", Value::I32(5))]);
    let mut machine = Machine::new(&new, Limits::default()).unwrap();
    let carry = machine.keep_globals(&old, &globals).unwrap();
    assert_eq!(names(&carry.added), ["x"]);
    assert!(carry.kept.is_empty() && carry.dropped.is_empty());
    assert_eq!(machine.global("x"), Some(Value::I32(5)));
}

#[test]
fn a_load_gives_the_saved_values_to_the_variables_that_are_not_constants() {
    let program = program(&[
        ("added", Value::U32(3)),
        ("PRICE", Value::I32(50)),
        ("kind", Value::F32(0.5)),
        ("score", Value::I32(0)),
        ("MADE", Value::I32(1)),
        ("nan", Value::F64(0.0)),
    ]);
    let nan = f64::from_bits(0xfff0_0000_0000_0007);
    let saved = [
        ("score", Value::I32(41)),
        ("PRICE", Value::I32(3)),
        ("nan", Value::F64(nan)),
        ("kind", Value::I32(4)),
        ("gone", Value::I64(9)),
    ];
    let saved = saved.map(|(name, value)| (name.to_owned(), value)).into();
    let constants = ["PRICE", "MADE"].map(str::to_owned).into();
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let carry = machine.restore_globals(&saved, &constants);
    assert_eq!(names(&carry.kept), ["score", "nan"]);
    assert_eq!(names(&carry.reset), ["kind"]);
    assert_eq!(names(&carry.added), ["added"]);
    assert_eq!(names(&carry.dropped), ["PRICE", "gone"]);
    let globals = machine.into_globals();
    let values: Vec<(&str, u64)> = globals
        .values(&program)
        .map(|(name, value)| (name, value.to_bits()))
        .collect();
    let expected = [
        ("added", Value::U32(3)),
        ("PRICE", Value::I32(50)),
        ("kind", Value::F32(0.5)),
        ("score", Value::I32(41)),
        ("MADE", Value::I32(1)),
        ("nan", Value::F64(nan)),
    ];
    assert_eq!(
        values,
        expected
            .each_ref()
            .map(|(name, value)| (*name, value.to_bits()))
    );
    let types: Vec<Type> = globals.values(&program).map(|(_, v)| v.ty()).collect();
    assert_eq!(types, expected.each_ref().map(|(_, value)| value.ty()));
}

/// A text goes in and out of its own slot; what it held before is freed at the next call, and a
/// slot is of a number or of a text, never of both.
#[test]
fn a_text_slot_takes_and_gives_texts() {
    let program = program(&[
        ("n", Value::I32(1)),
        ("name", Value::Str("first".into())),
        ("other", Value::Str("kept".into())),
    ]);
    assert!(program.text_slot("n").is_none() && program.slot("name").is_none());
    assert!(program.text_slot("none").is_none());
    let (name, other) = (
        program.text_slot("name").unwrap(),
        program.text_slot("other").unwrap(),
    );
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    let text = |m: &Machine<'_>, slot| m.text(slot).map(ToString::to_string);
    assert_eq!(text(&machine, name).as_deref(), Some("first"));
    for round in 0..100 {
        let new = format!("text {round}");
        machine.put_text(name, &new.as_str().into()).unwrap();
        assert_eq!(text(&machine, name), Some(new));
        assert_eq!(text(&machine, other).as_deref(), Some("kept"));
        machine.call("$init", &[], Limits::default()).unwrap();
        assert_eq!(text(&machine, name).as_deref(), Some("first"));
        assert!(machine.held().0 <= 1, "{:?}", machine.held());
    }
    machine.put_text(name, &"".into()).unwrap();
    assert_eq!(text(&machine, name).as_deref(), Some(""));
    assert_eq!(machine.global("n"), Some(Value::I32(1)));
}
