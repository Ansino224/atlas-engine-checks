use crate::docs::{anchors, check, is_local_document, links, slug};
use crate::test_support::Fixture;

/// The targets of the links that name a file (a same-page `#fragment` link has none).
fn targets(text: &str) -> Vec<String> {
    links(text)
        .into_iter()
        .filter(|l| !l.target.is_empty())
        .map(|l| l.target)
        .collect()
}

fn fragments(text: &str) -> Vec<(String, String)> {
    links(text)
        .into_iter()
        .map(|l| (l.target, l.fragment))
        .collect()
}

#[test]
fn fragments_are_kept_and_a_same_page_link_has_an_empty_target() {
    assert_eq!(
        fragments("[a](a.md) [b](b.md#part) [c](#here) [d](d.md#)"),
        [
            ("a.md".to_string(), String::new()),
            ("b.md".to_string(), "part".to_string()),
            (String::new(), "here".to_string()),
            ("d.md".to_string(), String::new()),
        ]
    );
}

#[test]
fn slugs_follow_the_github_rules() {
    assert_eq!(slug("Design map, proposals"), "design-map-proposals");
    assert_eq!(
        slug("1. Design map: every design has a phase"),
        "1-design-map-every-design-has-a-phase"
    );
    assert_eq!(
        slug("6.2 Packages (2026-11-29): the export"),
        "62-packages-2026-11-29-the-export"
    );
    assert_eq!(
        slug("`atlas-ci run` and snake_case"),
        "atlas-ci-run-and-snake_case"
    );
    assert_eq!(slug("A  B"), "a--b");
    assert_eq!(slug("See [the map](map.md) now"), "see-the-map-now");
    assert_eq!(slug("A\u{f1}o \u{dc}"), "a\u{f1}o-\u{fc}");
}

#[test]
fn anchors_come_from_headings_outside_code_with_numbered_duplicates() {
    let text = "# Title\n\n## Notes ##\n```\n# not a heading\n```\n## Notes\n### Notes\n\
                #nospace\n####### seven\n<a id=\"custom\"></a>\n<a name=\"old\"></a>\n";
    let found = anchors(text);
    let expected = ["custom", "notes", "notes-1", "notes-2", "old", "title"];
    assert_eq!(
        found.iter().map(String::as_str).collect::<Vec<_>>(),
        expected
    );
}

#[test]
fn a_tilde_fence_hides_headings_too() {
    assert!(anchors("~~~\n# hidden\n~~~\n").is_empty());
}

#[test]
fn a_missing_anchor_fails_with_the_document_and_the_link() {
    let fixture = Fixture::new()
        .with(
            "docs/a.md",
            "# A\n[ok](b.md#part-two) [bad](b.md#part-three) [here](#a) [gone](#nowhere)\n",
        )
        .with("docs/b.md", "# B\n## Part two\n")
        .with("docs/c.md", "[x](d.html#any) [y](none.md#z)\n")
        .with("docs/d.html", "");
    let report = check(&fixture.repo()).unwrap();
    assert!(report.failed());
    assert_eq!(
        report.lines(),
        [
            "broken anchor: docs/a.md: b.md#part-three",
            "broken anchor: docs/a.md: #nowhere",
            "broken link: docs/c.md: none.md",
        ]
    );
}

#[test]
fn valid_anchors_pass() {
    let fixture = Fixture::new()
        .with("docs/a.md", "# A\n[b](sub/b.md#x-1) [self](#a)\n")
        .with("docs/sub/b.md", "## X\n## X\n");
    let report = check(&fixture.repo()).unwrap();
    assert!(!report.failed(), "{:?}", report.lines());
}

#[test]
fn plain_links_and_links_with_fragments_are_found_in_order() {
    assert_eq!(
        targets("[a](a.md) text [b](b.md#part) and [c](../c.html#x)"),
        ["a.md", "b.md", "../c.html"]
    );
}

#[test]
fn a_link_needs_a_target_and_a_closing_parenthesis() {
    assert!(targets("[a]()").is_empty());
    assert!(targets("[a](#only-fragment)").is_empty());
    assert!(targets("[a](a.md").is_empty());
    assert!(targets("[a](a.md and more)").is_empty());
    assert!(targets("[a](a.md#frag and more)").is_empty());
    assert!(targets("[a](a.md#frag").is_empty());
    assert!(targets("no links here").is_empty());
}

#[test]
fn a_failed_attempt_does_not_hide_a_later_link() {
    assert_eq!(targets("[a](broken [b](b.md)"), ["b.md"]);
    assert_eq!(targets("[a]() [b](b.md)"), ["b.md"]);
}

#[test]
fn links_do_not_overlap_and_an_empty_fragment_is_allowed() {
    assert_eq!(targets("[a](a.md#)[b](b.md)"), ["a.md", "b.md"]);
}

#[test]
fn only_local_markdown_and_html_documents_are_checked() {
    assert!(is_local_document("a.md"));
    assert!(is_local_document("../a/b.html"));
    assert!(is_local_document("A.MD"));
    assert!(!is_local_document("a.png"));
    assert!(!is_local_document("https://x.org/a.md"));
    assert!(!is_local_document("mailto:a@b.md"));
    assert!(!is_local_document("/abs/a.md"));
    assert!(!is_local_document("folder/"));
    assert!(!is_local_document("md"));
    assert!(!is_local_document("a:b/c.md"));
}

