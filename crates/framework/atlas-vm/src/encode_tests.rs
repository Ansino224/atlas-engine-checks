use atlas_core::Result;
use atlas_lang::Type;

use crate::program::{Code, GlobalSlot, Instr, Program};
use crate::verify_tests::every_instruction;

fn code(result: Result<Program>) -> String {
    result.map_or_else(|e| e.code().to_string(), |_| "accepted".to_owned())
}

#[test]
fn damaged_bytes_are_refused_with_their_codes() {
    let program = Program::from_module(&every_instruction()).unwrap();
    let bytes = program.to_bytes();
    let refused = |bytes: &[u8]| code(Program::from_bytes(bytes));
    assert_eq!(refused(b"XXVM\x01\x00"), "ATL-SCR-0079");
    let mut version = bytes.clone();
    version[4] = 1;
    assert_eq!(refused(&version), "ATL-SCR-0079");
    for cut in [0, 3, 5, 10, bytes.len() - 1] {
        assert_eq!(refused(&bytes[..cut]), "ATL-SCR-0079", "cut at {cut}");
    }
    let mut longer = bytes.clone();
    longer.push(0);
    assert_eq!(refused(&longer), "ATL-SCR-0079");
    assert_eq!(refused(&bytes), "accepted");
}

#[test]
fn globals_and_names_survive_the_byte_form() {
    let program = Program::verified(
        vec![GlobalSlot {
            name: "g".to_owned(),
            ty: Type::U64,
        }],
        Vec::new(),
        Vec::new(),
        vec![Code {
            name: "f".to_owned(),
            params: 0,
            ret: None,
            regs: vec![],
            instrs: vec![Instr::Ret { src: None }],
            costs: Vec::new(),
            lines: Vec::new(),
        }],
        None,
    )
    .unwrap();
    let again = Program::from_bytes(&program.to_bytes()).unwrap();
    assert_eq!(again.globals, program.globals);
    assert_eq!(again.init, None);
}
