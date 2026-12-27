use crate::doctests::{check_with, doc_tests_off, runnable_examples, test_free_bins};
use crate::layers::Package;
use crate::select::Workspace;
use crate::test_support::Fixture;

#[test]
fn the_lib_section_turns_doc_tests_off() {
    assert!(doc_tests_off(
        "[package]\nname = \"a\"\n\n[lib]\ndoctest = false\n"
    ));
    assert!(doc_tests_off(
        "[lib]\npath = \"src/lib.rs\"\ndoctest=false # fast\n"
    ));
    assert!(!doc_tests_off("[package]\nname = \"a\"\n"));
    assert!(!doc_tests_off("[lib]\ndoctest = true\n"));
    // the same key in another table is not the library's
    assert!(!doc_tests_off("[[bin]]\nname = \"x\"\ndoctest = false\n"));
    assert!(!doc_tests_off(
        "[lib]\npath = \"src/lib.rs\"\n\n[[test]]\nname = \"t\"\ndoctest = false\n"
    ));
    assert!(!doc_tests_off("[lib]\n# doctest = false\n"));
}

#[test]
fn a_plain_or_rust_fence_in_a_doc_comment_is_a_doc_test() {
    let text = "//! Crate.\n//!\n//! ```\n//! let x = 1;\n//! ```\n\n/// Item.\n///\n/// ```rust,no_run\n/// f();\n/// ```\npub fn f() {}\n";
    assert_eq!(runnable_examples(text), [3, 9]);
}

#[test]
fn other_languages_ignored_blocks_and_plain_comments_are_not_doc_tests() {
    let text = "/// ```text\n/// not rust\n/// ```\n/// ```ignore\n/// skipped\n/// ```\n/// ```rust,ignore\n/// skipped too\n/// ```\n/// ```toml\n/// a = 1\n/// ```\n// ```\n// a plain comment\n// ```\nconst S: &str = \"```\";\n";
    assert!(
        runnable_examples(text).is_empty(),
        "{:?}",
        runnable_examples(text)
    );
}

#[test]
fn attributes_keep_a_block_rust_and_tildes_open_a_block_too() {
    let text = "/// ```should_panic\n/// x\n/// ```\n/// ```compile_fail,E0308\n/// x\n/// ```\n/// ~~~\n/// x\n/// ~~~\n/// ```text,rust\n/// x\n/// ```\n";
    assert_eq!(runnable_examples(text), [1, 4, 7, 10]);
}

#[test]
fn a_closing_fence_is_not_read_as_an_opening_one() {
    // the second ``` closes the first block; the lines between are code, not fences
    let text = "/// ```text\n/// ```\n/// ```\n/// x\n/// ```\n";
    assert_eq!(runnable_examples(text), [3]);
}

#[test]
fn documentation_pulled_from_a_file_counts_as_an_example() {
    assert_eq!(
        runnable_examples("#![doc = include_str!(\"../README.md\")]\n"),
        [1]
    );
}

fn crate_with(manifest: &str, lib: &str) -> (Fixture, Workspace) {
    let dir = Fixture::new()
        .with("crates/core/a/Cargo.toml", manifest)
        .with("crates/core/a/src/lib.rs", lib)
        .with(
            "crates/core/a/src/lib_tests.rs",
            "/// ```\n/// in a test file\n/// ```\nfn t() {}\n",
        );
    let ws = Workspace::from_packages(&[Package {
        name: "a".into(),
        manifest: "crates/core/a/Cargo.toml".into(),
        ..Package::default()
    }]);
    (dir, ws)
}

const OFF: &str = "[package]\nname = \"a\"\n\n[lib]\ndoctest = false\n"; // fixed: a test manifest

#[test]
fn doc_tests_off_with_an_example_fails_and_names_the_line() {
    let (dir, ws) = crate_with(
        OFF,
        "//! A.\n//!\n//! ```\n//! a::f();\n//! ```\npub fn f() {}\n",
    );
    let report = check_with(&dir.repo(), &ws);
    assert!(report.failed());
    let text = report.lines().join("\n");
    assert!(text.contains("crates/core/a/src/lib.rs:3"), "{text}");
    assert!(text.contains("doctest = false"), "{text}");
}

#[test]
fn doc_tests_off_without_an_example_passes_and_test_files_do_not_count() {
    let (dir, ws) = crate_with(OFF, "//! A.\npub fn f() {}\n");
    let report = check_with(&dir.repo(), &ws);
    assert!(!report.failed(), "{}", report.lines().join("\n"));
}

