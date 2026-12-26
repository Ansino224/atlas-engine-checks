//! Any input ends with a tree that gives the text back and coded messages, never a panic.

use atlas_core::fuzz::mutations;
use atlas_script_ats::{check, format, parse, parse_snippet, unbuilt, MAX_DEPTH};

use super::common::{assert_lossless, shape, XorShift, BUILT, WHOLE};
use super::world::bindings;

const PIECES: &str = "and check component const elif else emit enum export false fail for func if \
    import in is let match none not on or pass pub require return shared skip stop struct then \
    true try var wait while any event every interface job restart start system test tick to until \
    uses with x Foo 1 0x 1.5e 2s 90deg \"s\" \"{x}\" \"{ {{ \\q ( ) [ ] { } , : . @ -> = += == != < \
    <= // + - * % # ## ; $ ' \r \t \u{feff} \u{301} \u{4e00}";

/// Every stage on one text: nothing panics, the tree is lossless, the messages are ours and point
/// into the text, and what formats keeps its meaning and formats to itself.
fn run(text: &str) {
    for parsed in [parse("fuzz.ats", text), parse_snippet("fuzz.ats", text)] {
        assert_lossless(&parsed.tree);
        for d in &parsed.diagnostics {
            assert_eq!(d.code.domain(), "ATS", "{d}");
            let span = d.span.as_ref().unwrap();
            assert!(text.get(span.start..span.end).is_some(), "{d}");
            for fix in &d.fixes {
                let edits: Vec<_> = fix.edits.iter().collect();
                atlas_core::apply_edits(text, &edits).unwrap();
            }
        }
        let _ = unbuilt(&parsed.tree);
    }
    meaning(text);
    let parsed = parse("fuzz.ats", text);
    if let Ok(pretty) = format("fuzz.ats", text) {
        let again = parse("fuzz.ats", &pretty);
        assert_eq!(shape(&again.tree), shape(&parsed.tree), "changed: {text:?}");
        assert_eq!(format("fuzz.ats", &pretty).unwrap(), pretty, "not stable");
    } else {
        assert!(parsed.has_errors());
    }
}

/// The checker on one text: its messages point into the text, a file that only reads well has at
/// least one, and what has none is a program the machine takes.
fn meaning(text: &str) {
    let checked = check("fuzz.ats", text, &bindings());
    for d in &checked.diagnostics {
        let span = d.span.as_ref().unwrap();
        assert!(text.get(span.start..span.end).is_some(), "{d}");
        for fix in &d.fixes {
            let edits: Vec<_> = fix.edits.iter().collect();
            atlas_core::apply_edits(text, &edits).unwrap();
        }
    }
    if !checked.has_errors() {
        let script = checked.into_script().unwrap();
        let program = atlas_vm::Program::from_module(&script.module);
        assert!(program.is_ok(), "{text}: {:?}", program.err());
        for unit in &script.units {
            assert!(script.module.function(&unit.entry).is_some());
        }
    }
}

/// A line of `BUILT` with a word of another one: files that read well and are wrong in meaning.
#[test]
fn a_changed_word_never_makes_a_wrong_program() {
    let words: Vec<&str> = BUILT
        .split(|c: char| !(c.is_alphanumeric() || "_.\"".contains(c)))
        .filter(|w| !w.is_empty())
        .collect();
    meaning(BUILT);
    assert_eq!(check("built.ats", BUILT, &bindings()).diagnostics, []);
    let (mut rng, mut good, mut wrong) = (XorShift(0x9E37_79B9_7F4A_7C15), 0, 0);
    for _ in 0..4000 {
        let (from, to) = (words[rng.below(words.len())], words[rng.below(words.len())]);
        let places: Vec<usize> = BUILT.match_indices(from).map(|(at, _)| at).collect();
        let at = places[rng.below(places.len())];
        let text = format!("{}{to}{}", &BUILT[..at], &BUILT[at + from.len()..]);
        meaning(&text);
        if check("fuzz.ats", &text, &bindings()).has_errors() {
            wrong += 1;
        } else {
            good += 1;
        }
    }
    assert!(good > 100 && wrong > 1000, "{good} good, {wrong} wrong");
}

