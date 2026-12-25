use crate::test_support::Fixture;
use crate::tunables::{check, declared_keys, find_tunable, has_fixed_reason, is_numeric_const};

fn repo_with(source: &str, baseline: &str) -> Fixture {
    Fixture::new()
        .with("crates/a/src/lib.rs", source)
        .with("scripts/tunables-baseline.txt", baseline)
}

fn lines_of_report(source: &str, baseline: &str) -> (bool, Vec<String>) {
    let report = check(&repo_with(source, baseline).repo()).unwrap();
    (report.failed(), report.lines().to_vec())
}

#[test]
fn constant_detection_accepts_every_numeric_type_and_visibility() {
    for ty in [
        "f64", "f32", "u8", "u16", "u32", "u64", "usize", "i8", "i16", "i32", "i64", "isize",
        "Real",
    ] {
        assert!(is_numeric_const(&format!("const X: {ty} = 1;")), "{ty}");
    }
    assert!(is_numeric_const("pub const X: u32 = 1;"));
    assert!(is_numeric_const("pub(crate) const X: u32 = 1;"));
    assert!(is_numeric_const("pub(super) const X1_A: u32 = 1;"));
    assert!(is_numeric_const("    const X : u32 = 1;"));
    assert!(is_numeric_const("const X:u32=1;"));
}

#[test]
fn constant_detection_rejects_other_items() {
    assert!(!is_numeric_const("const X: &str = \"a\";"));
    assert!(!is_numeric_const("const X: [u32; 2] = [1, 2];"));
    assert!(!is_numeric_const("const X: u32x4 = 1;"));
    assert!(!is_numeric_const("const X: u32_t = 1;"));
    assert!(!is_numeric_const("const fn x() -> u32 { 1 }"));
    assert!(!is_numeric_const("const x: u32 = 1;"));
    assert!(!is_numeric_const("pubconst X: u32 = 1;"));
    assert!(!is_numeric_const("pub() const X: u32 = 1;"));
    assert!(!is_numeric_const("pub(Crate) const X: u32 = 1;"));
    assert!(!is_numeric_const("pub(crate const X: u32 = 1;"));
    assert!(!is_numeric_const("constX: u32 = 1;"));
    assert!(!is_numeric_const("const 1X: u32 = 1;"));
    assert!(!is_numeric_const("const X u32 = 1;"));
    assert!(!is_numeric_const("// const X: u32 = 1;"));
    assert!(!is_numeric_const("static X: u32 = 1;"));
    assert!(!is_numeric_const(""));
}

#[test]
fn tunable_markers_are_parsed_with_key_and_planned_flag() {
    assert_eq!(
        find_tunable("x // tunable: a.b_c1"),
        Some(("a.b_c1".into(), false))
    );
    assert_eq!(
        find_tunable("x // tunable:a.b (planned)"),
        Some(("a.b".into(), true))
    );
    assert_eq!(
        find_tunable("x // tunable: a.b(planned)"),
        Some(("a.b".into(), true))
    );
    assert_eq!(
        find_tunable("x // tunable: a.b (other)"),
        Some(("a.b".into(), false))
    );
    assert_eq!(find_tunable("x // tunable: \n"), None);
    assert_eq!(find_tunable("x // tunable: UPPER"), None);
    assert_eq!(find_tunable("x // tunable:"), None);
    assert_eq!(find_tunable("no marker"), None);
}

#[test]
fn the_first_usable_tunable_marker_wins() {
    assert_eq!(
        find_tunable("tunable: \ntunable: k.x"),
        Some(("k.x".into(), false))
    );
    assert_eq!(
        find_tunable("tunable: a\ntunable: b"),
        Some(("a".into(), false))
    );
}

#[test]
fn fixed_needs_a_reason_on_the_same_line() {
    assert!(has_fixed_reason("x // fixed: format"));
    assert!(has_fixed_reason("x // fixed:   spaced"));
    assert!(!has_fixed_reason("x // fixed:"));
    assert!(!has_fixed_reason("x // fixed:   \n// next line reason"));
    assert!(!has_fixed_reason("x // fixed-constants: reason"));
    assert!(has_fixed_reason("// fixed:\n// fixed: second works"));
}

#[test]
fn declared_keys_are_read_from_spec_constructor_calls() {
    let text = "Spec::new(\"a.b\", 1)\nSpec::new(\n  \"c_d.e\"\n)\nSpec::new(\"UPPER\")\nSpec::new(name)\nSpec::new(\"\")\nSpec::new(\"open";
    assert_eq!(declared_keys(text), ["a.b", "c_d.e"]);
}

#[test]
fn a_fixed_constant_passes_with_a_summary() {
    let (failed, lines) = lines_of_report("pub const A: u32 = 1; // fixed: format\n", "0\n");
    assert!(!failed);
    assert_eq!(
        lines,
        [
            "constants: 1  fixed: 1  tunable declared: 0  tunable planned: 0 (baseline 0)  unclassified: 0",
            "tunables OK"
        ]
    );
}

#[test]
fn marker_on_the_comment_lines_above_counts_and_a_blank_line_breaks_the_chain() {
    let above = "// fixed: reason\n// more words\nconst A: u32 = 1;\n";
    assert!(!lines_of_report(above, "0").0);
    let gap = "// fixed: reason\n\nconst A: u32 = 1;\n";
    let (failed, lines) = lines_of_report(gap, "0");
    assert!(failed);
    assert_eq!(
        lines[1],
        "unclassified constant: crates/a/src/lib.rs:3  const A: u32 = 1;"
    );
}

