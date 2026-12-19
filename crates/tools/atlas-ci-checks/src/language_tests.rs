// Spanish samples below are the test data; each such line carries the ignore marker.
use crate::language::{check, has_accent, has_identifier_stem, has_spanish_word, line_hit};
use crate::test_support::Fixture;

fn accented(code: u32) -> String {
    format!("caf{}", char::from_u32(code).unwrap())
}

#[test]
fn every_accented_letter_and_mark_is_found() {
    for code in [
        0xE1, 0xE9, 0xED, 0xF3, 0xFA, 0xF1, 0xC1, 0xC9, 0xCD, 0xD3, 0xDA, 0xD1, 0xBF, 0xA1, 0xFC,
        0xDC,
    ] {
        assert!(has_accent(&accented(code)), "{code:x}");
    }
    assert!(!has_accent("plain ascii text, quotes \" and dashes -"));
    assert!(!has_accent("emoji-free \u{2014} em dash is not Spanish"));
}

#[test]
fn every_listed_word_is_found_as_a_whole_word_only() {
    let words = "los las para una unos del como pero cuando"; // lang-ignore
    let more = "donde esto esta este sobre desde hasta entre"; // lang-ignore
    for word in words.split(' ').chain(more.split(' ')) {
        assert!(has_spanish_word(&format!("x {word} y")), "{word}");
        assert!(has_spanish_word(word), "{word}");
        assert!(has_spanish_word(&format!("({word})")), "{word}");
        assert!(!has_spanish_word(&format!("{word}s_x")), "{word}");
        assert!(!has_spanish_word(&format!("x{word}")), "{word}");
        assert!(!has_spanish_word(&format!("{word}_x")), "{word}");
    }
}

#[test]
fn words_are_matched_in_lower_case_only_and_english_is_not_flagged() {
    assert!(!has_spanish_word("Para LOS Del")); // lang-ignore
    assert!(!has_spanish_word(
        "The pilot parameter, as in control, is for this"
    ));
    assert!(!has_spanish_word(""));
}

#[test]
fn identifier_stems_match_anywhere_in_any_case() {
    let stems = "estadistic jugador enemigo velocidad posicion tamano archivo"; // lang-ignore
    let more = "carpeta usuario configuracion mensaje pantalla ejemplo funcion"; // lang-ignore
    let last = "contrasena nombre"; // lang-ignore
    for stem in stems
        .split(' ')
        .chain(more.split(' '))
        .chain(last.split(' '))
    {
        assert!(
            has_identifier_stem(&format!("let x_{stem}_y = 1;")),
            "{stem}"
        );
        assert!(has_identifier_stem(&stem.to_uppercase()), "{stem}");
    }
    assert!(!has_identifier_stem("let speed = position;"));
}

#[test]
fn rust_and_html_only_check_words_in_comment_lines_but_other_files_in_every_line() {
    let line = "let a = para;"; // lang-ignore
    assert!(!line_hit("rs", line));
    assert!(!line_hit("html", line));
    assert!(line_hit("md", line));
    assert!(line_hit("toml", line));
    assert!(line_hit("ps1", line));
    assert!(line_hit("rs", "// uno para todos")); // lang-ignore
    assert!(line_hit("rs", "    // para")); // lang-ignore
    assert!(!line_hit("rs", "x // para")); // lang-ignore
}

#[test]
fn stems_and_accents_are_hits_in_code_lines_too() {
    assert!(line_hit("rs", "let jugador = 1;")); // lang-ignore
    assert!(line_hit("rs", &format!("let x = \"{}\";", accented(0xE9))));
    assert!(line_hit("toml", "name = \"mensaje\"")); // lang-ignore
}

#[test]
fn the_ignore_marker_skips_a_line() {
    assert!(!line_hit("md", "para todos lang-ignore")); // lang-ignore
    assert!(!line_hit("rs", "let jugador = 1; // lang-ignore")); // lang-ignore
}

fn fixture() -> Fixture {
    Fixture::new()
        .with("crates/a/src/lib.rs", "// fine\nfn x() {}\n")
        .with("docs/a.md", "All English here.\n")
        .with("scripts/a.ps1", "Write-Host 'ok'\n")
        .with("CLAUDE.md", "English.\n")
        .with("CONTRIBUTING.md", "English.\n")
}

#[test]
fn a_clean_tree_passes_and_counts_files_of_every_kind() {
    let fixture = fixture()
        .with("crates/a/Cargo.toml", "[package]\n")
        .with("docs/x.html", "<p>ok</p>\n")
        .with("docs/ignored.txt", "para todos\n"); // lang-ignore
    let report = check(&fixture.repo()).unwrap();
    assert!(!report.failed());
    assert_eq!(report.lines(), ["language check OK (7 files)"]);
}

#[test]
fn hits_are_listed_with_place_and_trimmed_text_then_a_count() {
    let fixture = fixture().with("docs/b.md", "fine\n   uno para todos   \n"); // lang-ignore
    let report = check(&fixture.repo()).unwrap();
    assert!(report.failed());
    assert_eq!(
        report.lines(),
        [
            "non-English text: docs/b.md:2: uno para todos", // lang-ignore
            "1 line(s) with non-English text"
        ]
    );
}

#[test]
fn only_eighty_hits_are_printed_but_all_are_counted() {
    let text = "para\n".repeat(90); // lang-ignore
    let fixture = fixture().with("docs/b.md", &text);
    let report = check(&fixture.repo()).unwrap();
    assert_eq!(report.lines().len(), 81);
    assert_eq!(report.lines()[80], "90 line(s) with non-English text");
    assert!(report.lines()[79].ends_with("docs/b.md:80: para")); // lang-ignore
}

#[test]
fn findings_follow_the_folder_order_crates_docs_scripts_then_root_files() {
    let fixture = Fixture::new()
        .with("scripts/z.ps1", "# para\n") // lang-ignore
        .with("docs/z.md", "para\n") // lang-ignore
        .with("crates/z/src/lib.rs", "let jugador = 1;\n") // lang-ignore
        .with("CLAUDE.md", "para\n"); // lang-ignore
    let report = check(&fixture.repo()).unwrap();
    let lines = report.lines();
    assert!(lines[0].contains("crates/z/src/lib.rs"));
    assert!(lines[1].contains("docs/z.md"));
    assert!(lines[2].contains("scripts/z.ps1"));
    assert!(lines[3].contains("CLAUDE.md"));
}

#[test]
fn the_script_that_defines_the_policy_is_not_scanned() {
    let fixture = fixture().with("scripts/check-language.ps1", "$words = 'los las para'\n"); // lang-ignore
    assert!(!check(&fixture.repo()).unwrap().failed());
}

#[test]
fn other_folders_and_extensions_are_not_scanned() {
    let fixture = fixture()
        .with("examples/e/main.rs", "// para\n") // lang-ignore
        .with("scripts/x.py", "# para\n") // lang-ignore
        .with("crates/a/data.txt", "para\n"); // lang-ignore
    assert!(!check(&fixture.repo()).unwrap().failed());
}

#[test]
fn a_missing_root_document_is_skipped() {
    let fixture = Fixture::new().with("docs/a.md", "ok\n");
    let report = check(&fixture.repo()).unwrap();
    assert_eq!(report.lines(), ["language check OK (1 files)"]);
}

#[test]
fn a_byte_order_mark_does_not_hide_or_create_hits() {
    let fixture = Fixture::new();
    fixture.write("docs/a.md", b"\xEF\xBB\xBFplain\n");
    assert!(!check(&fixture.repo()).unwrap().failed());
}
