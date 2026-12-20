use crate::inputs::{check_with, covers, escapes_in, parse, resolve, Escape, FILE};
use crate::layers::Package;
use crate::select::{ExtraInput, Workspace};
use crate::test_support::Fixture;

#[test]
fn the_table_is_read_line_by_line() {
    let text = "# comment\n\natlas-explain docs/errors/**\n  atlas-mcp   docs/**  \n";
    let inputs = parse(text).unwrap();
    assert_eq!(
        inputs,
        [
            ExtraInput {
                package: "atlas-explain".into(),
                glob: "docs/errors/**".into(),
                tests_only: false
            },
            ExtraInput {
                package: "atlas-mcp".into(),
                glob: "docs/**".into(),
                tests_only: false
            },
        ]
    );
}

#[test]
fn a_third_word_tests_marks_an_input_only_the_tests_read() {
    let inputs = parse("atlas-mcp docs/** tests\natlas-explain docs/errors/**\n").unwrap();
    assert!(inputs[0].tests_only);
    assert_eq!(inputs[0].glob, "docs/**");
    assert!(!inputs[1].tests_only);
}

#[test]
fn a_malformed_line_names_its_number() {
    for bad in [
        "only-one-word\n",
        "a b c\n",
        "a b tests extra\n",
        "a b test\n",
    ] {
        let message = parse(&format!("# ok\n{bad}")).unwrap_err();
        assert!(message.starts_with(&format!("{FILE}:2:")), "{message}");
    }
}

#[test]
fn paths_fold_dots() {
    assert_eq!(resolve("crates/core/a", "../../../docs/x.md"), "docs/x.md");
    assert_eq!(
        resolve("crates/core/a", "./tests/data"),
        "crates/core/a/tests/data"
    );
    assert_eq!(
        resolve("a", "../../.."),
        "",
        "above the root stays at the root"
    );
}

#[test]
fn a_pattern_covers_the_places_it_can_reach_into() {
    assert!(covers("docs/**", "docs"));
    assert!(covers("docs/reference/x.html", "docs/reference"));
    assert!(
        covers("docs/reference/x.html", ""),
        "the root contains everything"
    );
    assert!(covers("crates/*/*/src/lib.rs", "crates/tools"));
    assert!(!covers("docs/x.md", "crates"));
    assert!(!covers("docs/x.md", "docs/x.md/deeper"));
    assert!(covers("**", "anything/at/all"));
}

#[test]
fn a_manifest_dir_join_that_leaves_the_package_is_found() {
    let text = "fn t() {\n    let p = std::path::Path::new(env!(\"CARGO_MANIFEST_DIR\"))\n        .join(\"../../../docs/reference/ui-gallery.html\");\n}\n";
    let found = escapes_in("crates/framework/ui/src/t.rs", text, "crates/framework/ui");
    assert_eq!(
        found,
        [Escape {
            line: 2,
            place: "docs/reference/ui-gallery.html".into()
        }]
    );
}

#[test]
fn an_include_is_relative_to_its_source_file() {
    let inside = escapes_in(
        "p/src/a.rs",
        "const S: &str = include_str!(\"x.css\");\n",
        "p",
    );
    assert!(inside.is_empty());
    let also_inside = escapes_in(
        "p/src/a.rs",
        "const S: &str = include_str!(\"../golden/a.atl\");\n",
        "p",
    );
    assert!(also_inside.is_empty(), "p/golden is inside the package");
    let out = escapes_in(
        "p/src/a.rs",
        "const S: &str = include_str!(\"../../docs/a.md\");\n",
        "p",
    );
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].place, "docs/a.md");
}

#[test]
fn reads_inside_the_package_and_prose_are_not_findings() {
    let text = "// env!(\"CARGO_MANIFEST_DIR\") .join(\"../../x\") in a comment\nlet p = concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/tests/reference\");\nlet n = \"open docs\";\n";
    assert!(escapes_in("p/src/t.rs", text, "p").is_empty());
}

#[test]
fn a_chain_of_joins_is_followed_and_words_with_spaces_are_ignored() {
    let text = "let r = Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"..\").join(\"..\").expect(\"cannot read it\");\n";
    let found = escapes_in("a/b/c/src/t.rs", text, "a/b/c");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].place, "a");
}

