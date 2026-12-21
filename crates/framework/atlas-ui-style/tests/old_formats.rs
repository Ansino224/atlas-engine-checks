//! Old files keep loading (docs/design/foundations/format-upgrades.md): every fixture of the
//! format under `tests/fixtures/formats/<format>/v<N>/` is read and a few values are checked.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own fixtures must give"
)]

use atlas_ui_style::serial::{theme_from_text, theme_to_text};
use atlas_ui_style::{ColorRole, Rgba, Theme, ThemeKind};

fn fixture(format: &str, version: u32, file: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats")
        .join(format)
        .join(format!("v{version}"))
        .join(file);
    std::fs::read_to_string(&path).unwrap()
}

#[test]
fn old_theme_fixtures_load() {
    // The writer's own text of its time: every role it had. A role added since (`play_frame`,
    // 2026-11-30) comes from the base, and the writer's text today holds every line of it.
    let text = fixture("theme", 1, "daylight.atl");
    let daylight = theme_from_text("daylight.atl", &text).unwrap();
    assert_eq!(daylight.name, "Daylight");
    assert_eq!(daylight.theme.kind, ThemeKind::Light);
    assert_eq!(daylight.theme, Theme::light());
    let written = theme_to_text(&daylight).unwrap();
    assert!(text.lines().all(|l| written.lines().any(|w| w == l)));
    assert_eq!(theme_from_text("again.atl", &written).unwrap(), daylight);

    // A partial theme: the roles it leaves out come from its base.
    let amber = theme_from_text("amber.atl", &fixture("theme", 1, "amber.atl")).unwrap();
    assert_eq!(amber.name, "Amber");
    assert_eq!(amber.theme.kind, ThemeKind::Dark);
    assert_eq!(
        amber.theme.color(ColorRole::Accent),
        Rgba::rgb(0xe8, 0xa3, 0x3d)
    );
    assert_eq!(
        amber.theme.color(ColorRole::Scrim),
        Rgba::parse_hex("#00000080").unwrap()
    );
    assert_eq!(
        amber.theme.color(ColorRole::TextTertiary),
        Theme::dark().color(ColorRole::TextTertiary)
    );
}