#[test]
fn an_unclassified_constant_fails_with_place_and_text() {
    let (failed, lines) = lines_of_report("\n    pub const A: f64 = 1.0;\n", "0");
    assert!(failed);
    assert_eq!(
        lines,
        [
            "constants: 1  fixed: 0  tunable declared: 0  tunable planned: 0 (baseline 0)  unclassified: 1",
            "unclassified constant: crates/a/src/lib.rs:2  pub const A: f64 = 1.0;"
        ]
    );
}

#[test]
fn a_bare_fixed_with_a_comment_on_the_next_line_does_not_count() {
    let (failed, _) = lines_of_report("// fixed:\n// reason\nconst A: u32 = 1;\n", "0");
    assert!(failed);
}

#[test]
fn a_declared_tunable_counts_and_an_undeclared_one_is_a_problem() {
    let declared = Fixture::new()
        .with("crates/a/src/lib.rs", "const A: u32 = 1; // tunable: x.y\n")
        .with("crates/a/src/spec.rs", "fn s() { Spec::new(\"x.y\"); }\n")
        .with("scripts/tunables-baseline.txt", "0");
    let report = check(&declared.repo()).unwrap();
    assert!(!report.failed());
    assert!(report.lines()[0].contains("tunable declared: 1"));

    let (failed, lines) = lines_of_report("const A: u32 = 1; // tunable: x.y\n", "0");
    assert!(failed);
    assert_eq!(
        lines[1],
        "crates/a/src/lib.rs:1 marks tunable 'x.y' but no Spec::new(\"x.y\") exists (write (planned) or declare it)"
    );
}

#[test]
fn a_spec_in_a_test_file_does_not_declare_a_key() {
    let fixture = Fixture::new()
        .with("crates/a/src/lib.rs", "const A: u32 = 1; // tunable: x.y\n")
        .with("crates/a/src/lib_tests.rs", "Spec::new(\"x.y\")\n")
        .with("crates/a/tests/it.rs", "Spec::new(\"x.y\")\n")
        .with("scripts/tunables-baseline.txt", "0");
    assert!(check(&fixture.repo()).unwrap().failed());
}

#[test]
fn planned_tunables_are_a_ratchet() {
    let source = "const A: u32 = 1; // tunable: x.y (planned)\nconst B: u32 = 2; // tunable: x.z (planned)\n";
    let (failed, lines) = lines_of_report(source, "1");
    assert!(failed);
    assert_eq!(
        lines[1],
        "planned tunables grew from 1 to 2; declare a Spec or mark the constant fixed"
    );
    let (failed, _) = lines_of_report(source, "2");
    assert!(!failed);
    let (failed, lines) = lines_of_report(source, "3");
    assert!(!failed);
    assert_eq!(
        lines[1],
        "note: planned tunables fell to 2; lower scripts/tunables-baseline.txt"
    );
    assert_eq!(lines[2], "tunables OK");
}

#[test]
fn a_file_level_marker_in_the_first_forty_lines_covers_every_constant() {
    let early = format!(
        "// fixed-constants: layout\n{}const A: u32 = 1;\n",
        "\n".repeat(38)
    );
    assert!(!lines_of_report(&early, "0").0);
    let late = format!(
        "{}// fixed-constants: layout\nconst A: u32 = 1;\n",
        "\n".repeat(40)
    );
    assert!(lines_of_report(&late, "0").0);
}

#[test]
fn constants_after_the_test_module_start_are_not_checked() {
    let source = "const A: u32 = 1; // fixed: x\n#[cfg(test)]\nmod t {}\nconst B: u32 = 2;\n";
    let (failed, lines) = lines_of_report(source, "0");
    assert!(!failed);
    assert!(lines[0].starts_with("constants: 1 "));
}

#[test]
fn test_files_and_other_folders_are_not_checked() {
    let fixture = Fixture::new()
        .with("crates/a/src/x_tests.rs", "const A: u32 = 1;\n")
        .with("crates/a/tests/t.rs", "const A: u32 = 1;\n")
        .with("crates/a/benches/b.rs", "const A: u32 = 1;\n")
        .with("examples/e/main.rs", "const A: u32 = 1;\n")
        .with("scripts/tunables-baseline.txt", "0");
    let report = check(&fixture.repo()).unwrap();
    assert!(!report.failed());
    assert!(report.lines()[0].starts_with("constants: 0 "));
}

#[test]
fn a_tunable_marker_wins_over_a_fixed_one() {
    let (failed, lines) = lines_of_report(
        "const A: u32 = 1; // fixed: a // tunable: p.q (planned)\n",
        "1",
    );
    assert!(!failed);
    assert!(lines[0].contains("tunable planned: 1"));
}

#[test]
fn a_missing_or_malformed_baseline_cannot_run() {
    let fixture = Fixture::new().with("crates/a/src/lib.rs", "");
    assert!(check(&fixture.repo()).is_err());
    let bad = Fixture::new().with("scripts/tunables-baseline.txt", "many");
    assert!(check(&bad.repo()).is_err());
}

#[test]
fn findings_come_in_file_and_line_order() {
    let fixture = Fixture::new()
        .with("crates/b/src/lib.rs", "const A: u32 = 1;\n")
        .with(
            "crates/a/src/lib.rs",
            "\nconst A: u32 = 1;\nconst B: u32 = 1;\n",
        )
        .with("scripts/tunables-baseline.txt", "0");
    let report = check(&fixture.repo()).unwrap();
    assert!(report.lines()[1].contains("crates/a/src/lib.rs:2"));
    assert!(report.lines()[2].contains("crates/a/src/lib.rs:3"));
    assert!(report.lines()[3].contains("crates/b/src/lib.rs:1"));
}
