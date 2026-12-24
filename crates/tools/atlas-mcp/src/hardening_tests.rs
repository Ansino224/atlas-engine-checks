//! Tests that pin the exact edges found by mutation testing: limits at their boundaries, the
//! scoring of search results, snippet cutting and escapes. Each test names what it protects.

use std::io::{BufReader, Cursor};

use crate::docs_fs::{DocInfo, DocKind, DocsRoot};
use crate::docs_search::{score_doc, slice_lines, snippet_around};
use crate::test_support::TempTree;
use crate::transport::{Frame, StdioTransport, Transport};
use crate::{parse, parse_with, write, Json, JsonLimits};

fn code<T: std::fmt::Debug>(r: atlas_core::Result<T>) -> String {
    r.unwrap_err().to_string()
}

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

fn score(path: &str, title: &str, body: &str, words: &[&str]) -> u32 {
    score_doc(&info(path, title), body, &terms(words))
        .unwrap()
        .0
}

// ---------------------------------------------------------------- the documentation folder

fn open(t: &TempTree) -> DocsRoot {
    DocsRoot::open(&t.path().join("docs")).unwrap()
}

#[test]
fn a_name_of_exactly_the_longest_size_is_looked_up_and_one_more_is_refused() {
    let t = TempTree::new();
    t.file("docs/a.md", "# A\n");
    let root = open(&t);
    // Split in short segments so no single file name passes the operating-system limit.
    let long = |len: usize| {
        format!(
            "{}/{}/{}.md",
            "a".repeat(100),
            "b".repeat(100),
            "c".repeat(len - 205)
        )
    };
    let exact = long(256);
    assert_eq!(exact.len(), 256);
    assert!(
        code(root.resolve(&exact)).contains("MCP-0005"),
        "looked up, not found"
    );
    let over = long(257);
    assert!(
        code(root.resolve(&over)).contains("MCP-0004"),
        "refused as a name"
    );
}

#[test]
fn dots_and_trailing_spaces_are_refused_with_the_right_reason() {
    let t = TempTree::new();
    t.file("docs/a.md", "# A\n");
    let root = open(&t);
    for name in ["a/../a.md", "./a.md", "a/./a.md", ".."] {
        let text = code(root.resolve(name));
        assert!(
            text.contains("MCP-0004") && text.contains("`..` are not allowed"),
            "{name}: {text}"
        );
    }
    for name in ["dir /a.md", "dir./a.md", "a /b"] {
        let text = code(root.resolve(name));
        assert!(text.contains("MCP-0004"), "{name}: {text}");
    }
}

#[test]
fn a_document_with_a_multibyte_name_is_listed() {
    let t = TempTree::new();
    t.file("docs/\u{e9}\u{e9}\u{e9}.md", "# Accents\n");
    let root = open(&t);
    let listed: Vec<String> = root.list().unwrap().into_iter().map(|d| d.path).collect();
    assert_eq!(listed, ["\u{e9}\u{e9}\u{e9}.md"]);
}

#[test]
fn folders_are_walked_to_a_fixed_depth_and_no_deeper() {
    let t = TempTree::new();
    let nested = |levels: usize| {
        let mut path = String::from("docs");
        for i in 1..=levels {
            path.push_str("/d");
            path.push_str(&i.to_string());
        }
        path
    };
    t.file(&format!("{}/inside.md", nested(8)), "# Inside the limit\n");
    t.file(&format!("{}/outside.md", nested(9)), "# Past the limit\n");
    let root = open(&t);
    let listed: Vec<String> = root.list().unwrap().into_iter().map(|d| d.title).collect();
    assert_eq!(listed, ["Inside the limit"]);
}

// ---------------------------------------------------------------- search scoring (the spec)