fn workspace_and_repo(declared: &str) -> (Fixture, Workspace, Vec<ExtraInput>) {
    let dir = Fixture::new()
        .with(
            "crates/core/a/src/lib.rs",
            "fn t() { let _ = env!(\"CARGO_MANIFEST_DIR\").to_string() + \"/../../../docs/shared.md\"; }\n",
        )
        .with("docs/shared.md", "shared\n")
        .with("crates/core/b/src/lib.rs", "pub fn f() {}\n");
    let ws = Workspace::from_packages(&[
        Package {
            name: "a".into(),
            manifest: "crates/core/a/Cargo.toml".into(),
            ..Package::default()
        },
        Package {
            name: "b".into(),
            manifest: "crates/core/b/Cargo.toml".into(),
            ..Package::default()
        },
    ]);
    let extras = parse(declared).unwrap();
    (dir, ws, extras)
}

#[test]
fn an_undeclared_read_outside_the_package_fails_the_check() {
    let (dir, ws, extras) = workspace_and_repo("");
    let report = check_with(&dir.repo(), &ws, &extras);
    assert!(report.failed());
    let text = report.lines().join("\n");
    assert!(
        text.contains("crates/core/a/src/lib.rs:1: reads docs/shared.md"),
        "{text}"
    );
    assert!(text.contains("'a <glob>'"), "{text}");
}

#[test]
fn a_declaration_of_the_right_package_passes_and_of_another_does_not() {
    let (dir, ws, extras) = workspace_and_repo("a docs/shared.md\n");
    assert!(!check_with(&dir.repo(), &ws, &extras).failed());
    let (dir, ws, extras) = workspace_and_repo("b docs/shared.md\n");
    assert!(check_with(&dir.repo(), &ws, &extras).failed());
}

#[test]
fn a_stale_or_misspelled_declaration_fails_so_the_table_cannot_rot() {
    let (dir, ws, extras) = workspace_and_repo("a docs/shared.md\na docs/gone.md\n");
    let report = check_with(&dir.repo(), &ws, &extras);
    assert!(report.failed());
    assert!(report
        .lines()
        .join("\n")
        .contains("'a docs/gone.md' matches no file"));
    let (dir, ws, extras) = workspace_and_repo("a docs/shared.md\nghost docs/shared.md\n");
    let report = check_with(&dir.repo(), &ws, &extras);
    assert!(report
        .lines()
        .join("\n")
        .contains("'ghost' is not a workspace package"));
}

/// Package `a` reads `docs/shared.md` from `place` (a path inside `crates/core/a`).
fn reader_at(place: &str, declared: &str) -> (Fixture, Workspace, Vec<ExtraInput>) {
    let read = "fn t() { let _ = env!(\"CARGO_MANIFEST_DIR\").to_string() + \"/../../../docs/shared.md\"; }\n";
    let dir = Fixture::new()
        .with(&format!("crates/core/a/{place}"), read)
        .with("crates/core/a/src/lib.rs", "pub fn f() {}\n")
        .with("docs/shared.md", "shared\n");
    let ws = Workspace::from_packages(&[Package {
        name: "a".into(),
        manifest: "crates/core/a/Cargo.toml".into(),
        ..Package::default()
    }]);
    (dir, ws, parse(declared).unwrap())
}

#[test]
fn a_tests_only_input_passes_when_every_read_is_in_a_test_file() {
    for place in [
        "tests/it.rs",
        "tests/integration/main.rs",
        "src/tests.rs",
        "src/gallery_tests.rs",
        "src/deep/tests.rs",
        "benches/b.rs",
    ] {
        let (dir, ws, extras) = reader_at(place, "a docs/shared.md tests\n");
        let report = check_with(&dir.repo(), &ws, &extras);
        assert!(!report.failed(), "{place}: {}", report.lines().join("\n"));
    }
}

#[test]
fn a_tests_only_input_read_by_library_or_build_code_fails() {
    for place in ["src/gallery.rs", "build.rs", "src/tests_data.rs"] {
        let (dir, ws, extras) = reader_at(place, "a docs/shared.md tests\n");
        let report = check_with(&dir.repo(), &ws, &extras);
        assert!(report.failed(), "{place}");
        let text = report.lines().join("\n");
        assert!(
            text.contains(&format!("crates/core/a/{place}:1:")) && text.contains("tests"),
            "{text}"
        );
        // a plain declaration of the same file covers the library read
        let (dir, ws, extras) = reader_at(place, "a docs/shared.md tests\na docs/shared.md\n");
        assert!(!check_with(&dir.repo(), &ws, &extras).failed(), "{place}");
    }
}

#[test]
fn the_real_repository_has_every_outside_read_declared() {
    let repo = crate::test_support::real_repo();
    let ws = Workspace::from_packages(&crate::layers::load_packages(&repo).unwrap());
    let extras = crate::inputs::load(&repo).unwrap();
    assert!(!extras.is_empty(), "{FILE} must exist");
    let report = check_with(&repo, &ws, &extras);
    assert!(!report.failed(), "{}", report.lines().join("\n"));
}
