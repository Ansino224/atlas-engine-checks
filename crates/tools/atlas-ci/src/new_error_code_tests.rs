use atlas_core::fuzz::mutations;

use crate::new_error_code::{
    check_template, insert_entry, insert_sample, next_number, parse_args, parse_entries,
    parse_entry_line, retired_numbers, scaffold, validate, Defined, Spec, SAMPLES_FILE,
};
use crate::test_support::Fixture;

const ERRORS: &str = "//! Error registry.\n\nuse atlas_core::define_errors;\n\ndefine_errors! {\n    REGISTRY;\n    FIRST = \"WIDGET\", 1, Usage, Error, \"First {x}\", \"Do it.\";\n    SECOND = \"WIDGET\", 3, Content, Warning, \"Second\", \"Fix it.\";\n    OTHER = \"GADGET\", 1, Usage, Error, \"Other\", \"Do.\";\n}\n\n#[cfg(test)]\nmod tests {}\n";
const SAMPLES: &str = "const TODO_SAMPLE: &str = \"todo\";\npub const NO_SAMPLE: &[(&str, &str)] = &[\n    (\"ATL-GADGET-0001\", ENV),\n    (\"ATL-WIDGET-0003\", ENV),\n];\n";
const LIB: &str = "vec![(\"atlas-widget\", a::REGISTRY),]";

fn spec() -> Spec {
    Spec {
        krate: "atlas-widget".into(),
        domain: "WIDGET".into(),
        name: "BRAND_NEW".into(),
        kind: "Usage".into(),
        severity: "Error".into(),
        message: "Brand `{thing}` is new".into(),
        hint: "Do the other thing.".into(),
        no_sample: None,
        no_regen: true,
        number: None,
    }
}

fn tree() -> Fixture {
    Fixture::new()
        .with("Cargo.toml", "[workspace]\n")
        .with("crates/core/atlas-widget/src/errors.rs", ERRORS)
        .with(
            "crates/core/atlas-other/src/errors.rs",
            ERRORS.replace("WIDGET", "OTH").as_str(),
        )
        .with(SAMPLES_FILE, SAMPLES)
        .with("crates/tools/atlas-explain/src/lib.rs", LIB)
        .with(
            "docs/errors/retired.txt",
            "# retired\nATL-WIDGET-0007  # gone\n",
        )
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn entries_are_read_from_the_macro_lines_only() {
    let all = parse_entries(ERRORS);
    assert_eq!(all.len(), 3);
    assert_eq!(
        all[1],
        Defined {
            name: "SECOND".into(),
            domain: "WIDGET".into(),
            number: 3
        }
    );
    assert!(parse_entry_line("    REGISTRY;").is_none());
    assert!(parse_entry_line("// X = \"A\", 1,").is_none());
    assert!(parse_entry_line("    x = \"A\", 1, U").is_none());
    assert!(parse_entry_line("    X = \"A\", 99999, U").is_none());
}

#[test]
fn the_next_number_is_above_defined_and_retired_ones() {
    let all = parse_entries(ERRORS);
    assert_eq!(next_number("WIDGET", &all, &[]).unwrap(), 4);
    assert_eq!(next_number("WIDGET", &all, &[7]).unwrap(), 8);
    assert_eq!(next_number("NEW", &all, &[]).unwrap(), 1);
    assert_eq!(
        retired_numbers(
            "ATL-WIDGET-0007 # x\n#ATL-WIDGET-0009\nATL-OTHER-0002\nbad\n",
            "WIDGET"
        ),
        vec![7]
    );
    let full = [Defined {
        name: "A".into(),
        domain: "D".into(),
        number: 9999,
    }];
    assert!(next_number("D", &full, &[]).is_err());
}

#[test]
fn numbers_are_monotonic_and_never_collide() {
    let mut defined: Vec<Defined> = Vec::new();
    let mut last = 0_u16;
    let mut seed = 12_345_u64; // fixed: a seed
    for i in 0..300 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let retired: Vec<u16> = if seed.is_multiple_of(5) {
            vec![last + 1 + u16::try_from(seed % 3).unwrap()]
        } else {
            vec![]
        };
        let n = next_number("D", &defined, &retired).unwrap();
        assert!(n > last, "step {i}");
        assert!(!defined.iter().any(|d| d.number == n) && !retired.contains(&n));
        defined.push(Defined {
            name: format!("N{i}"),
            domain: "D".into(),
            number: n,
        });
        last = n;
    }
}

