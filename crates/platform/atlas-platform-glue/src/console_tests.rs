//! The console attach of a Windows-subsystem program: the invalid-argument surface of ADR 0040
//! decision 3, and a real attach of a process with no console to the console of its parent.

use crate::console::{attach_console, attach_parent_console, kept, Attach};

/// Marks the helper processes the end-to-end test starts; without it the helpers do nothing.
const HELPER_VAR: &str = "ATLAS_GLUE_CONSOLE_HELPER"; // fixed: a name of this test only
/// Printed by the leaf after it attached; the middle looks for it in the leaf's output pipe.
const MARK: &str = "glue-leaf-attached"; // fixed: a word no harness prints

#[test]
fn only_a_set_handle_is_given_back() {
    assert!(!kept(0), "null: no stream");
    assert!(!kept(usize::MAX), "INVALID_HANDLE_VALUE");
    assert!(kept(4));
    assert!(kept(0x7FF0));
}

#[cfg(not(windows))]
#[test]
fn elsewhere_there_is_nothing_to_attach() {
    assert_eq!(attach_parent_console(), Attach::Unsupported);
    assert_eq!(attach_console(1), Attach::Unsupported);
}

/// ADR 0040 decision 3: the surface called with invalid arguments returns the operating system's
/// code and changes nothing (no process, a process with no console, this process itself).
#[cfg(windows)]
#[test]
fn attaching_where_no_console_can_be_had_fails_with_a_code() {
    for pid in [0, 4, u32::MAX - 1, std::process::id()] {
        match attach_console(pid) {
            Attach::NotAttached(code) => assert_ne!(code, 0, "process {pid}"),
            other => panic!("process {pid}: {other:?}"),
        }
    }
}

/// The real case: a process started with no console (as Explorer starts a window program)
/// attaches to the console of the process that started it, and its standard output, a pipe,
/// stays the pipe. The parent is a helper with a hidden console of its own, so the test does not
/// depend on how the test binary itself was started.
#[cfg(windows)]
#[test]
fn a_process_without_a_console_attaches_to_its_parents() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000; // fixed: the Windows process creation flag
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "console_tests::helper_middle",
            "--ignored",
            "--nocapture",
        ])
        .env(HELPER_VAR, "middle")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{text}");
    assert!(text.contains("1 passed"), "{text}");
}

/// The middle process: it has a hidden console; it starts the leaf with none at all.
#[cfg(windows)]
#[test]
#[ignore = "a helper process of a_process_without_a_console_attaches_to_its_parents"]
fn helper_middle() {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008; // fixed: the Windows process creation flag
    if std::env::var(HELPER_VAR).as_deref() != Ok("middle") {
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "console_tests::helper_leaf",
            "--ignored",
            "--nocapture",
        ])
        .env(HELPER_VAR, "leaf")
        .creation_flags(DETACHED_PROCESS)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{text}");
    assert!(
        text.contains(MARK),
        "the leaf's line stayed in its pipe: {text}"
    );
}

/// The leaf process: started with no console, it attaches to the middle's.
#[cfg(windows)]
#[test]
#[ignore = "a helper process of a_process_without_a_console_attaches_to_its_parents"]
fn helper_leaf() {
    if std::env::var(HELPER_VAR).as_deref() != Ok("leaf") {
        return;
    }
    assert_eq!(attach_parent_console(), Attach::Attached);
    println!("{MARK}");
}
