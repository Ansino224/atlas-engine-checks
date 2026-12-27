//! Tests of the diagnostic envelope.

use super::{apply_edits, line_of, Applicability, Edit, Fix, Span, JSON_VERSION};
use crate::{define_errors, Diagnostic};

define_errors! {
    TEST_REGISTRY;
    BAD_VALUE = "TEST", 1, Content, Error, "Bad value `{value}`", "Use a number.";
    UNUSED = "TEST", 2, Usage, Warning, "Unused `{name}`", "";
}

/// A strict, independent JSON reader (only what the tests need), so the writer is checked by a
/// different piece of code than the one that produced the text.
#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Number(f64),
    Text(String),
    List(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> &Json {
        match self {
            Json::Object(pairs) => pairs
                .iter()
                .find(|(k, _)| k == key)
                .map_or(&Json::Null, |(_, v)| v),
            _ => &Json::Null,
        }
    }
    fn text(&self) -> &str {
        match self {
            Json::Text(t) => t,
            other => panic!("not a string: {other:?}"),
        }
    }
    fn list(&self) -> &[Json] {
        match self {
            Json::List(items) => items,
            other => panic!("not a list: {other:?}"),
        }
    }
    fn number(&self) -> f64 {
        match self {
            Json::Number(n) => *n,
            other => panic!("not a number: {other:?}"),
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn peek(&self) -> u8 {
        *self.bytes.get(self.at).expect("unexpected end")
    }
    fn expect(&mut self, c: u8) {
        assert_eq!(self.peek(), c, "at {}", self.at);
        self.at += 1;
    }
    fn value(&mut self) -> Json {
        match self.peek() {
            b'{' => {
                self.at += 1;
                let mut pairs = Vec::new();
                if self.peek() == b'}' {
                    self.at += 1;
                    return Json::Object(pairs);
                }
                loop {
                    let key = self.string();
                    self.expect(b':');
                    pairs.push((key, self.value()));
                    match self.peek() {
                        b',' => self.at += 1,
                        b'}' => {
                            self.at += 1;
                            return Json::Object(pairs);
                        }
                        c => panic!("unexpected {}", c as char),
                    }
                }
            }
            b'[' => {
                self.at += 1;
                let mut items = Vec::new();
                if self.peek() == b']' {
                    self.at += 1;
                    return Json::List(items);
                }
                loop {
                    items.push(self.value());
                    match self.peek() {
                        b',' => self.at += 1,
                        b']' => {
                            self.at += 1;
                            return Json::List(items);
                        }
                        c => panic!("unexpected {}", c as char),
                    }
                }
            }
            b'"' => Json::Text(self.string()),
            b'n' => {
                assert_eq!(&self.bytes[self.at..self.at + 4], b"null");
                self.at += 4;
                Json::Null
            }
            _ => {
                let start = self.at;
                while self.at < self.bytes.len()
                    && matches!(self.bytes[self.at], b'0'..=b'9' | b'-' | b'.')
                {
                    self.at += 1;
                }
                Json::Number(
                    std::str::from_utf8(&self.bytes[start..self.at])
                        .unwrap()
                        .parse()
                        .unwrap(),
                )
            }
        }
    }
    fn string(&mut self) -> String {
        self.expect(b'"');
        let mut out = Vec::new();
        loop {
            let c = self.peek();
            self.at += 1;
            match c {
                b'"' => return String::from_utf8(out).unwrap(),
                b'\\' => {
                    let e = self.peek();
                    self.at += 1;
                    match e {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let hex =
                                std::str::from_utf8(&self.bytes[self.at..self.at + 4]).unwrap();
                            self.at += 4;
                            let ch = char::from_u32(u32::from_str_radix(hex, 16).unwrap()).unwrap();
                            let mut buf = [0; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        other => panic!("bad escape {}", other as char),
                    }
                }
                c => {
                    assert!(c >= 0x20, "raw control character in a JSON string");
                    out.push(c);
                }
            }
        }
    }
}

fn parse(line: &str) -> Json {
    let mut reader = Reader {
        bytes: line.as_bytes(),
        at: 0,
    };
    let value = reader.value();
    assert_eq!(reader.at, line.len(), "trailing text");
    value
}

fn rich() -> Diagnostic {
    Diagnostic::new(&BAD_VALUE, &[("value", "x\"1".into())])
        .with_span(Span::new("level.atl", 14, 15).with_pointer("/entities/3/health"))
        .with_label(Span::new("level.atl", 0, 3), "declared here")
        .with_note("health is a number")
        .with_fix(
            Fix::new("Use 100", Applicability::Safe).edit(Span::new("level.atl", 14, 15), "100"),
        )
        .with_cause("parse error")
        .with_context("tick", "7")
        .with_origin("atlas 0.1")
}

#[test]
fn the_json_form_is_one_line_with_every_field() {
    let line = rich().to_json_line();
    assert!(!line.contains('\n'));
    let json = parse(&line);
    assert!((json.get("v").number() - f64::from(JSON_VERSION)).abs() < f64::EPSILON);
    assert_eq!(json.get("code").text(), "ATL-TEST-0001");
    assert_eq!(json.get("severity").text(), "error");
    assert_eq!(json.get("kind").text(), "content");
    assert_eq!(json.get("message").text(), "Bad value `x\"1`");
    assert_eq!(json.get("args").get("value").text(), "x\"1");
    assert_eq!(json.get("span").get("file").text(), "level.atl");
    assert!((json.get("span").get("start").number() - 14.0).abs() < f64::EPSILON);
    assert!((json.get("span").get("end").number() - 15.0).abs() < f64::EPSILON);
    assert_eq!(json.get("span").get("pointer").text(), "/entities/3/health");
    assert_eq!(
        json.get("labels").list()[0].get("text").text(),
        "declared here"
    );
    assert_eq!(json.get("notes").list()[0].text(), "health is a number");
    let fix = &json.get("fixes").list()[0];
    assert_eq!(fix.get("applicability").text(), "safe");
    assert_eq!(fix.get("edits").list()[0].get("replacement").text(), "100");
    assert_eq!(json.get("causes").list()[0].text(), "parse error");
    assert_eq!(json.get("hints").list()[0].text(), "Use a number.");
    assert_eq!(json.get("context").get("tick").text(), "7");
    assert_eq!(json.get("origin").text(), "atlas 0.1");
    assert_eq!(json.get("explain").text(), "atlas explain ATL-TEST-0001");
    assert!((json.get("count").number() - 1.0).abs() < f64::EPSILON);
}

#[test]
fn absent_values_are_null_and_the_order_of_keys_is_fixed() {
    let line = Diagnostic::new(&UNUSED, &[("name", "x".into())]).to_json_line();
    let json = parse(&line);
    for key in ["location", "span", "subject", "origin"] {
        assert_eq!(json.get(key), &Json::Null, "{key}");
    }
    assert_eq!(json.get("labels").list().len(), 0);
    assert_eq!(json.get("severity").text(), "warning");
    let keys: Vec<&str> = match &json {
        Json::Object(pairs) => pairs.iter().map(|(k, _)| k.as_str()).collect(),
        _ => unreachable!(),
    };
    assert_eq!(
        keys,
        [
            "v", "code", "severity", "kind", "message", "args", "location", "span", "subject",
            "labels", "notes", "fixes", "causes", "hints", "context", "origin", "explain", "count"
        ]
    );
    assert_eq!(
        line,
        Diagnostic::new(&UNUSED, &[("name", "x".into())]).to_json_line()
    );
}

#[test]
fn text_with_quotes_controls_and_unicode_survives_the_round_trip() {
    for text in [
        "",
        "a\"b\\c",
        "line\nbreak\r\ttab",
        "\u{1}\u{1f}",
        "\u{e1}\u{e9}\u{ed}\u{f1} \u{65e5}\u{672c}\u{8a9e} \u{1f3ae}",
    ] {
        let d = Diagnostic::new(&UNUSED, &[("name", text.into())]).with_note(text);
        let json = parse(&d.to_json_line());
        assert_eq!(json.get("args").get("name").text(), text);
        assert_eq!(json.get("notes").list()[0].text(), text);
    }
}

#[test]
fn line_of_finds_line_column_and_text() {
    let src = "ab\ncde\r\nfgh";
    assert_eq!(line_of(src, 0), (1, 1, "ab"));
    assert_eq!(
        line_of(src, 2),
        (1, 3, "ab"),
        "the newline belongs to its line"
    );
    assert_eq!(line_of(src, 3), (2, 1, "cde"));
    assert_eq!(line_of(src, 5), (2, 3, "cde"));
    assert_eq!(
        line_of(src, 6),
        (2, 4, "cde"),
        "a carriage return is not part of the text"
    );
    assert_eq!(line_of(src, 8), (3, 1, "fgh"));
    assert_eq!(
        line_of(src, 99),
        (3, 4, "fgh"),
        "past the end maps to the end"
    );
    let wide = "a\u{f1}b";
    assert_eq!(
        line_of(wide, 3),
        (1, 3, "a\u{f1}b"),
        "columns count characters"
    );
    assert_eq!(
        line_of(wide, 2),
        (1, 2, "a\u{f1}b"),
        "inside a character rounds down"
    );
    assert_eq!(line_of("", 0), (1, 1, ""));
}

const SOURCE: &str = "let x = 1;\nlet y = ;\n";

#[test]
fn the_text_form_shows_the_line_and_underlines_the_span() {
    let second = SOURCE.rfind(';').unwrap();
    let d = Diagnostic::new(&BAD_VALUE, &[("value", "<empty>".into())])
        .with_span(Span::new("a.rs", second, second + 1))
        .with_label(Span::new("a.rs", 4, 5), "declared here")
        .with_note("values are numbers")
        .with_fix(Fix::new("Insert 0", Applicability::Maybe));
    let text = d.render(|file| (file == "a.rs").then_some(SOURCE));
    let expected = "\
error[ATL-TEST-0001]: Bad value `<empty>`
  --> a.rs:2:9
  |
2 | let y = ;
  |         ^
  |
1 | let x = 1;
  |     ^ declared here
   = note: values are numbers
   = help: Use a number.
   = fix (maybe): Insert 0
   = explain: atlas explain ATL-TEST-0001
";
    assert_eq!(text, expected);
}

#[test]
fn unknown_files_and_multi_line_spans_degrade_gracefully() {
    let d =
        Diagnostic::new(&UNUSED, &[("name", "m".into())]).with_span(Span::new("gone.atl", 3, 9));
    assert!(d.render(|_| None).contains("--> gone.atl (bytes 3..9)"));
    let both = SOURCE.len() - 1;
    let d = Diagnostic::new(&UNUSED, &[("name", "m".into())]).with_span(Span::new("a.rs", 4, both));
    let text = d.render(|_| Some(SOURCE));
    assert!(text.contains("1 | let x = 1;"));
    assert!(
        text.contains("|     ^^^^^^"),
        "underline stops at the end of the first line: {text}"
    );
}

#[test]
fn a_location_without_a_span_is_shown_as_an_arrow() {
    let d =
        Diagnostic::new(&UNUSED, &[("name", "m".into())]).at(crate::Location::new("x.rs", 3, 9));
    assert!(d.render(|_| None).contains("--> x.rs:3:9"));
}

fn edit(start: usize, end: usize, text: &str) -> Edit {
    Edit {
        span: Span::new("f", start, end),
        replacement: text.to_owned(),
    }
}

fn apply(source: &str, edits: &[Edit]) -> crate::Result<String> {
    apply_edits(source, &edits.iter().collect::<Vec<_>>())
}

#[test]
fn edits_replace_insert_and_delete_in_any_order() {
    let src = "hello world";
    assert_eq!(apply(src, &[]).unwrap(), src);
    assert_eq!(apply(src, &[edit(0, 5, "howdy")]).unwrap(), "howdy world");
    assert_eq!(apply(src, &[edit(5, 5, ",")]).unwrap(), "hello, world");
    assert_eq!(apply(src, &[edit(5, 11, "")]).unwrap(), "hello");
    let two = [edit(6, 11, "there"), edit(0, 5, "oh")];
    assert_eq!(
        apply(src, &two).unwrap(),
        "oh there",
        "the order of the list does not matter"
    );
    assert_eq!(
        apply(src, &[edit(0, 5, "a"), edit(5, 11, "b")]).unwrap(),
        "ab",
        "touching edits are fine"
    );
    assert_eq!(apply("a\u{f1}b", &[edit(1, 3, "n")]).unwrap(), "anb");
    assert_eq!(
        apply(src, &[edit(11, 11, "!")]).unwrap(),
        "hello world!",
        "insertion at the end"
    );
}

#[test]
fn bad_edits_are_refused_with_a_code() {
    let src = "a\u{f1}b";
    let code = |r: crate::Result<String>| r.unwrap_err().to_string();
    assert!(code(apply(src, &[edit(0, 9, "")])).contains("ATL-CORE-0014"));
    assert!(
        code(apply(src, &[edit(2, 3, "")])).contains("ATL-CORE-0014"),
        "inside a two-byte character"
    );
    assert!(
        code(apply(src, &[edit(3, 1, "")])).contains("ATL-CORE-0014"),
        "start after end"
    );
    assert!(code(apply("hello", &[edit(0, 3, "a"), edit(2, 4, "b")])).contains("ATL-CORE-0015"));
    assert!(
        code(apply("hello", &[edit(1, 1, "a"), edit(1, 1, "b")])).contains("ATL-CORE-0015"),
        "two insertions at one point"
    );
    assert!(
        code(apply("hello", &[edit(0, 5, "a"), edit(2, 2, "b")])).contains("ATL-CORE-0015"),
        "an insertion inside a replaced range"
    );
}

#[test]
fn a_safe_fix_applies_to_the_text_it_was_computed_for() {
    let d = Diagnostic::new(&BAD_VALUE, &[("value", String::new())])
        .with_fix(Fix::new("Insert 0", Applicability::Safe).edit(Span::new("a.rs", 19, 20), "0;"));
    let edits: Vec<&Edit> = d
        .fixes
        .iter()
        .filter(|f| f.applicability == Applicability::Safe)
        .flat_map(|f| &f.edits)
        .collect();
    assert_eq!(
        apply_edits(SOURCE, &edits).unwrap(),
        "let x = 1;\nlet y = 0;\n"
    );
}

#[test]
fn applicability_is_ordered_from_manual_to_safe() {
    assert!(Applicability::Manual < Applicability::Maybe);
    assert!(Applicability::Maybe < Applicability::Safe);
    let names: Vec<&str> = [
        Applicability::Manual,
        Applicability::Maybe,
        Applicability::Safe,
    ]
    .iter()
    .map(|a| a.name())
    .collect();
    assert_eq!(names, ["manual", "maybe", "safe"]);
}

#[test]
fn the_test_registry_is_valid() {
    crate::validate_registry(TEST_REGISTRY).unwrap();
    crate::validate_registry(crate::errors::REGISTRY).unwrap();
}

#[test]
fn a_plain_diagnostic_still_displays_as_before() {
    let d = rich();
    assert_eq!(d.to_string(), "ATL-TEST-0001: Bad value `x\"1`");
    assert_eq!(d.explain_command(), "atlas explain ATL-TEST-0001");
}

#[test]
fn an_end_inside_a_character_is_refused_too() {
    let error = apply("a\u{f1}b", &[edit(0, 2, "")])
        .unwrap_err()
        .to_string();
    assert!(error.contains("ATL-CORE-0014"), "{error}");
}

#[test]
fn carriage_returns_are_escaped_in_json_and_dropped_from_shown_lines() {
    let json = Diagnostic::new(&UNUSED, &[("name", "a\rb".into())]).to_json_line();
    assert!(json.contains("a\\rb"), "{json}");
    assert!(!json.contains('\r'));
    assert_eq!(line_of("x\r\ny", 0).2, "x");
}