#[test]
fn the_entry_goes_after_the_last_entry_of_its_domain_and_nothing_else_changes() {
    let out = insert_entry(ERRORS, &spec(), 4).unwrap();
    let want = "    SECOND = \"WIDGET\", 3, Content, Warning, \"Second\", \"Fix it.\";\n    BRAND_NEW = \"WIDGET\", 4, Usage, Error, \"Brand `{thing}` is new\", \"Do the other thing.\";\n    OTHER";
    assert!(out.contains(want), "{out}");
    assert_eq!(out.lines().count(), ERRORS.lines().count() + 1);
    let mut other = spec();
    other.domain = "NEWDOM".into();
    let out = insert_entry(ERRORS, &other, 1).unwrap();
    assert!(
        out.contains("\"Do.\";\n    BRAND_NEW = \"NEWDOM\", 1, Usage, Error, \"Brand `{thing}` is new\", \"Do the other thing.\";\n}\n"),
        "{out}"
    );
}

#[test]
fn crlf_files_keep_their_line_endings_and_a_duplicate_name_is_refused() {
    let crlf = ERRORS.replace('\n', "\r\n");
    let out = insert_entry(&crlf, &spec(), 4).unwrap();
    assert_eq!(out.matches('\n').count(), out.matches("\r\n").count());
    let mut dup = spec();
    dup.name = "FIRST".into();
    assert!(insert_entry(ERRORS, &dup, 4)
        .unwrap_err()
        .contains("already exists"));
    assert!(insert_entry("no macro here\n", &spec(), 1).is_err());
    assert!(insert_entry("define_errors! {\n  X = \"A\", 1, U\n", &spec(), 1).is_err());
}

#[test]
fn a_sample_row_goes_in_code_order_with_the_todo_constant_or_the_reason() {
    let todo = insert_sample(SAMPLES, &spec(), 4).unwrap();
    assert!(
        todo.contains("(\"ATL-WIDGET-0003\", ENV),\n    (\"ATL-WIDGET-0004\", TODO_SAMPLE),\n];"),
        "{todo}"
    );
    let mut with_reason = spec();
    with_reason.no_sample = Some("needs a device".into());
    let r = insert_sample(SAMPLES, &with_reason, 1).unwrap();
    assert!(
        r.contains("(\"ATL-WIDGET-0001\", \"needs a device\"),\n    (\"ATL-WIDGET-0003\""),
        "{r}"
    );
    let first = insert_sample(SAMPLES, &spec(), 1).unwrap();
    assert!(first.contains("TODO_SAMPLE),\n    (\"ATL-WIDGET-0003\""));
    assert!(insert_sample(SAMPLES, &spec(), 3)
        .unwrap_err()
        .contains("already mentions"));
    assert!(insert_sample(
        "pub const NO_SAMPLE: &[(&str, &str)] = &[\n];\n",
        &spec(),
        4
    )
    .unwrap_err()
    .contains("TODO_SAMPLE"));
    assert!(insert_sample("nothing\n", &with_reason, 4).is_err());
}

