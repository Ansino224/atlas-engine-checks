use atlas_core::fuzz::mutations;
use atlas_script_as::{document_symbols, folding_ranges, format, parse, MAX_DEPTH};

use super::common::{assert_lossless, significant, SAMPLES};

/// A small xorshift generator (Marsaglia), so the random inputs are the same on every run.
struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Pieces that random inputs are made of: tokens of every class and fragments of bad input.
const PIECES: [&str; 48] = [
    "class",
    "interface",
    "enum",
    "namespace",
    "funcdef",
    "typedef",
    "import",
    "mixin",
    "shared",
    "if",
    "else",
    "for",
    "while",
    "do",
    "switch",
    "case",
    "default",
    "return",
    "try",
    "catch",
    "int",
    "void",
    "const",
    "auto",
    "x",
    "Foo",
    "1",
    "0x",
    "1.5e",
    "\"s",
    "'c'",
    "\"\"\"h",
    "(",
    ")",
    "{",
    "}",
    "[",
    "]",
    "<",
    ">",
    ";",
    ",",
    "::",
    "@",
    "=",
    "+",
    "/*",
    "// c\n",
];

/// Runs every stage on `text`: nothing may panic, the tree stays lossless, every diagnostic is
/// coded in the `LANG` domain, and a file that formats formats idempotently.
fn check(text: &str) {
    let parsed = parse("fuzz.as", text);
    assert_lossless(&parsed.tree);
    for d in &parsed.diagnostics {
        assert_eq!(d.code.domain(), "LANG", "{d}");
        let span = d.span.as_ref().unwrap();
        assert!(span.start <= span.end && span.end <= text.len());
    }
    let _ = document_symbols(&parsed.tree);
    let _ = folding_ranges(&parsed.tree);
    match format("fuzz.as", text) {
        Ok(pretty) => {
            assert!(parsed.diagnostics.is_empty());
            assert_eq!(
                format("fuzz.as", &pretty).unwrap(),
                pretty,
                "not idempotent: {text:?}"
            );
            assert_eq!(
                significant(&parse("fuzz.as", &pretty).tree),
                significant(&parsed.tree),
                "the formatter changed the tokens of {text:?}"
            );
        }
        Err(e) => assert_eq!(e.code().to_string(), "ATL-LANG-0009"),
    }
}

#[test]
fn damaged_input_never_panics() {
    // Damaged copies of every sample.
    for (_, text) in SAMPLES {
        for damaged in mutations(text.as_bytes(), 200) {
            check(&String::from_utf8_lossy(&damaged));
        }
    }
    // Random soups of tokens and fragments.
    let mut rng = XorShift(0x2545_F491_4F6C_DD1D);
    for _ in 0..400 {
        let len = rng.below(60);
        let mut text = String::new();
        for _ in 0..len {
            text.push_str(PIECES[rng.below(PIECES.len())]);
            if rng.below(3) == 0 {
                text.push(' ');
            }
        }
        check(&text);
    }
    // Nesting far deeper than the limit is reported once, not followed into a stack overflow.
    let deep = 50 * MAX_DEPTH;
    for text in [
        format!("int a = {}1{};", "(".repeat(deep), ")".repeat(deep)),
        format!("void f() {}{}", "{".repeat(deep), "}".repeat(deep)),
        format!("void f() {{ x = {}1; }}", "-".repeat(deep)),
        format!("array<{}int{}> a;", "array<".repeat(deep), ">".repeat(deep)),
        format!("int a = {}1{};", "{".repeat(deep), "}".repeat(deep)),
        format!("void f() {{ {} }}", "if (a) ".repeat(deep)),
        format!("void f() {{ {} }}", "(".repeat(deep)),
    ] {
        let parsed = parse("deep.as", &text);
        assert_lossless(&parsed.tree);
        let deep_errors = parsed
            .diagnostics
            .iter()
            .filter(|d| d.code.to_string() == "ATL-LANG-0008")
            .count();
        assert_eq!(deep_errors, 1, "{}", &text[..40]);
        check(&text);
    }
}