#[test]
fn a_target_with_a_colon_after_a_slash_is_still_a_path() {
    // `dir/a:b.md`: "dir/a" is not purely letters, so it is not a scheme.
    assert!(is_local_document("dir/a:b.md"));
}

#[test]
fn valid_links_pass_and_the_files_are_counted() {
    let fixture = Fixture::new()
        .with(
            "docs/a.md",
            "[b](sub/b.md) [c](../CLAUDE.md#top) [d](d.html)\n",
        )
        .with("docs/sub/b.md", "[a](../a.md)\n")
        .with("docs/d.html", "")
        .with("CLAUDE.md", "# Top\n[a](docs/a.md)\n");
    let report = check(&fixture.repo()).unwrap();
    assert!(!report.failed(), "{:?}", report.lines());
    assert_eq!(report.lines(), ["documentation links OK (3 files)"]);
}

#[test]
fn a_broken_link_is_reported_with_the_document_and_the_target_as_written() {
    let fixture = Fixture::new()
        .with("docs/a.md", "[x](missing.md#frag) [ok](a.md)\n")
        .with("docs/sub/b.md", "[x](../nope.html)\n");
    let report = check(&fixture.repo()).unwrap();
    assert!(report.failed());
    assert_eq!(
        report.lines(),
        [
            "broken link: docs/a.md: missing.md",
            "broken link: docs/sub/b.md: ../nope.html"
        ]
    );
}

#[test]
fn links_in_root_documents_resolve_from_the_root() {
    let fixture = Fixture::new()
        .with("CONTRIBUTING.md", "[x](docs/none.md)\n")
        .with("docs/a.md", "");
    let report = check(&fixture.repo()).unwrap();
    assert_eq!(
        report.lines(),
        ["broken link: CONTRIBUTING.md: docs/none.md"]
    );
}

#[test]
fn external_absolute_and_other_links_are_ignored() {
    let fixture = Fixture::new().with(
        "docs/a.md",
        "[w](https://example.org/x.md) [r](/root.md) [i](pic.png) [s](notes.txt)\n",
    );
    assert!(!check(&fixture.repo()).unwrap().failed());
}

#[test]
fn only_markdown_files_are_scanned_and_only_under_docs() {
    let fixture = Fixture::new()
        .with("docs/a.txt", "[x](none.md)\n")
        .with("crates/a/README.md", "[x](none.md)\n")
        .with("docs/a.md", "ok\n");
    let report = check(&fixture.repo()).unwrap();
    assert_eq!(report.lines(), ["documentation links OK (1 files)"]);
}

#[test]
fn a_link_that_names_a_folder_with_the_extension_still_resolves() {
    let fixture = Fixture::new()
        .with("docs/a.md", "[x](weird.md)\n")
        .with("docs/weird.md/inner.txt", "x");
    assert!(!check(&fixture.repo()).unwrap().failed());
}

#[test]
fn backslashes_in_a_target_are_treated_as_separators() {
    let fixture = Fixture::new()
        .with("docs/a.md", "[x](sub\\b.md)\n")
        .with("docs/sub/b.md", "");
    assert!(!check(&fixture.repo()).unwrap().failed());
}

#[test]
fn a_page_nothing_links_to_is_an_orphan_outside_the_archive_and_the_plans() {
    // L-ci-28 (cleanup C5): nine orphan pages were found by hand on 2026-11-30.
    let fixture = Fixture::new()
        .with("docs/README.md", "[a](a.md)\n")
        .with("docs/a.md", "[self](a.md) [b](sub/b.md)\n")
        .with("docs/sub/b.md", "")
        .with("docs/lonely.md", "[a](a.md)\n")
        .with("docs/only-self.md", "[me](only-self.md)\n")
        .with("docs/from-root.md", "")
        .with("CLAUDE.md", "[r](docs/from-root.md)\n")
        .with("docs/archive/old.md", "")
        .with("docs/plans/dated-plan.md", "");
    assert_eq!(
        crate::docs::orphans(&fixture.repo()).unwrap(),
        ["docs/lonely.md", "docs/only-self.md"]
    );
    let report = crate::docs::run(&fixture.repo(), &[]).unwrap();
    assert!(report.failed());
    assert!(report
        .lines()
        .contains(&"orphan page (nothing links to it): docs/lonely.md".to_string()));
}

#[test]
fn every_design_page_has_a_row_in_the_design_map() {
    // L-ci-28 (cleanup C4): 52 design pages were missing from the map on 2026-11-30.
    let fixture = Fixture::new()
        .with(
            "docs/design-map.md",
            "| [a](design/a.md) | 1 |\n| [b](design/sub/b.md#part) | 2 |\n",
        )
        .with("docs/design/a.md", "[c](sub/c.md)\n")
        .with("docs/design/sub/b.md", "[a](../a.md)\n")
        .with("docs/design/sub/c.md", "[a](../a.md)\n");
    assert_eq!(
        crate::docs::unmapped_designs(&fixture.repo()).unwrap(),
        ["docs/design/sub/c.md"]
    );
    let report = crate::docs::run(&fixture.repo(), &[]).unwrap();
    assert!(report.lines().contains(
        &"design page without a row in docs/design-map.md: docs/design/sub/c.md".to_string()
    ));
    // a tree without a design map (a fixture, a fresh clone of another project) has nothing to map
    let bare = Fixture::new().with("docs/design/a.md", "");
    assert!(crate::docs::unmapped_designs(&bare.repo())
        .unwrap()
        .is_empty());
}
