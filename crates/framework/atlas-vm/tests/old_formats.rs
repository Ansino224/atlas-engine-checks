//! Old files keep loading (docs/design/foundations/format-upgrades.md): every fixture of the
//! format under `tests/fixtures/formats/<format>/v<N>/` is read and a few values are checked.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own fixtures must give"
)]

use atlas_lang::{Text, Value};
use atlas_vm::{Limits, Machine, Program};

fn fixture(format: &str, version: u32, file: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats")
        .join(format)
        .join(format!("v{version}"))
        .join(file);
    std::fs::read(&path).unwrap()
}

#[test]
fn old_atvm_fixtures_load() {
    let program = Program::from_bytes(&fixture("atvm", 2, "import_only.atvm")).unwrap();
    assert_eq!(program.imports().len(), 1);
    assert_eq!(program.imports()[0].name, "host");
    assert_eq!(program.function_names().count(), 0);
    let program = Program::from_bytes(&fixture("atvm", 3, "text_variable.atvm")).unwrap();
    let machine = Machine::new(&program, Limits::default()).unwrap();
    let text = Value::Str(Text::from("caf\u{e9} \"1\""));
    assert_eq!(machine.global("kept"), Some(text));
    let bytes = fixture("atvm", 4, "checked_whole.atvm");
    let program = Program::from_bytes(&bytes).unwrap();
    assert_eq!(program.to_bytes(), bytes, "the version this build writes");
    let mut machine = Machine::new(&program, Limits::default()).unwrap();
    // `-(a // b * b + a % b) - b`, one operation a line from line 2.
    let mut around = |a, b| {
        let args = [Value::I64(a), Value::I64(b)];
        machine.call("around", &args, Limits::default())
    };
    assert_eq!(around(-7, 2).unwrap().value, Some(Value::I64(5)));
    let error = around(i64::MIN, 1).unwrap_err();
    assert_eq!(atlas_vm::refusal_line(&error), Some(6), "{error}");
}
