//! Old files keep loading (docs/design/foundations/format-upgrades.md): every fixture of the
//! format under `tests/fixtures/formats/<format>/v<N>/` is read and a few values are checked.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own fixtures must give"
)]

use atlas_ui::containers::DockTree;

fn fixture(format: &str, version: u32, file: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats")
        .join(format)
        .join(format!("v{version}"))
        .join(file);
    std::fs::read_to_string(&path).unwrap()
}

#[test]
fn old_dock_fixtures_load() {
    let text = fixture("dock", 1, "layout.txt");
    let tree = DockTree::from_text(&text).unwrap();
    assert_eq!(tree.panels().len(), 5);
    assert!(tree.contains("inspector"));
    assert_eq!(tree.floating().len(), 1);
    // Written again it is the newest version; version 1 had nothing the new one lacks.
    assert_eq!(
        tree.to_text(),
        text.replacen("atlas-dock 1", "atlas-dock 2", 1)
    );
    assert!(!tree.in_pixels());
    let text = fixture("dock", 2, "layout.txt");
    let tree = DockTree::from_text(&text).unwrap();
    assert!(tree.in_pixels());
    assert!(tree.holds("console") && !tree.contains("console"));
    assert_eq!(tree.to_text(), text);
}