#[test]
fn doc_tests_on_never_fails() {
    let (dir, ws) = crate_with(
        "[package]\nname = \"a\"\n",
        "//! ```\n//! a::f();\n//! ```\npub fn f() {}\n",
    );
    assert!(!check_with(&dir.repo(), &ws).failed());
}

#[test]
fn the_real_repository_loses_no_doc_test() {
    let repo = crate::test_support::real_repo();
    let ws = Workspace::from_packages(&crate::layers::load_packages(&repo).unwrap());
    let report = check_with(&repo, &ws);
    assert!(!report.failed(), "{}", report.lines().join("\n"));
}

fn bin_crate(manifest: &str, main: &str) -> (Fixture, Workspace) {
    let dir = Fixture::new()
        .with("crates/tools/b/Cargo.toml", manifest)
        .with("crates/tools/b/src/main.rs", main)
        .with("crates/tools/b/src/args.rs", "pub fn f() {}\n");
    let ws = Workspace::from_packages(&[Package {
        name: "b".into(),
        manifest: "crates/tools/b/Cargo.toml".into(),
        ..Package::default()
    }]);
    (dir, ws)
}

const NO_TEST_BIN: &str =
    "[package]\nname = \"b\"\n\n[[bin]]\nname = \"b\"\npath = \"src/main.rs\"\ntest = false\n"; // fixed: a test manifest

#[test]
fn a_test_false_binary_has_no_tests() {
    assert_eq!(
        test_free_bins(NO_TEST_BIN, "b"),
        [("b".to_string(), "src/main.rs".to_string())]
    );
    // without a path the binary named like the package is src/main.rs, another one src/bin/<name>.rs
    assert_eq!(
        test_free_bins(
            "[package]\nname = \"b\"\n[[bin]]\nname = \"b\"\ntest = false\n[[bin]]\nname = \"c\"\ntest=false # x\n",
            "b"
        ),
        [
            ("b".to_string(), "src/main.rs".to_string()),
            ("c".to_string(), "src/bin/c.rs".to_string())
        ]
    );
    // a binary that keeps its tests, and the key in another table, are not test-free binaries
    assert!(test_free_bins("[[bin]]\nname = \"b\"\npath = \"src/main.rs\"\n", "b").is_empty());
    assert!(test_free_bins(
        "[lib]\ntest = false\n[[test]]\nname = \"t\"\ntest = false\n",
        "b"
    )
    .is_empty());

    let (dir, ws) = bin_crate(NO_TEST_BIN, "mod args;\nfn main() { args::f(); }\n");
    assert!(!check_with(&dir.repo(), &ws).failed());
    for main in [
        "fn main() {}\n#[test]\nfn t() {}\n",
        "fn main() {}\n#[cfg(test)]\nmod tests {}\n",
        "fn main() {}\n#[cfg(all(test, windows))]\nmod tests {}\n",
    ] {
        let (dir, ws) = bin_crate(NO_TEST_BIN, main);
        let report = check_with(&dir.repo(), &ws);
        assert!(report.failed(), "{main}");
        let text = report.lines().join("\n");
        assert!(text.contains("crates/tools/b/src/main.rs:"), "{text}");
        assert!(text.contains("test = false"), "{text}");
    }
    // a module of the binary counts as the binary's code
    let dir = Fixture::new()
        .with("crates/tools/b/Cargo.toml", NO_TEST_BIN)
        .with("crates/tools/b/src/main.rs", "mod args;\nfn main() {}\n")
        .with("crates/tools/b/src/args.rs", "#[test]\nfn t() {}\n");
    let report = check_with(&dir.repo(), &ws);
    assert!(report.failed());
    assert!(report
        .lines()
        .join("\n")
        .contains("crates/tools/b/src/args.rs:1"));
}

#[test]
fn the_tool_binaries_without_tests_build_no_test_harness() {
    for (manifest, package, bins) in [
        (
            include_str!("../../atlas-ci/Cargo.toml"),
            "atlas-ci",
            &["atlas-ci"][..],
        ),
        (
            include_str!("../../atlas-cli/Cargo.toml"),
            "atlas-cli",
            &["atlas", "atlas-mcp"],
        ),
        (
            include_str!("../../atlas-explain/Cargo.toml"),
            "atlas-explain",
            &["atlas-explain"],
        ),
        (
            include_str!("../../atlas-studio/Cargo.toml"),
            "atlas-studio",
            &["atlas-studio"],
        ),
    ] {
        let found: Vec<String> = test_free_bins(manifest, package)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(found, bins, "{package}");
    }
}
