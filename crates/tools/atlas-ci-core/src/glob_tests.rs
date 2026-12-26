use crate::glob::matches;

#[test]
fn a_literal_matches_only_itself() {
    assert!(matches("docs/a.md", "docs/a.md"));
    assert!(!matches("docs/a.md", "docs/a.mdx"));
    assert!(!matches("docs/a.md", "docs/b.md"));
}

#[test]
fn one_star_stays_inside_a_segment() {
    assert!(matches(
        "crates/*/*/Cargo.toml",
        "crates/core/atlas-math/Cargo.toml"
    ));
    assert!(!matches(
        "crates/*/Cargo.toml",
        "crates/core/atlas-math/Cargo.toml"
    ));
    assert!(matches("docs/*.md", "docs/x.md"));
    assert!(!matches("docs/*.md", "docs/sub/x.md"));
    assert!(matches("a*", "a"));
}

#[test]
fn two_stars_cross_segments() {
    assert!(matches("docs/**", "docs/a/b/c.md"));
    assert!(matches("docs/**", "docs/c.md"));
    assert!(!matches("docs/**", "doc/c.md"));
    assert!(matches("a/**/b", "a/b"));
    assert!(matches("a/**/b", "a/x/y/b"));
    assert!(!matches("a/**/b", "a/x/y/c"));
    assert!(matches("**", "anything/at/all"));
}

#[test]
fn a_question_mark_is_one_character_but_never_a_slash() {
    assert!(matches("a?c", "abc"));
    assert!(!matches("a?c", "a/c"));
    assert!(!matches("a?c", "ac"));
}
