//! Shared helpers: compiling a program and calling its functions.
#![expect(
    clippy::expect_used,
    reason = "a helper that fails ends the test with the reason"
)]

use atlas_core::Result;
use atlas_lang::Value;
use atlas_vm::{Limits, Machine, Outcome, Program};

/// Every sample of the grammar document (section 8), by file name.
pub const SAMPLES: [(&str, &str); 6] = [
    (
        "declarations.as",
        include_str!("../../samples/declarations.as"),
    ),
    ("classes.as", include_str!("../../samples/classes.as")),
    ("statements.as", include_str!("../../samples/statements.as")),
    (
        "expressions.as",
        include_str!("../../samples/expressions.as"),
    ),
    ("types.as", include_str!("../../samples/types.as")),
    ("literals.as", include_str!("../../samples/literals.as")),
];

/// The verified program of a source that must compile.
pub fn program(text: &str) -> Program {
    let compiled = atlas_script_as::compile("test.as", text);
    let codes = codes(text);
    assert!(codes.is_empty(), "unexpected diagnostics {codes:?}");
    compiled
        .into_program()
        .expect("the verifier accepts the code generator's output")
}

/// The codes of the diagnostics of a source, in order.
pub fn codes(text: &str) -> Vec<String> {
    atlas_script_as::compile("test.as", text)
        .diagnostics
        .iter()
        .map(|d| d.code.to_string())
        .collect()
}

/// Calls `name` with the default limits.
pub fn call(program: &Program, name: &str, args: &[Value]) -> Result<Outcome> {
    let mut machine = Machine::new(program, Limits::default())?;
    machine.call(name, args, Limits::default())
}

/// Calls `name` and returns its value.
pub fn value(program: &Program, name: &str, args: &[Value]) -> Value {
    call(program, name, args)
        .expect("the call succeeds")
        .value
        .expect("the function returns a value")
}

/// Compiles `text` and returns the value of `name()`.
pub fn run(text: &str, name: &str) -> Value {
    value(&program(text), name, &[])
}
