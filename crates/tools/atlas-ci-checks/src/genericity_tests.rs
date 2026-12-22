// The banned words appear below as test data; each such line carries the ignore marker.
use crate::genericity::{banned_word, check};
use crate::test_support::Fixture;

#[test]
fn every_banned_word_is_found() {
    let words = "player players enemy enemies weapon weapons bullet bullets"; // genericity-ignore
    let more = "ammo inventory quest quests boss loot"; // genericity-ignore
    for word in words.split(' ').chain(more.split(' ')) {
        assert_eq!(
            banned_word(&format!("let x = {word};")).as_deref(),
            Some(word)
        );
        assert_eq!(banned_word(word).as_deref(), Some(word));
    }
}

#[test]
fn matching_is_case_insensitive_and_reports_lower_case() {
    assert_eq!(banned_word("struct Player;").as_deref(), Some("player")); // genericity-ignore
    assert_eq!(banned_word("LOOT").as_deref(), Some("loot")); // genericity-ignore
}

#[test]
fn only_whole_words_count() {
    let words = "playerless myplayer player_id bossa reboss quested ammonia"; // genericity-ignore
    let more = "loot2 weaponry bullets_ _enemy inventories"; // genericity-ignore
    for text in words.split(' ').chain(more.split(' ')) {
        assert_eq!(banned_word(text), None, "{text}");
    }
}

#[test]
fn punctuation_and_hyphens_separate_words() {
    assert!(banned_word("a-player-b").is_some()); // genericity-ignore
    assert!(banned_word("(boss)").is_some()); // genericity-ignore
    assert!(banned_word("neutral vocabulary only").is_none());
}

#[test]
fn the_first_banned_word_of_a_line_is_reported() {
    assert_eq!(banned_word("loot then player").as_deref(), Some("loot")); // genericity-ignore
}

#[test]
fn a_clean_tree_passes() {
    let fixture = Fixture::new().with("crates/a/src/lib.rs", "pub struct Agent;\n");
    let report = check(&fixture.repo()).unwrap();
    assert!(!report.failed());
    assert_eq!(report.lines(), ["genericity check OK"]);
}

#[test]
fn findings_have_place_and_trimmed_text_and_no_summary() {
    let source = "fn ok() {}\n    let player = 1;   \n"; // genericity-ignore
    let manifest = "description = \"the boss\"\n"; // genericity-ignore
    let fixture = Fixture::new()
        .with("crates/a/src/lib.rs", source)
        .with("crates/a/Cargo.toml", manifest);
    let report = check(&fixture.repo()).unwrap();
    assert!(report.failed());
    assert_eq!(
        report.lines(),
        [
            "game-specific term: crates/a/Cargo.toml:1: description = \"the boss\"", // genericity-ignore
            "game-specific term: crates/a/src/lib.rs:2: let player = 1;" // genericity-ignore
        ]
    );
}

#[test]
fn the_ignore_marker_skips_a_line() {
    let fixture = Fixture::new().with(
        "crates/a/src/lib.rs",
        "let boss = 1; // genericity-ignore\n",
    ); // genericity-ignore
    assert!(!check(&fixture.repo()).unwrap().failed());
}

#[test]
fn only_rust_and_toml_files_under_crates_are_scanned() {
    let fixture = Fixture::new()
        .with("crates/a/readme.md", "player\n") // genericity-ignore
        .with("examples/e/main.rs", "player\n") // genericity-ignore
        .with("docs/x.rs", "player\n"); // genericity-ignore
    assert!(!check(&fixture.repo()).unwrap().failed());
}
