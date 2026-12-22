//! Fuzz-lite: damaged documents never panic, and what still reads writes back to the same value.

use atlas_core::fuzz::mutations;

use crate::{parse, to_text, Limits};

const SAMPLE: &str = "//! atlas config 1
{ gravity: 9.81, name: \"arena\", tags: [\"a\", \"b\"], nested: { n: -3, on: true, none: null } }
";

#[test]
fn damaged_documents_never_panic_and_what_reads_round_trips() {
    let limits = Limits::default();
    let mut read = 0_u32;
    for bytes in mutations(SAMPLE.as_bytes(), 20_000) {
        let text = String::from_utf8_lossy(&bytes);
        if let Ok(document) = parse("fuzz.atl", &text, &limits) {
            read += 1;
            let written = to_text(&document).expect("a document that was read can be written");
            let again = parse("fuzz.atl", &written, &limits).expect("the written text reads");
            assert_eq!(again.value, document.value, "round trip changed {text:?}");
        }
    }
    assert!(
        read > 100,
        "only {read} damaged copies still read: the corpus is too harsh"
    );
}

#[test]
fn the_limits_hold_on_damaged_deep_input() {
    let limits = Limits::default();
    let deep = format!(
        "//! atlas config 1
{}{}
",
        "[".repeat(5000),
        "]".repeat(5000)
    );
    for bytes in mutations(deep.as_bytes(), 200) {
        let _ = parse("fuzz.atl", &String::from_utf8_lossy(&bytes), &limits);
    }
}
