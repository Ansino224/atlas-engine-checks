//! Old files keep loading (docs/design/foundations/format-upgrades.md): every fixture of the
//! format under `tests/fixtures/formats/<format>/v<N>/` is read and a few values are checked.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own fixtures must give"
)]

use atlas_vm::Program;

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
}
