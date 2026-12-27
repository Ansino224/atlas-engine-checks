use crate::condense::{condense, Condenser};

fn run(text: &str) -> Vec<String> {
    condense(text.lines().map(str::to_string))
}

const ERROR: [&str; 12] = [
    "   Compiling atlas-math v0.1.0 (C:\\x\\atlas-math)",
    "error[E0308]: mismatched types",
    "  --> crates/core/atlas-math/src/lib.rs:10:5",
    "   |",
    "10 |     let x: u32 = 1.5;",
    "   |            ---   ^^^ expected `u32`, found floating-point number",
    "   |            |",
    "   |            expected due to this",
    "   |",
    "   = note: more detail",
    "",
    "error: could not compile `atlas-math` (lib) due to 1 previous error",
];

#[test]
fn an_error_keeps_its_code_message_location_and_first_label() {
    let lines = run(&ERROR.join("\n"));
    assert_eq!(
        lines,
        vec![
            "error[E0308]: mismatched types".to_string(),
            "  --> crates/core/atlas-math/src/lib.rs:10:5".to_string(),
            "   |            ---   ^^^ expected `u32`, found floating-point number".to_string(),
            "error: could not compile `atlas-math` (lib) due to 1 previous error".to_string(),
        ]
    );
}

#[test]
fn compile_progress_lines_are_dropped_and_counted() {
    let mut condenser = Condenser::default();
    for line in [
        "   Compiling a v1",
        "    Checking b v2",
        "   Compiling c v3",
    ] {
        assert!(condenser.feed(line).is_none());
    }
    assert_eq!(condenser.dropped_progress(), 3);
}

#[test]
fn the_finished_line_is_kept() {
    let lines = run("    Finished `dev` profile [optimized] target(s) in 4.23s");
    assert_eq!(lines.len(), 1);
}

#[test]
fn linker_errors_keep_the_missing_library_and_drop_the_command_line() {
    let long = format!("  = note: \"rust-lld.exe\" {}", "\"x.o\" ".repeat(100));
    let text = format!(
        "error: linking with `rust-lld.exe` failed: exit code: 1\n  |\n{long}\n  = note: rust-lld: error: could not open 'kernel32.lib': no such file or directory\n"
    );
    let lines = run(&text);
    assert!(lines.iter().any(|l| l.contains("kernel32.lib")));
    assert!(lines.iter().all(|l| !l.contains("\"x.o\"")));
}

#[test]
fn a_warning_block_is_condensed_like_an_error() {
    let lines = run("warning: unused variable: `x`\n --> src/a.rs:3:9\n  |\n3 |     let x = 1;\n  |         ^ help: prefix it\n  |\n  = note: `#[warn(unused_variables)]` on by default\n");
    assert_eq!(lines.len(), 3);
}

#[test]
fn colour_codes_do_not_hide_a_diagnostic() {
    let lines =
        run("\u{1b}[1m\u{1b}[31merror\u{1b}[0m: boom\n\u{1b}[34m  --> \u{1b}[0msrc/a.rs:1:1");
    assert_eq!(lines.len(), 2);
}

#[test]
fn other_lines_pass_through_and_very_long_ones_are_cut() {
    let lines = run("Running unittests src/lib.rs");
    assert_eq!(lines, vec!["Running unittests src/lib.rs".to_string()]);
    let long = "x".repeat(900);
    let cut = run(&long);
    assert!(cut[0].len() < 300 && cut[0].contains("900"));
}

#[test]
fn the_second_label_of_a_block_is_dropped_but_the_next_block_starts_fresh() {
    let lines = run("error: a\n --> f.rs:1:1\n  |   ^^^ first\n  |   ^^^ second\n\nerror: b\n --> g.rs:2:2\n  |   ^^^ third\n");
    assert_eq!(lines.iter().filter(|l| l.contains("^^^")).count(), 2);
}
