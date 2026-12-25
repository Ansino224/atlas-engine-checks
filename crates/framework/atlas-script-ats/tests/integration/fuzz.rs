//! Any input ends with a tree that gives the text back and coded messages, never a panic.

use atlas_core::fuzz::mutations;
use atlas_script_ats::{format, parse, parse_snippet, unbuilt, MAX_DEPTH};

use super::common::{assert_lossless, shape, WHOLE};

/// A small xorshift generator (Marsaglia), so the inputs are the same on every run.
struct XorShift(u64);

impl XorShift {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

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
    let parsed = parse("fuzz.ats", text);
    if let Ok(pretty) = format("fuzz.ats", text) {
        let again = parse("fuzz.ats", &pretty);
        assert_eq!(shape(&again.tree), shape(&parsed.tree), "changed: {text:?}");
        assert_eq!(format("fuzz.ats", &pretty).unwrap(), pretty, "not stable");
    } else {
        assert!(parsed.has_errors());
    }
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