#[test]
fn invalid_input_is_refused_with_a_reason() {
    let bad = |f: fn(&mut Spec)| {
        let mut s = spec();
        f(&mut s);
        validate(&s).unwrap_err()
    };
    assert!(bad(|s| s.name = "lower".into()).contains("--name"));
    assert!(bad(|s| s.name = String::new()).contains("--name"));
    assert!(bad(|s| s.domain = "lower".into()).contains("--domain"));
    assert!(bad(|s| s.domain = "TOOLONGDOM".into()).contains("--domain"));
    assert!(bad(|s| s.kind = "usage".into()).contains("--kind"));
    assert!(bad(|s| s.severity = "Fatally".into()).contains("--severity"));
    assert!(bad(|s| s.message = String::new()).contains("empty"));
    assert!(bad(|s| s.message = "bad {Upper}".into()).contains("placeholder"));
    assert!(bad(|s| s.message = "stray } brace".into()).contains("unmatched"));
    assert!(bad(|s| s.message = "say \"hi\"".into()).contains("--message"));
    assert!(bad(|s| s.hint = "back\\slash".into()).contains("--hint"));
    assert!(bad(|s| s.hint = "caf\u{e9}".into()).contains("--hint")); // lang-ignore
    assert!(bad(|s| s.hint = String::new()).contains("needs a --hint"));
    assert!(bad(|s| s.no_sample = Some("  ".into())).contains("reason"));
    let mut bug = spec();
    bug.kind = "Bug".into();
    bug.hint = String::new();
    assert!(validate(&bug).is_ok(), "a bug needs no hint");
    let mut info = spec();
    info.severity = "Info".into();
    info.hint = String::new();
    assert!(validate(&info).is_ok());
    assert!(validate(&spec()).is_ok());
}

#[test]
fn the_template_check_agrees_with_the_registry_check_of_atlas_core() {
    let corpus = [
        "plain", "a {x} b", "{x}{y}", "{}", "{X}", "{1a}", "{_ok}", "{a", "a}", "{a b}", "{x} {x}",
        "{{x}}", "`{x}`", "{x_1}", "x{",
    ];
    for template in corpus {
        let message: &'static str = Box::leak(template.to_string().into_boxed_str());
        let info = atlas_core::ErrorInfo {
            code: atlas_core::ErrorCode::new("T", 1),
            kind: atlas_core::Kind::Usage,
            severity: atlas_core::Severity::Error,
            message,
            hint: "h",
        };
        let theirs = atlas_core::validate_registry(&[info]);
        assert_eq!(
            theirs.is_ok(),
            check_template(template).is_ok(),
            "{template:?}"
        );
    }
}

#[test]
fn kinds_and_severities_are_the_ones_of_atlas_core() {
    use atlas_core::{Kind, Severity};
    for kind in [
        Kind::Bug,
        Kind::Usage,
        Kind::Content,
        Kind::Environment,
        Kind::External,
    ] {
        // An exhaustive match: a new variant stops this test from compiling.
        let name = match kind {
            Kind::Bug => "Bug",
            Kind::Usage => "Usage",
            Kind::Content => "Content",
            Kind::Environment => "Environment",
            Kind::External => "External",
        };
        let mut s = spec();
        s.kind = name.into();
        assert!(validate(&s).is_ok(), "{name}");
    }
    for severity in [
        Severity::Info,
        Severity::Warning,
        Severity::Error,
        Severity::Fatal,
    ] {
        let name = match severity {
            Severity::Info => "Info",
            Severity::Warning => "Warning",
            Severity::Error => "Error",
            Severity::Fatal => "Fatal",
        };
        let mut s = spec();
        s.severity = name.into();
        assert!(validate(&s).is_ok(), "{name}");
    }
}

#[test]
fn arguments_are_parsed_in_both_forms_and_required_ones_checked() {
    let full = words(&[
        "--crate",
        "atlas-widget",
        "--domain=WIDGET",
        "--name",
        "N",
        "--kind",
        "Usage",
        "--severity",
        "Error",
        "--message",
        "m",
        "--hint",
        "h",
        "--no-sample",
        "why",
        "--no-regen",
    ]);
    let s = parse_args(&full).unwrap();
    assert_eq!(
        (s.krate.as_str(), s.domain.as_str(), s.hint.as_str()),
        ("atlas-widget", "WIDGET", "h")
    );
    assert_eq!(s.no_sample.as_deref(), Some("why"));
    assert!(s.no_regen);
    assert!(parse_args(&words(&["--crate", "x"]))
        .unwrap_err()
        .contains("required"));
    assert!(parse_args(&words(&["--bogus", "x"])).is_err());
    assert!(parse_args(&words(&["--crate"])).is_err());
    assert!(parse_args(&words(&["--no-sample"])).is_err());
}

