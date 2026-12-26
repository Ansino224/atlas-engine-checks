//! The programs of the design pages (`docs/design/foundations`), which are the first files of the
//! language. The public snapshot has no design pages, so its checks leave this test out.

use atlas_script_ats::{format_snippet, parse_snippet};

use super::common::{assert_lossless, codes};

const PAGES: [&str; 2] = ["atlasscript-language.md", "atlasscript-grammar.md"];

/// The programs of a page: its `text` blocks that are neither grammar nor another language.
fn programs(page: &str) -> Vec<(usize, String)> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/design/foundations")
        .join(page);
    let text = std::fs::read_to_string(&path).unwrap();
    let mut out = Vec::new();
    let mut open: Option<(usize, String)> = None;
    for (number, line) in text.lines().enumerate() {
        match &mut open {
            Some((start, body)) if line == "```" => {
                if !body.contains(" ;\n")
                    && !body.contains("[behaviour]")
                    && !body.contains("signal ")
                {
                    out.push((*start, std::mem::take(body)));
                }
                open = None;
            }
            Some((_, body)) => {
                body.push_str(line);
                body.push('\n');
            }
            None if line == "```text" => open = Some((number + 2, String::new())),
            None => {}
        }
    }
    out
}

#[test]
fn design_page_programs_parse_and_keep_their_format() {
    let mut count = 0;
    for page in PAGES {
        for (line, text) in programs(page) {
            count += 1;
            let name = format!("{page}:{line}");
            let parsed = parse_snippet(&name, &text);
            let messages: Vec<String> = parsed
                .diagnostics
                .iter()
                .map(|d| d.render(|_| Some(&text)))
                .collect();
            assert_eq!(
                codes(&parsed),
                [0_u16; 0],
                "{name}\n{}",
                messages.join("\n")
            );
            assert_lossless(&parsed.tree);
            let pretty = format_snippet(&name, &text).unwrap();
            assert_eq!(pretty, text, "{name} is not in the one format");
        }
    }
    assert_eq!(
        count, PROGRAMS,
        "a program was added to or taken from the pages"
    );
}

/// How many programs the two pages hold.
const PROGRAMS: usize = 18;
