//! Blocks by spaces: four a level, a coded error with a fix for anything else, and the meaning
//! that the error reports is the meaning the fixed file has.

use atlas_script_ats::parse;

use super::common::{assert_lossless, codes, fixed, line, shape, WHOLE};

/// `WHOLE` with another text for each level.
fn indented(with: &str) -> String {
    let mut out = String::new();
    for line in WHOLE.lines() {
        let code = line.trim_start_matches(' ');
        out.push_str(&with.repeat((line.len() - code.len()) / 4));
        out.push_str(code);
        out.push('\n');
    }
    out
}

#[test]
fn a_tab_is_an_error_with_a_fix() {
    let text = "#! atlas script 1\n\nfunc f():\n\tlet a = 1\n\tif a == 1:\n\t\treturn\n";
    let parsed = parse("tab.ats", text);
    assert_eq!(codes(&parsed), [4], "one message for the file");
    assert_eq!(line(text, &parsed.diagnostics[0]), 4);
    let fix = &parsed.diagnostics[0].fixes[0];
    assert_eq!(fix.applicability, atlas_core::Applicability::Safe);
    assert_eq!(
        fixed(text, &parsed.diagnostics),
        "#! atlas script 1\n\nfunc f():\n    let a = 1\n    if a == 1:\n        return\n"
    );
    assert_eq!(
        fixed(&indented("\t"), &parse("t", &indented("\t")).diagnostics),
        WHOLE
    );
}

#[test]
fn a_wrong_step_of_spaces_never_changes_the_meaning() {
    let right = shape(&parse("whole.ats", WHOLE).tree);
    for step in ["  ", "   ", "     ", "        ", " "] {
        let text = indented(step);
        let parsed = parse("step.ats", &text);
        assert_eq!(codes(&parsed), [5], "a step of {}", step.len());
        assert_eq!(shape(&parsed.tree), right, "a step of {}", step.len());
        assert_eq!(fixed(&text, &parsed.diagnostics), WHOLE);
    }
    // One line moved by any number of spaces: either the file is refused, and what the message
    // proposes is what the parser read, or the line is at a level and that is what it says.
    let lines: Vec<&str> = WHOLE.lines().collect();
    for (i, moved) in lines.iter().enumerate().skip(1) {
        let code = moved.trim_start();
        if code.is_empty() || code.starts_with("# ") {
            continue;
        }
        for spaces in 0..14 {
            let mut copy: Vec<String> = lines.iter().map(|&l| l.to_owned()).collect();
            copy[i] = format!("{}{code}", " ".repeat(spaces));
            let text = copy.join("\n") + "\n";
            let parsed = parse("moved.ats", &text);
            assert_lossless(&parsed.tree);
            let steps: Vec<_> = parsed
                .diagnostics
                .iter()
                .filter(|d| d.code.number() == 5)
                .cloned()
                .collect();
            if spaces % 4 != 0 {
                assert!(!steps.is_empty(), "line {} with {spaces} spaces", i + 1);
            }
            let mended = fixed(&text, &steps);
            let again = parse("moved.ats", &mended);
            assert!(!codes(&again).contains(&5), "line {}: {mended}", i + 1);
            assert_eq!(shape(&again.tree), shape(&parsed.tree), "line {}", i + 1);
        }
    }
}

#[test]
fn a_line_that_opens_nothing_has_no_deeper_line() {
    let text = "#! atlas script 1\n\nfunc f():\n    g()\n        h()\n  i()\n";
    let parsed = parse("deep.ats", text);
    assert_eq!(codes(&parsed), [5, 5, 29]);
    assert!(
        parsed.diagnostics[0].message.contains("8 spaces"),
        "{}",
        parsed.diagnostics[0].message
    );
    let fix = &parsed.diagnostics[0].fixes[0];
    assert_eq!(
        fix.applicability,
        atlas_core::Applicability::Maybe,
        "a guess is shown first"
    );
    // Half way between two levels is the deeper one: the line stays in its block.
    let half = parse(
        "half.ats",
        "#! atlas script 1\n\nfunc f():\n    g()\n  let a = 1\n",
    );
    assert_eq!(codes(&half), [5]);
    assert_eq!(half.tree.root.nodes().count(), 1);
}
