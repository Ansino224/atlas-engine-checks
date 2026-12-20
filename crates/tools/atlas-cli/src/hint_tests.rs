//! The first hint of a coded failure is printed under its line by `check` and `build` (L-cli-19).

use atlas_core::strip_sgr;

use crate::testutil::{doc, Scratch};
use crate::{execute, Outcome, Summary};

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn write_bytes(dir: &Scratch, relative: &str, bytes: &[u8]) {
    let full = dir.path().join(relative);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, bytes).unwrap();
}

/// The fix line a failure of the registry entry `info` gets.
fn fix(info: &atlas_core::ErrorInfo) -> String {
    format!("  fix: {}", info.hint)
}

/// The index of the line that starts with `prefix`.
fn line_of(outcome: &Outcome, prefix: &str) -> usize {
    outcome
        .stdout
        .iter()
        .position(|line| line.starts_with(prefix))
        .unwrap_or_else(|| panic!("no line starts with `{prefix}`: {:?}", outcome.stdout))
}

#[test]
fn check_prints_the_fix_line_under_a_coded_failure() {
    let dir = Scratch::new();
    dir.write("good.atl", &doc("n: 1"));
    dir.write("bad.atl", "not a document");
    let first = execute(&args(&["check"]), dir.path());
    assert_eq!(first.code, 1, "{first:?}");
    let at = line_of(&first, "error: bad.atl: ATL-FORMAT-");
    let fix_line = &first.stdout[at + 1];
    assert!(
        fix_line.starts_with("  fix: ") && fix_line.len() > "  fix: ".len(),
        "{:?}",
        first.stdout
    );
    assert_eq!(first.stdout.len(), 3, "{:?}", first.stdout);
    assert!(first.stdout[2].starts_with("atlas check: "));
    let again = execute(&args(&["check"]), dir.path());
    assert_eq!(
        again.stdout[..2],
        first.stdout[..2],
        "the cache keeps the fix"
    );
}

#[test]
fn check_prints_the_fix_for_a_damaged_png_a_bad_reference_and_a_bad_gltf() {
    let dir = Scratch::new();
    dir.write("tex/tex_aaaaa.atl", &doc("id: \"tex_aaaaa\""));
    dir.write(
        "mat.atl",
        &doc("id: \"mat_bbbbb\", map: { ref: \"tex_zzzzz\" }"),
    );
    let png = atlas_image::encode_png(2, 2, &[7; 16]).unwrap();
    write_bytes(&dir, "tex/bad.png", &png[..20]);
    write_bytes(&dir, "models/bad.gltf", b"{\"asset\":{\"ver");
    let outcome = execute(&args(&["check"]), dir.path());
    assert_eq!(outcome.code, 1, "{outcome:?}");
    for (prefix, code, info) in [
        (
            "error: tex/bad.png: ",
            "ATL-IMPORT-0002",
            &atlas_import::errors::DAMAGED_PNG,
        ),
        (
            "error: mat.atl: ",
            "ATL-ASSET-0008",
            &atlas_assets::errors::UNRESOLVED_ASSET_REF,
        ),
        (
            "error: models/bad.gltf: ",
            "ATL-IMPORT-0007",
            &atlas_import::errors::DAMAGED_MODEL,
        ),
    ] {
        let at = line_of(&outcome, prefix);
        assert!(
            outcome.stdout[at].starts_with(&format!("{prefix}{code}: ")),
            "{:?}",
            outcome.stdout
        );
        assert_eq!(outcome.stdout[at + 1], fix(info), "{:?}", outcome.stdout);
    }
    assert_eq!(outcome.stdout.len(), 7, "{:?}", outcome.stdout);
}

#[test]
fn a_failure_without_a_hint_prints_no_fix_line() {
    let mut summary = Summary {
        failures: vec![
            ("a.atl".to_owned(), "plain message".to_owned()),
            ("b.atl".to_owned(), "ATL-X-0001: with a hint".to_owned()),
        ],
        ..Summary::default()
    };
    summary.hints.insert(
        ("b.atl".to_owned(), "ATL-X-0001: with a hint".to_owned()),
        "do it".to_owned(),
    );
    assert_eq!(
        crate::cli::failure_lines(&summary),
        [
            "error: a.atl: plain message",
            "error: b.atl: ATL-X-0001: with a hint",
            "  fix: do it",
        ]
    );
    summary.hints.insert(
        ("a.atl".to_owned(), "plain message".to_owned()),
        String::new(),
    );
    assert_eq!(
        crate::cli::failure_lines(&summary).len(),
        3,
        "an empty hint is no hint"
    );
}

#[test]
fn build_prints_the_fix_line_too() {
    let dir = Scratch::new();
    dir.write("good.atl", &doc("n: 1"));
    dir.write("bad.atl", "not a document");
    let outcome = execute(&args(&["build"]), dir.path());
    assert_eq!(outcome.code, 1, "{outcome:?}");
    assert_eq!(outcome.stdout.len(), 3, "{:?}", outcome.stdout);
    assert!(outcome.stdout[0].starts_with("error: bad.atl: ATL-FORMAT-"));
    assert!(
        outcome.stdout[1].starts_with("  fix: "),
        "{:?}",
        outcome.stdout
    );
    assert_eq!(
        outcome.stdout[2],
        "atlas build: 2 documents (2 ran, 0 from the cache)"
    );
}

#[test]
fn the_fix_line_follows_the_colour_rules_and_no_colour_strips_it_cleanly() {
    let dir = Scratch::new();
    dir.write("bad.atl", "not a document");
    let plain = execute(&args(&["--colour", "never", "check"]), dir.path());
    let coloured = execute(&args(&["--colour", "always", "check"]), dir.path());
    assert!(
        coloured.stdout[1].starts_with("  \u{1b}[32mfix:\u{1b}[0m "),
        "{:?}",
        coloured.stdout
    );
    assert!(plain.stdout[1].starts_with("  fix: "), "{:?}", plain.stdout);
    assert!(!plain.stdout.join("").contains('\u{1b}'));
    let stripped: Vec<String> = coloured.stdout.iter().map(|l| strip_sgr(l)).collect();
    assert_eq!(stripped, plain.stdout);
}
