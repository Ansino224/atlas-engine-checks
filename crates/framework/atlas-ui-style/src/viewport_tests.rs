//! The axis tokens: the values of the visual language page, seen on every surface that carries
//! them, and read as a letter in every theme.

use crate::color::{contrast_ratio, Rgba};
use crate::theme::{ColorRole, Theme};
use crate::viewport::{axis_text, AXIS_COLORS};

#[test]
fn the_axis_tokens_are_the_values_of_the_page() {
    let page = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../docs/design/studio/studio-visual-language.md");
    let page = std::fs::read_to_string(page).expect("the page");
    for (name, color) in ["axis_x", "axis_y", "axis_z"].iter().zip(AXIS_COLORS) {
        let row = format!("| `viewport.{name}` | `{color}` |");
        assert!(page.contains(&row), "no row {row}");
    }
}

#[test]
fn an_axis_letter_can_be_read_in_every_theme() {
    for theme in [
        Theme::studio(),
        Theme::dark(),
        Theme::light(),
        Theme::high_contrast(),
    ] {
        let light = theme.kind == crate::theme::ThemeKind::Light;
        for (axis, token) in AXIS_COLORS.into_iter().enumerate() {
            let letter = axis_text(axis, &theme).expect("an axis");
            // On a dark surface a letter is the token; on a light one it is darker, as text is.
            let least = if light {
                theme.kind.minimums().text
            } else {
                assert_eq!(letter, token);
                theme.kind.minimums().ui
            };
            for surface in [ColorRole::BgPanel, ColorRole::BgOverlay] {
                let ratio = contrast_ratio(letter, theme.color(surface));
                assert!(
                    ratio >= least,
                    "{axis} on {} of {:?}: {ratio:.2}",
                    surface.name(),
                    theme.kind
                );
            }
        }
        assert_eq!(axis_text(3, &theme), None::<Rgba>);
    }
}
