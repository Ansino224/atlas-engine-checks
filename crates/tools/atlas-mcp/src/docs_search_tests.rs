//! Tests for document search and line ranges.

use crate::docs_fs::{DocInfo, DocKind, DocsRoot};
use crate::docs_search::{score_doc, search, slice_lines, snippet_around};
use crate::test_support::{sample_docs, TempTree};

fn info(path: &str, title: &str) -> DocInfo {
    DocInfo {
        id: path.trim_end_matches(".md").to_owned(),
        path: path.to_owned(),
        title: title.to_owned(),
        kind: DocKind::Design,
        bytes: 0,
    }
}

fn terms(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

#[test]
fn every_term_must_appear_somewhere() {
    let doc = info("design/a.md", "Alpha");
    assert!(score_doc(&doc, "snow and ice", &terms(&["snow", "ice"])).is_some());
    assert!(score_doc(&doc, "snow only", &terms(&["snow", "ice"])).is_none());
    assert!(score_doc(&doc, "nothing", &terms(&["snow"])).is_none());
}

#[test]
fn matching_ignores_ascii_case() {
    let doc = info("design/a.md", "Alpha");
    assert!(score_doc(&doc, "The SNOW falls", &terms(&["snow"])).is_some());
}

#[test]
fn a_title_match_beats_a_body_match() {
    let in_title = info("design/a.md", "About snow");
    let in_body = info("design/b.md", "About ice");
    let a = score_doc(&in_title, "text", &terms(&["snow"])).unwrap().0;
    let b = score_doc(&in_body, "snow", &terms(&["snow"])).unwrap().0;
    assert!(a > b, "{a} vs {b}");
}

#[test]
fn a_path_match_counts() {
    let doc = info("design/snow-map.md", "Maps");
    let with = score_doc(&doc, "x", &terms(&["snow"])).unwrap().0;
    assert!(with > 0);
}

#[test]
fn whole_words_beat_substrings() {
    let doc = info("design/a.md", "T");
    let word = score_doc(&doc, "a snow b", &terms(&["snow"])).unwrap().0;
    let part = score_doc(&doc, "a snowy b", &terms(&["snow"])).unwrap().0;
    assert!(word > part, "{word} vs {part}");
    let glued = score_doc(&doc, "a_snow b", &terms(&["snow"])).unwrap().0;
    assert_eq!(glued, part);
}

#[test]
fn more_occurrences_score_more_up_to_a_cap() {
    let doc = info("design/a.md", "T");
    let one = score_doc(&doc, "snow", &terms(&["snow"])).unwrap().0;
    let two = score_doc(&doc, "snow snow", &terms(&["snow"])).unwrap().0;
    let many = score_doc(&doc, &"snow ".repeat(10), &terms(&["snow"]))
        .unwrap()
        .0;
    let huge = score_doc(&doc, &"snow ".repeat(500), &terms(&["snow"]))
        .unwrap()
        .0;
    assert!(one < two && two < many);
    assert_eq!(many, huge);
}

#[test]
fn the_hit_points_at_the_earliest_matching_line() {
    let doc = info("design/a.md", "T");
    let body = "first\nsecond has ice\nthird has snow\n";
    let (_, line, snippet) = score_doc(&doc, body, &terms(&["snow", "ice"])).unwrap();
    assert_eq!(line, 2);
    assert_eq!(snippet, "second has ice");
}

#[test]
fn a_title_only_hit_shows_the_first_text_line() {
    let doc = info("design/a.md", "Snow");
    let (_, line, snippet) = score_doc(&doc, "# Snow\n\nbody text\n", &terms(&["snow"])).unwrap();
    assert_eq!((line, snippet.as_str()), (1, "# Snow"));
}

#[test]
fn long_lines_are_cut_around_the_match() {
    let line = format!("{}NEEDLE{}", "a".repeat(300), "b".repeat(300));
    let cut = snippet_around(&line, 300);
    assert!(cut.contains("NEEDLE"));
    assert!(cut.len() <= 170, "{}", cut.len());
    assert!(cut.starts_with('…') && cut.ends_with('…'));
    let short = snippet_around("  short line  ", 4);
    assert_eq!(short, "short line");
    let start = format!("NEEDLE{}", "b".repeat(300));
    let cut = snippet_around(&start, 0);
    assert!(cut.starts_with("NEEDLE") && cut.ends_with('…'));
}

#[test]
fn snippets_never_split_a_character() {
    let line = format!("{}needle{}", "é".repeat(200), "é".repeat(200)); // lang-ignore
    let at = line.find("needle").unwrap();
    let cut = snippet_around(&line, at);
    assert!(cut.contains("needle"));
}

fn open(t: &TempTree) -> DocsRoot {
    DocsRoot::open(&t.path().join("docs")).unwrap()
}

#[test]
fn search_ranks_and_orders_deterministically() {
    let t = sample_docs();
    let root = open(&t);
    let hits = search(&root, "snow", None, 10).unwrap();
    let paths: Vec<&str> = hits.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(
        paths,
        ["design/studio/studio-mcp.md", "modules/atlas-alpha.md"]
    );
    assert!(hits[0].score >= hits[1].score);
    assert_eq!(hits[0].line, 3);
    assert_eq!(hits, search(&root, "SNOW", None, 10).unwrap());
}

#[test]
fn equal_scores_are_ordered_by_path() {
    let t = TempTree::new();
    t.file("docs/modules/b.md", "# Same\nword\n")
        .file("docs/modules/a.md", "# Same\nword\n");
    let hits = search(&open(&t), "word", None, 10).unwrap();
    assert_eq!(hits[0].path, "modules/a.md");
    assert_eq!(hits[1].path, "modules/b.md");
}

#[test]
fn search_filters_by_kind_and_limits() {
    let t = sample_docs();
    let root = open(&t);
    let only = search(&root, "snow", Some(DocKind::Module), 10).unwrap();
    assert_eq!(only.len(), 1);
    assert_eq!(only[0].kind, DocKind::Module);
    let one = search(&root, "snow", None, 1).unwrap();
    assert_eq!(one.len(), 1);
    assert!(search(&root, "snow", None, 0).unwrap().is_empty());
}

#[test]
fn search_finds_titles_and_ids() {
    let t = sample_docs();
    let root = open(&t);
    let hits = search(&root, "ATL-SIM-0008", None, 5).unwrap();
    assert_eq!(hits[0].path, "errors/codes/ATL-SIM-0008.md");
    assert_eq!(hits[0].title, "ATL-SIM-0008");
    let multi = search(&root, "decided first", None, 5).unwrap();
    assert_eq!(multi.len(), 1);
}

#[test]
fn a_blank_query_is_an_argument_error() {
    let t = sample_docs();
    let e = search(&open(&t), "   ", None, 5).unwrap_err().to_string();
    assert!(e.contains("ATL-MCP-0007"), "{e}");
}

#[test]
fn too_many_or_too_long_terms_are_refused() {
    let t = sample_docs();
    let root = open(&t);
    let many = (0..9)
        .map(|i| format!("w{i}"))
        .collect::<Vec<_>>()
        .join(" ");
    assert!(search(&root, &many, None, 5).is_err());
    let eight = (0..8)
        .map(|i| format!("w{i}"))
        .collect::<Vec<_>>()
        .join(" ");
    assert!(search(&root, &eight, None, 5).is_ok());
    assert!(search(&root, &"x".repeat(65), None, 5).is_err());
    assert!(search(&root, &"x".repeat(64), None, 5).is_ok());
}

#[test]
fn repeated_terms_count_once() {
    let t = sample_docs();
    let root = open(&t);
    let a = search(&root, "snow", None, 5).unwrap();
    let b = search(&root, "snow snow SNOW", None, 5).unwrap();
    assert_eq!(a, b);
}

const TEXT: &str = "one\ntwo\nthree\nfour\n";

#[test]
fn a_range_returns_the_lines_asked_for() {
    let s = slice_lines(TEXT, 2, Some(3), 1000).unwrap();
    assert_eq!(s.text, "two\nthree\n");
    assert_eq!((s.first_line, s.last_line, s.total_lines), (2, 3, 4));
    assert!(!s.truncated);
    assert_eq!(s.next_line, None);
}

#[test]
fn no_end_reads_to_the_end() {
    let s = slice_lines(TEXT, 1, None, 1000).unwrap();
    assert_eq!(s.text, TEXT);
    assert_eq!((s.first_line, s.last_line), (1, 4));
    let past_end = slice_lines(TEXT, 3, Some(99), 1000).unwrap();
    assert_eq!(past_end.text, "three\nfour\n");
    assert_eq!(past_end.last_line, 4);
}

#[test]
fn a_last_line_without_newline_counts() {
    let s = slice_lines("a\nb", 1, None, 100).unwrap();
    assert_eq!((s.total_lines, s.last_line), (2, 2));
    assert_eq!(s.text, "a\nb");
}

#[test]
fn bad_ranges_are_argument_errors() {
    for (start, end) in [(0, None), (5, None), (3, Some(2)), (1, Some(0))] {
        let e = slice_lines(TEXT, start, end, 100).unwrap_err().to_string();
        assert!(e.contains("ATL-MCP-0007"), "{start} {end:?}: {e}");
    }
    assert!(slice_lines("", 1, None, 100).is_ok());
}

#[test]
fn the_byte_cap_stops_at_a_line_and_says_where_to_continue() {
    let s = slice_lines(TEXT, 1, None, 9).unwrap();
    assert_eq!(s.text, "one\ntwo\n");
    assert!(s.truncated);
    assert_eq!((s.last_line, s.next_line), (2, Some(3)));
    let exact = slice_lines(TEXT, 1, None, 8).unwrap();
    assert_eq!(exact.text, "one\ntwo\n");
    let fits = slice_lines(TEXT, 1, None, 19).unwrap();
    assert!(!fits.truncated);
}

#[test]
fn one_huge_line_is_cut_on_a_character() {
    let long = "é".repeat(50); // lang-ignore
    let s = slice_lines(&long, 1, None, 11).unwrap();
    assert!(s.truncated);
    assert_eq!(s.text.len(), 10);
    assert_eq!(s.last_line, 1);
}
