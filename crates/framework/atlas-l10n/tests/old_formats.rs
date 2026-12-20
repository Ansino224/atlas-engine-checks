//! Old files keep loading (docs/design/foundations/format-upgrades.md): every fixture of the
//! format under `tests/fixtures/formats/<format>/v<N>/` is read and a few values are checked.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own fixtures must give"
)]

use atlas_l10n::{Message, StringTable};

fn fixture(format: &str, version: u32, file: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats")
        .join(format)
        .join(format!("v{version}"))
        .join(file);
    std::fs::read_to_string(&path).unwrap()
}

#[test]
fn old_catalogue_fixtures_load() {
    let table = StringTable::parse("en.atl", &fixture("catalogue", 1, "en.atl")).unwrap();
    assert_eq!(table.len(), 2);
    assert!(matches!(table.get("title"), Some(Message::Text(_))));
    assert!(matches!(
        table.get("items"),
        Some(Message::Plural { one: Some(_), .. })
    ));
}