#[test]
fn random_bytes_never_panic() {
    let mut rng = XorShift(0x2545_F491_4F6C_DD1D);
    for _ in 0..3000 {
        let bytes: Vec<u8> = (0..rng.below(80)).map(|_| rng.below(256) as u8).collect();
        run(&String::from_utf8_lossy(&bytes));
    }
    for damaged in mutations(WHOLE.as_bytes(), 1500) {
        run(&String::from_utf8_lossy(&damaged));
    }
    for damaged in mutations(BUILT.as_bytes(), 1500) {
        run(&String::from_utf8_lossy(&damaged));
    }
    let pieces: Vec<&str> = PIECES.split(' ').collect();
    for _ in 0..6000 {
        let mut text = String::new();
        for _ in 0..rng.below(40) {
            text.push_str(pieces[rng.below(pieces.len())]);
            match rng.below(8) {
                0 => text.push('\n'),
                1 => text.push_str("\n    "),
                2 => text.push_str(":\n        "),
                3 => {}
                _ => text.push(' '),
            }
        }
        run(&text);
    }
}

#[test]
fn deep_input_is_one_message_and_never_a_full_stack() {
    let deep = 40 * MAX_DEPTH;
    let mut blocks = String::new();
    for level in 1..4 * MAX_DEPTH {
        blocks.push_str(&"    ".repeat(level));
        blocks.push_str("while true:\n");
    }
    let texts = [
        format!("const A = {}1{}", "(".repeat(deep), ")".repeat(deep)),
        format!("const A = {}1", "(".repeat(deep)),
        format!("const A = {}1{}", "[".repeat(deep), "]".repeat(deep)),
        format!("const A = {}1", "{1: ".repeat(deep)),
        format!("const A = {}1", "f(a: ".repeat(deep)),
        format!("const A = {}1", "- ".repeat(deep)),
        format!("const A = {}1", "not ".repeat(deep)),
        format!("const A = {}1", "if a then ".repeat(deep)),
        format!("const A = {}1", "if a then b else ".repeat(deep)),
        format!("const A = {}1", "func(a): ".repeat(deep)),
        format!("const A: {}int", "List[".repeat(deep)),
        format!("func f(a: {}", "func(".repeat(deep)),
        format!(
            "const A = \"{{{}1{}}}\"",
            "(".repeat(deep),
            ")".repeat(deep)
        ),
        format!("func f():\n{blocks}"),
    ];
    // A thread as small as the main one of Windows (1 MiB), whatever the test runner gives.
    let small = std::thread::Builder::new().stack_size(1 << 20);
    let run_all = move || {
        for text in &texts {
            let parsed = parse("deep.ats", text);
            let count = parsed
                .diagnostics
                .iter()
                .filter(|d| matches!(d.code.number(), 16 | 17))
                .count();
            assert_eq!(count, 1, "{}", &text[..40]);
            run(text);
        }
        // A chain is as long as it wants: it makes no depth.
        for link in ["+ 1 ", "and a ", ".b", "(1)", "[1]"] {
            let text = format!("#! atlas script 1\nconst A = a {}\n", link.repeat(20_000));
            assert!(!parse("chain.ats", &text).has_errors(), "{link}");
            run(&text);
        }
        // The checker says when a value is too deep for what walks it, and takes the others.
        let header = "#! atlas script 1\n";
        for (link, first) in [(" + 1", "1"), (" * 2.0", "1.0"), (".bit_and(1)", "ONE")] {
            for (count, fine) in [(80, true), (20_000, false)] {
                let text = format!(
                    "{header}const ONE = 1\nconst A = {first}{}\n",
                    link.repeat(count)
                );
                let said = check("chain.ats", &text, &bindings()).diagnostics;
                assert_eq!(said.is_empty(), fine, "{link} {count}");
                assert!(said.iter().all(|d| d.code.number() == 17), "{said:?}");
                meaning(&text);
            }
        }
        let nested = |open: &str, close: &str| {
            let (open, close) = (open.repeat(100), close.repeat(100));
            format!("{header}const ONE = 1\nconst A = {open}ONE{close}\n")
        };
        for text in [
            nested("-", ""),
            nested("abs(", ")"),
            nested("(1 + ", ")"),
            nested("(if ONE > 0 then 1 else ", ")"),
            nested("(ONE + ONE + ONE + ONE + ONE + ONE + ", ")"),
        ] {
            meaning(&text);
        }
    };
    small.spawn(run_all).unwrap().join().unwrap();
}

#[test]
fn the_deepest_text_is_the_one_the_documentation_names() {
    let accepted = (1..2 * MAX_DEPTH).take_while(|&deep| {
        let text = format!("const A = {}1{}", "(".repeat(deep), ")".repeat(deep));
        !parse("deep.ats", &text).has_errors()
    });
    // The value itself is the first level.
    assert_eq!(accepted.count(), MAX_DEPTH - 1);
}