#[test]
fn the_score_of_a_match_is_exactly_what_the_design_says() {
    // Title: 20, and 10 more when the term is a whole word there.
    assert_eq!(score("p/a.md", "snow day", "x", &["snow"]), 30);
    assert_eq!(score("p/a.md", "snowy day", "x", &["snow"]), 20);
    // Path: 8.
    assert_eq!(score("design/snow.md", "T", "x", &["snow"]), 8);
    // Body: 2 per occurrence (at most 10 count), and 3 more when one is a whole word.
    assert_eq!(score("p/a.md", "T", "snow here", &["snow"]), 5);
    assert_eq!(score("p/a.md", "T", "snowy", &["snow"]), 2);
    assert_eq!(score("p/a.md", "T", &"snow ".repeat(10), &["snow"]), 23);
    assert_eq!(
        score("p/a.md", "T", &"snow ".repeat(11), &["snow"]),
        23,
        "capped"
    );
    assert_eq!(score("p/a.md", "T", &"snow ".repeat(5), &["snow"]), 13);
    // Terms add up; every place adds up.
    assert_eq!(score("p/a.md", "T", "snow ice", &["snow", "ice"]), 10);
    assert_eq!(score("x/snow.md", "Snow", "snow", &["snow"]), 43);
}

#[test]
fn occurrences_do_not_overlap_and_the_search_does_not_loop() {
    // "aa" in "aaaa" is two matches, not three.
    assert_eq!(score("p/a.md", "T", "aaaa", &["aa"]), 4);
    assert_eq!(
        score("p/a.md", "T", "ab ab ab", &["ab"]),
        9,
        "three whole words: 6 and 3"
    );
}

#[test]
fn the_hit_line_and_the_first_text_line_are_counted_from_one() {
    let doc = info("p/a.md", "Title only");
    let (_, line, _) = score_doc(&doc, "alpha\nbeta", &terms(&["title"])).unwrap();
    assert_eq!(line, 1);
    let (_, line, snippet) = score_doc(&doc, "\n\nfirst text\nsecond", &terms(&["title"])).unwrap();
    assert_eq!((line, snippet.as_str()), (3, "first text"));
    let (_, line, snippet) = score_doc(
        &info("p/a.md", "T"),
        "one\ntwo snow\nthree",
        &terms(&["snow"]),
    )
    .unwrap();
    assert_eq!((line, snippet.as_str()), (2, "two snow"));
}

#[test]
fn a_long_line_is_cut_around_the_match_with_the_right_offsets() {
    // 100 characters of padding, the word, 300 more: the snippet starts 60 bytes before the word.
    let line = format!("{}needle{}", "a".repeat(100), "b".repeat(300));
    let body = format!("first\n{line}\n");
    let (_, number, snippet) = score_doc(&info("p/a.md", "T"), &body, &terms(&["needle"])).unwrap();
    assert_eq!(number, 2);
    let expected = format!("\u{2026}{}needle{}\u{2026}", "a".repeat(60), "b".repeat(94));
    assert_eq!(snippet, expected);
}

#[test]
fn snippets_cut_on_characters_at_both_ends() {
    // Start inside a two-byte character: it moves back to the character boundary.
    let line = "\u{e9}".repeat(200);
    let cut = snippet_around(&line, 101);
    assert_eq!(cut, format!("\u{2026}{}\u{2026}", "\u{e9}".repeat(80)));
    // End inside a character: it moves back as well.
    let line = format!("{}{}", "x".repeat(191), "\u{e9}".repeat(100));
    let cut = snippet_around(&line, 100);
    assert_eq!(
        cut,
        format!("\u{2026}{}{}\u{2026}", "x".repeat(151), "\u{e9}".repeat(4))
    );
}

#[test]
fn a_cut_that_reaches_the_end_has_no_closing_mark() {
    let line = "x".repeat(200);
    let cut = snippet_around(&line, 140);
    assert!(
        cut.starts_with('\u{2026}') && !cut.ends_with('\u{2026}'),
        "{cut}"
    );
    assert_eq!(cut.chars().count(), 1 + 120);
    // A line that fits is returned whole, with no marks.
    assert_eq!(snippet_around("  short line  ", 3), "short line");
}

#[test]
fn an_empty_document_has_no_lines_to_read() {
    let slice = slice_lines("", 1, None, 100).unwrap();
    assert_eq!(
        (slice.first_line, slice.last_line, slice.text.as_str()),
        (1, 0, "")
    );
    assert_eq!(slice.next_line, None);
}