#[test]
fn damaged_arguments_and_files_never_panic() {
    let base = "--crate atlas-widget --domain=WIDGET --name N --kind Usage --severity Error --message {m} --hint h --no-sample r";
    for bytes in mutations(base.as_bytes(), 5_000) {
        let text = String::from_utf8_lossy(&bytes).to_string();
        let list: Vec<String> = text.split(' ').map(str::to_string).collect();
        if let Ok(s) = parse_args(&list) {
            let _ = validate(&s);
        }
    }
    for bytes in mutations(ERRORS.as_bytes(), 5_000) {
        let text = String::from_utf8_lossy(&bytes).to_string();
        let _ = parse_entries(&text);
        let _ = insert_entry(&text, &spec(), 4);
    }
    for bytes in mutations(SAMPLES.as_bytes(), 5_000) {
        let text = String::from_utf8_lossy(&bytes).to_string();
        let _ = insert_sample(&text, &spec(), 4);
        let _ = retired_numbers(&text, "WIDGET");
    }
}

#[test]
fn scaffold_numbers_from_the_whole_workspace_and_the_retired_list() {
    let fx = tree();
    let plan = scaffold(&fx.repo(), &spec()).unwrap();
    assert_eq!(plan.code, "ATL-WIDGET-0008", "retired 7 is never reused");
    assert!(plan.errors_text.contains("BRAND_NEW = \"WIDGET\", 8,"));
    assert!(plan
        .samples_text
        .contains("(\"ATL-WIDGET-0008\", TODO_SAMPLE),"));
}

#[test]
fn scaffold_refuses_unknown_unlisted_and_foreign_domain_cases() {
    let fx = tree();
    let mut s = spec();
    s.krate = "atlas-nothing".into();
    assert!(scaffold(&fx.repo(), &s)
        .unwrap_err()
        .contains("no src/errors.rs"));
    let mut s = spec();
    s.domain = "OTH".into();
    assert!(scaffold(&fx.repo(), &s)
        .unwrap_err()
        .contains("belongs to crate"));
    let unlisted = tree().with("crates/tools/atlas-explain/src/lib.rs", "vec![]");
    assert!(scaffold(&unlisted.repo(), &spec())
        .unwrap_err()
        .contains("not listed"));
    let mut dup = spec();
    dup.name = "FIRST".into();
    assert!(scaffold(&fx.repo(), &dup).is_err());
}

#[test]
fn run_writes_both_files_and_a_second_run_gets_the_next_number() {
    let fx = tree();
    let mut list = words(&[
        "--crate",
        "atlas-widget",
        "--domain",
        "WIDGET",
        "--name",
        "ONE",
        "--kind",
        "Usage",
        "--severity",
        "Error",
        "--message",
        "One",
        "--hint",
        "h",
        "--no-regen",
    ]);
    let report = crate::new_error_code::run(&fx.repo(), &list).unwrap();
    assert!(report.lines()[1].starts_with("TODO: ATL-WIDGET-0008"));
    list[5] = "TWO".into();
    crate::new_error_code::run(&fx.repo(), &list).unwrap();
    let errors = fx
        .repo()
        .read_text("crates/core/atlas-widget/src/errors.rs")
        .unwrap();
    assert!(errors.contains("ONE = \"WIDGET\", 8,") && errors.contains("TWO = \"WIDGET\", 9,"));
    let again = crate::new_error_code::run(&fx.repo(), &list);
    assert!(again.unwrap_err().contains("already exists"));
}

#[test]
fn a_bare_word_with_an_equals_sign_is_not_a_flag() {
    let err = parse_args(&words(&["foo=bar"])).unwrap_err();
    assert!(err.contains("unknown argument 'foo=bar'"), "{err}");
    assert!(
        parse_args(&words(&["--crate=a=b"])).is_err(),
        "required flags are still missing"
    );
}

