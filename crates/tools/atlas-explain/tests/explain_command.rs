//! `atlas explain <code>` runs this crate's program and prints its page: the hint of every
//! diagnostic names a command that exists (EXPL-1).

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::Path;

use atlas_core::Diagnostic;

/// The `atlas-explain` program cargo built for these tests.
fn tool() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_atlas-explain"))
}

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// The lines `atlas-explain` gives for `code`, from the library.
fn page(code: &str) -> Vec<String> {
    atlas_explain::explain(&atlas_explain::registries(), code)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn atlas_explain_prints_the_page_of_a_code() {
    let outcome = atlas_cli::explain::explain_with(&args(&["explain", "ATL-CLI-0004"]), tool());
    assert_eq!(outcome.code, 0, "{outcome:?}");
    assert!(outcome.stderr.is_empty(), "{outcome:?}");
    assert_eq!(outcome.stdout, page("ATL-CLI-0004"));
    assert!(outcome.stdout[0].starts_with("ATL-CLI-0004"), "{outcome:?}");
}

#[test]
fn atlas_explain_unknown_code_is_a_coded_error() {
    let outcome = atlas_cli::explain::explain_with(&args(&["explain", "ATL-NOPE-9999"]), tool());
    assert_eq!(outcome.code, 2, "{outcome:?}");
    assert!(outcome.stdout.is_empty(), "{outcome:?}");
    assert!(
        outcome
            .stderr
            .iter()
            .any(|l| l.contains("ATL-CLI-0006") && l.contains("ATL-NOPE-9999")),
        "{outcome:?}"
    );
}

/// One code of each crate's catalogue: the command its diagnostic's hint names runs and prints
/// the page of that code.
#[test]
fn the_explain_hint_of_one_code_per_crate_runs() {
    let all = atlas_explain::registries();
    let mut ran = 0;
    for (krate, registry) in &all {
        let Some(info) = registry.first() else {
            continue;
        };
        let hint = Diagnostic::new(info, &[]).explain_command();
        let words: Vec<String> = hint.split_whitespace().map(str::to_owned).collect();
        assert_eq!(words.first().map(String::as_str), Some("atlas"), "{hint}");
        let outcome = atlas_cli::explain::explain_with(&words[1..], tool());
        assert_eq!(outcome.code, 0, "{krate}: `{hint}`: {outcome:?}");
        assert_eq!(
            outcome.stdout,
            page(&info.code.to_string()),
            "{krate}: `{hint}`"
        );
        ran += 1;
    }
    assert!(ran > 30, "only {ran} crates have codes");
}
