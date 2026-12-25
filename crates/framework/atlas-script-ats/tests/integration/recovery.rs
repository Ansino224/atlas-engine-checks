//! One broken line gives one message, and the lines after it are read as if it were right.

use atlas_script_ats::parse;

use super::common::{assert_lossless, codes, line};

/// The broken lines and the line, from 1, of each message.
fn lines_of(text: &str) -> Vec<usize> {
    let parsed = parse("broken.ats", text);
    assert_lossless(&parsed.tree);
    parsed.diagnostics.iter().map(|d| line(text, d)).collect()
}

#[test]
fn a_broken_line_does_not_hide_the_next_error() {
    // Each broken line, alone on line 4, and a second error on line 6 that must still be found.
    for broken in [
        "let = 3",
        "let a 3",
        "let a = ",
        "let a = (1 + 2",
        "let a = f(1, [2, 3",
        "let a = f(1,",
        "let a = 1)",
        "let a = \"open",
        "let a = \"{b\"",
        "let a = 1 $ 2",
        "let a = 1 +",
        "let a = 1..2",
        "a.b.",
        "if a",
        "if a = 1: pass",
        "while : pass",
        "for in b: pass",
        "return return",
        "emit",
        "match a: pass",
        "component Lamp:",
        "@",
        "a b c",
        "else: pass",
        "}",
    ] {
        let text = format!(
            "#! atlas script 1\n\nfunc f():\n    {broken}\n    let good = 1\n    let 5 = 1\n\nfunc g():\n    let 6 = 1\n"
        );
        assert_eq!(
            lines_of(&text),
            [4, 6, 9],
            "{broken}\n{:?}",
            parse("", &text).diagnostics
        );
    }
}

#[test]
fn the_lines_under_a_broken_head_are_still_read() {
    for head in [
        "func f(:",
        "func f()",
        "func (a: int):",
        "func f(a: int:",
        "func f(a: int) - int:",
        "funk f():",
        "system s(a A):",
    ] {
        let text = format!("#! atlas script 1\n\n{head}\n    let a = 1\n    let 5 = 1\n\nfunc g():\n    let 6 = 1\n");
        assert_eq!(
            lines_of(&text),
            [3, 5, 8],
            "{head}\n{:?}",
            parse("", &text).diagnostics
        );
    }
    let text = "#! atlas script 1\n\ncomponent lamp\n    on tick\n        let 5 = 1\n    var 3\n";
    assert_eq!(lines_of(text), [3, 4, 5, 6]);
}

#[test]
fn a_file_of_the_other_language_gets_one_message() {
    let text = "class Health {\n    double current = 100.0;\n    void hit() {\n        current -= 1;\n    }\n}\n";
    assert_eq!(codes(&parse("health.ats", text)), [31]);
}