// ---------------------------------------------------------------- JSON edges

fn limits(f: impl FnOnce(&mut JsonLimits)) -> JsonLimits {
    let mut l = JsonLimits::default();
    f(&mut l);
    l
}

#[test]
fn the_message_size_limit_is_inclusive() {
    let l = limits(|l| l.max_bytes = 6);
    assert_eq!(
        parse_with("[1,2] ", &l).unwrap(),
        Json::Array(vec![Json::Int(1), Json::Int(2)])
    );
    assert!(code(parse_with("[1,2]  ", &l)).contains("MCP-0002"));
}

#[test]
fn the_number_length_limit_is_inclusive() {
    let l = limits(|l| l.max_number = 3);
    assert_eq!(parse_with("123", &l).unwrap(), Json::Int(123));
    assert!(code(parse_with("1234", &l)).contains("MCP-0002"));
}

#[test]
fn the_slash_and_form_feed_escapes_are_read() {
    assert_eq!(
        parse(r#""a\/b\fc""#).unwrap(),
        Json::Str("a/b\u{c}c".to_owned())
    );
}

#[test]
fn nested_objects_hit_the_depth_limit_like_arrays() {
    let l = limits(|l| l.max_depth = 3);
    assert!(parse_with(r#"{"a":{"a":{"a":1}}}"#, &l).is_ok());
    assert!(code(parse_with(r#"{"a":{"a":{"a":{"a":1}}}}"#, &l)).contains("MCP-0002"));
    assert!(code(parse_with("[[[[1]]]]", &l)).contains("MCP-0002"));
}

#[test]
fn the_writer_refuses_values_nested_deeper_than_the_default_limit() {
    let depth = JsonLimits::default().max_depth;
    let nest = |objects: bool, levels: usize| {
        let mut value = Json::Int(1);
        for _ in 0..levels {
            value = if objects {
                Json::Object(vec![("k".to_owned(), value)])
            } else {
                Json::Array(vec![value])
            };
        }
        value
    };
    for objects in [false, true] {
        assert!(
            write(&nest(objects, depth)).is_ok(),
            "exactly the limit is written"
        );
        assert!(
            write(&nest(objects, depth + 1)).is_err(),
            "one more is refused"
        );
        assert!(write(&nest(objects, depth * 2)).is_err());
    }
}

// ---------------------------------------------------------------- transport edges

fn frames(input: &[u8], max: usize, chunk: usize) -> Vec<Frame> {
    let reader = BufReader::with_capacity(chunk, Cursor::new(input.to_vec()));
    let mut transport = StdioTransport::with_max_line(reader, Vec::new(), max);
    let mut out = Vec::new();
    while let Some(frame) = transport.read_frame().unwrap() {
        out.push(frame);
    }
    out
}

#[test]
fn a_line_of_exactly_the_limit_is_a_message_and_one_more_byte_is_not() {
    for chunk in [4, 7, 64] {
        assert_eq!(
            frames(b"0123456789\nnext\n", 10, chunk),
            [
                Frame::Message("0123456789".to_owned()),
                Frame::Message("next".to_owned())
            ],
            "chunk {chunk}"
        );
        assert_eq!(
            frames(b"01234567890\nnext\n", 10, chunk),
            [Frame::Oversized, Frame::Message("next".to_owned())],
            "chunk {chunk}"
        );
    }
}

#[test]
fn a_carriage_return_does_not_count_against_the_limit() {
    for chunk in [3, 64] {
        assert_eq!(
            frames(b"0123456789\r\n", 10, chunk),
            [Frame::Message("0123456789".to_owned())]
        );
        assert_eq!(frames(b"01234567890\r\n", 10, chunk), [Frame::Oversized]);
    }
}

#[test]
fn a_long_line_split_over_many_small_reads_stays_oversized_and_is_skipped_whole() {
    let mut input = vec![b'x'; 200];
    input.extend_from_slice(b"\nok\n");
    assert_eq!(
        frames(&input, 10, 4),
        [Frame::Oversized, Frame::Message("ok".to_owned())]
    );
}
