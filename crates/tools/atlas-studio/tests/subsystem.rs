//! The Studio opens no console window when it is started from Explorer or a shortcut: on Windows
//! it is a Windows-subsystem program (the owner's report of 2026-12-05). Its command-line uses
//! still print: redirected output reaches the pipe or file, and a terminal that started it gets
//! the text through its console (`atlas-platform-glue`).

use std::process::Command;

const STUDIO: &str = env!("CARGO_BIN_EXE_atlas-studio");

/// The `Subsystem` field of a PE image's optional header: 2 is a window program, 3 a console one.
#[cfg(windows)]
fn subsystem(bytes: &[u8]) -> u16 {
    let pe = u32::from_le_bytes([bytes[0x3C], bytes[0x3D], bytes[0x3E], bytes[0x3F]]) as usize;
    assert_eq!(&bytes[pe..pe + 4], b"PE\0\0", "a PE image");
    let field = pe + 24 + 68;
    u16::from_le_bytes([bytes[field], bytes[field + 1]])
}

#[cfg(windows)]
#[test]
fn the_studio_is_a_windows_subsystem_program() {
    let bytes = std::fs::read(STUDIO).unwrap();
    assert_eq!(subsystem(&bytes), 2, "IMAGE_SUBSYSTEM_WINDOWS_GUI");
}

#[test]
fn help_still_reaches_a_pipe() {
    let output = Command::new(STUDIO).arg("--help").output().unwrap();
    assert!(output.status.success());
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.starts_with("atlas-studio:"), "{text:?}");
    assert!(text.contains("--screenshot"));
}

#[test]
fn a_usage_error_still_reaches_a_pipe_with_its_code() {
    let output = Command::new(STUDIO)
        .arg("--no-such-option")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        !output.stderr.is_empty(),
        "the usage text on standard error"
    );
}
