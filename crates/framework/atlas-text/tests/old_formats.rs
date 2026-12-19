//! Old files keep loading (docs/design/foundations/format-upgrades.md): every fixture of the
//! format under `tests/fixtures/formats/<format>/v<N>/` is read and a few values are checked.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own fixtures must give"
)]

use atlas_text::FontManifest;

fn fixture(format: &str, version: u32, file: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats")
        .join(format)
        .join(format!("v{version}"))
        .join(file);
    std::fs::read_to_string(&path).unwrap()
}

#[test]
fn old_fonts_fixtures_load() {
    let manifest = FontManifest::from_text(&fixture("fonts", 1, "manifest.txt")).unwrap();
    assert_eq!(manifest.entries.len(), 2);
    assert_eq!(manifest.entries[0].family, "Example Sans");
    assert_eq!(manifest.entries[0].source_hash, 0xff);
    assert!(manifest.entries[1].italic);
    assert_eq!(manifest.entries[1].stretch, 75);
}