#[test]
fn a_domain_of_eight_characters_is_fine_and_nine_is_not() {
    let mut s = spec();
    s.domain = "ABCDEFGH".into();
    assert!(validate(&s).is_ok());
    s.domain = "ABCDEFGHI".into();
    assert!(validate(&s).unwrap_err().contains("--domain"));
}

#[test]
fn a_quote_is_refused_but_other_printable_characters_pass() {
    let mut s = spec();
    s.hint = "Use `x` (see 'y'); {z} ~!".into();
    assert!(validate(&s).is_ok());
    s.hint = "a\"b".into();
    assert!(validate(&s).is_err());
}

#[test]
fn only_files_named_errors_rs_directly_under_a_crate_source_folder_count_as_registries() {
    let fx = tree()
        .with(
            "crates/core/atlas-widget/src/nested/errors.rs",
            "X = \"WIDGET\", 50, U
",
        )
        .with(
            "crates/core/atlas-widget/src/old_errors.rs",
            "Y = \"WIDGET\", 60, U
",
        )
        .with(
            "crates/atlas-widget/src/errors.rs",
            "Z = \"WIDGET\", 70, U
",
        );
    let plan = scaffold(&fx.repo(), &spec()).unwrap();
    assert_eq!(plan.code, "ATL-WIDGET-0008");
}

#[test]
fn the_entry_scan_stops_at_the_closing_brace_of_the_block() {
    let text = "define_errors! {
    A = \"D\", 1, Usage, Error, \"m\", \"h\";
}
const LATER: X = \"D\", 5,
";
    let mut s = spec();
    s.domain = "D".into();
    let out = insert_entry(text, &s, 2).unwrap();
    assert!(
        out.contains(
            "\"h\";
    BRAND_NEW = \"D\", 2,"
        ),
        "{out}"
    );
    assert!(out.ends_with(
        "}
const LATER: X = \"D\", 5,
"
    ));
}

#[test]
fn new_error_code_takes_a_free_number() {
    // L-ci-18: a design that reserves numbers (the UI table of ui-runtime section 19) needed a
    // hand registration.
    let fx = tree();
    let chosen = |number: u16| Spec {
        number: Some(number),
        ..spec()
    };
    let plan = scaffold(&fx.repo(), &chosen(2)).unwrap();
    assert_eq!(plan.code, "ATL-WIDGET-0002", "a gap below the highest");
    assert!(plan.errors_text.contains("BRAND_NEW = \"WIDGET\", 2,"));
    let fresh = Spec {
        domain: "FRESH".into(),
        number: Some(3),
        ..spec()
    };
    assert_eq!(scaffold(&fx.repo(), &fresh).unwrap().code, "ATL-FRESH-0003");
    for (taken, why) in [(1, "taken"), (3, "taken"), (7, "retired"), (0, "1 to 9999")] {
        let error = scaffold(&fx.repo(), &chosen(taken)).unwrap_err();
        assert!(error.contains(why), "{taken}: {error}");
    }
    assert_eq!(
        parse_args(&words(&[
            "--crate",
            "c",
            "--domain",
            "D",
            "--name",
            "N",
            "--kind",
            "Usage",
            "--severity",
            "Error",
            "--message",
            "m",
            "--number",
            "12"
        ]))
        .unwrap()
        .number,
        Some(12)
    );
    for bad in ["x", "0", "10000", "-1"] {
        let error = parse_args(&words(&[
            "--crate",
            "c",
            "--domain",
            "D",
            "--name",
            "N",
            "--kind",
            "Usage",
            "--severity",
            "Error",
            "--message",
            "m",
            "--number",
            bad,
        ]))
        .unwrap_err();
        assert!(error.contains("--number"), "{bad}: {error}");
    }
}

#[test]
fn the_todo_note_names_the_sample_files_of_today() {
    // L-ci-28: the note still sent the author to samples.rs (rows and programs moved 2026-11-29).
    let note = crate::new_error_code::todo_note("ATL-WIDGET-0008", "WIDGET");
    assert!(note.contains("samples/rows_widget.rs"), "{note}");
    assert!(note.contains("samples/programs_"), "{note}");
    assert!(note.contains("atlas-ci regen"), "{note}");
}
