//! Fuzz-lite: every reader of untrusted text (documents, source files, manifests, git output,
//! cargo metadata) survives damaged input without a panic.

use atlas_core::fuzz::mutations;

use crate::api_style::{allowed_rule, check_text};
use crate::content_loss::{check_with, parse_allowed, History};
use crate::docs::{is_local_document, links};
use crate::language::line_hit;
use crate::layers::{external_dependencies, mentions_editor_feature, parse_metadata, Date};
use crate::test_support::Fixture;
use crate::tunables::{declared_keys, find_tunable, has_fixed_reason, is_numeric_const};

/// How many damaged copies of each sample a run reads.
const COPIES: u64 = 20_000; // fixed: enough variety to reach the edge cases, fast enough for CI

const MARKDOWN: &str = "# Title\n[a](a.md) [b](../b.html#part) [c](https://x.org/c.md) [d](\n\
    text [e](e.md#) and ](f.md) end\n";
const RUST: &str = "// fixed-constants: layout\npub const A: u32 = 1; // tunable: a.b (planned)\n\
    pub(crate) const B: f64 = 2.0; // fixed: format\nlet x = y.sin(); // api-style: allow(float) why\n\
    use std::collections::HashMap;\npub fn can_x() {}\nSpec::new(\"a.b\")\n";
const MANIFEST: &str =
    "[workspace.dependencies]\natlas-core = { path = \"x\" }\nglam = \"=0.30.10\"\n\
    [profile.dev]\nopt-level = 1\n";
const NUMSTAT: &str = "3\t60\tdocs/a.md\n-\t-\timg.png\n0\t0\tx => y\n";
const METADATA: &str = "{\"packages\":[{\"name\":\"atlas-a\",\"manifest_path\":\"/r/crates/core/a/Cargo.toml\",\
    \"dependencies\":[{\"name\":\"x\",\"kind\":null}],\"metadata\":{\"atlas\":{\"tier\":0,\"family\":\"core\",\
    \"status\":\"preview\",\"review_by\":\"2027-01-01\"}}}]}";

fn text_of(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).to_string()
}

#[test]
fn damaged_documents_never_panic_the_link_reader() {
    for bytes in mutations(MARKDOWN.as_bytes(), COPIES) {
        let text = text_of(&bytes);
        for link in links(&text) {
            let _ = is_local_document(&link.target);
        }
    }
}

#[test]
fn damaged_source_never_panics_the_line_rules() {
    for bytes in mutations(RUST.as_bytes(), COPIES) {
        let text = text_of(&bytes);
        let _ = check_text("atlas-a", true, "a.rs", &text);
        for line in text.lines() {
            let _ = line_hit("rs", line);
            let _ = line_hit("md", line);
            let _ = is_numeric_const(line);
            let _ = allowed_rule(line);
            let _ = mentions_editor_feature(line);
        }
        let _ = find_tunable(&text);
        let _ = has_fixed_reason(&text);
        let _ = declared_keys(&text);
    }
}

#[test]
fn damaged_manifests_dates_and_lists_never_panic() {
    for bytes in mutations(MANIFEST.as_bytes(), COPIES) {
        let _ = external_dependencies(&text_of(&bytes));
        let _ = parse_allowed(&text_of(&bytes));
    }
    for bytes in mutations(b"2026-10-10", COPIES) {
        let _ = Date::parse(&text_of(&bytes));
    }
}

#[test]
fn damaged_cargo_metadata_never_panics() {
    let mut read = 0_u32;
    for bytes in mutations(METADATA.as_bytes(), COPIES) {
        if parse_metadata(&text_of(&bytes), "/r").is_ok() {
            read += 1;
        }
    }
    assert!(read > 10, "only {read} damaged documents still read");
    assert!(parse_metadata(METADATA, "/r").is_ok());
}

struct Canned(String);

impl History for Canned {
    fn numstat(&self) -> Result<String, String> {
        Ok(self.0.clone())
    }
    fn old_line_count(&self, _: &str) -> Option<usize> {
        Some(100) // fixed: any size above the minimum
    }
}

#[test]
fn damaged_git_output_never_panics() {
    let fixture = Fixture::new();
    for bytes in mutations(NUMSTAT.as_bytes(), COPIES) {
        let history = Canned(text_of(&bytes));
        let _ = check_with(&fixture.repo(), &history);
    }
}
