//! The Studio theme: the palette and type of the approved canvas, as written on the visual
//! language page (section 5.6), and its contrast audit.

use crate::audit::audit_theme;
use crate::color::{Oklch, Rgba};
use crate::component::{resolve, Component};
use crate::theme::{Accent, ColorRole, Theme, ThemeKind};
use crate::tokens::{Density, State};

fn hex(v: u32) -> Rgba {
    let [_, r, g, b] = v.to_be_bytes();
    Rgba::rgb(r, g, b)
}

#[test]
fn theme_tokens_match_the_visual_language_page() {
    let t = Theme::studio();
    assert_eq!(t.kind, ThemeKind::Dark);
    // The canvas names (section 5.6): background, panel, raised, field, text, secondary,
    // accent, warning, error.
    for (role, v) in [
        (ColorRole::BgApp, 0x12_14_19),
        (ColorRole::BgPanel, 0x1a_1d_23),
        (ColorRole::BgRaised, 0x26_2a_33),
        (ColorRole::BgInput, 0x23_27_2f),
        (ColorRole::Text, 0xe8_ea_ee),
        (ColorRole::TextMuted, 0xa9_af_ba),
        (ColorRole::Accent, 0x4c_8d_ff),
        (ColorRole::Warning, 0xf0_b4_29),
        (ColorRole::Danger, 0xf2_55_5a),
    ] {
        assert_eq!(t.color(role), hex(v), "{}", role.name());
    }
    // The scrim stays the dark theme's (the one translucent role).
    assert_eq!(
        t.color(ColorRole::Scrim),
        Theme::dark().color(ColorRole::Scrim)
    );
    // Type: 14 px body, 12 px caption, 15 px subtitle; the large steps keep their size.
    let size = |c: Component| resolve(c, State::Rest, &t, Density::Compact).font_size;
    assert_eq!(size(Component::ListRow), 14);
    assert_eq!(size(Component::Keycap), 12);
    assert_eq!(size(Component::PaletteInput), 16);
    let body = resolve(Component::ListRow, State::Rest, &t, Density::Compact);
    assert_eq!(body.line_height, 20);
    // The other themes keep the 13 px body.
    let dark = resolve(
        Component::ListRow,
        State::Rest,
        &Theme::dark(),
        Density::Compact,
    );
    assert_eq!((dark.font_size, dark.line_height), (13, 18));
    assert_eq!(Theme::dark().type_bump(), 0);
    assert_eq!(t.type_bump(), 1);
}

#[test]
fn label_step_is_13px() {
    // The canvas's labels are 13 / 18 next to the 14 / 20 body: the label step does not take
    // the theme's type bump (L-studio-29).
    let t = Theme::studio();
    for c in [Component::Text, Component::FieldLabel] {
        let v = resolve(c, State::Rest, &t, Density::Compact);
        assert_eq!((v.font_size, v.line_height), (13, 18), "{}", c.name());
        // Density still adds room to a label on a touch screen.
        let touch = resolve(c, State::Rest, &t, Density::Touch);
        assert_eq!(touch.font_size, 15, "{}", c.name());
    }
    let body = resolve(Component::ListRow, State::Rest, &t, Density::Compact);
    assert_eq!((body.font_size, body.line_height), (14, 20));
    // Without a bump the label is the body size.
    let dark = resolve(
        Component::FieldLabel,
        State::Rest,
        &Theme::dark(),
        Density::Compact,
    );
    assert_eq!(dark.font_size, 13);
}

#[test]
fn contrast_audit_passes_with_the_new_palette() {
    let violations = audit_theme(&Theme::studio());
    assert!(violations.is_empty(), "{violations:#?}");
}

#[test]
fn the_type_bump_is_a_theme_value_not_a_colour() {
    let grown = Theme::dark().with_type_bump(2);
    assert_ne!(grown, Theme::dark());
    for role in ColorRole::ALL {
        assert_eq!(grown.color(role), Theme::dark().color(role));
    }
    let v = resolve(Component::ListRow, State::Rest, &grown, Density::Touch);
    assert_eq!((v.font_size, v.line_height), (17, 24));
}

/// The angle between two hues, in degrees.
fn hue_gap(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

/// The roles an accent choice may change: the accent family, the focus ring and a selected
/// fill that carries the accent's hue (studio-visual-language section 3: one accent).
const ACCENT_ROLES: [ColorRole; 6] = [
    ColorRole::Accent,
    ColorRole::AccentHover,
    ColorRole::AccentPressed,
    ColorRole::OverrideMarker,
    ColorRole::FocusRing,
    ColorRole::BgSelected,
];

#[test]
fn accent_choice_passes_the_contrast_audit() {
    let bases = [
        Theme::studio(),
        Theme::dark(),
        Theme::light(),
        Theme::light().with_type_bump(1),
        Theme::high_contrast(),
    ];
    for base in bases {
        // Blue is every theme's own accent: choosing it changes nothing (the goldens stay).
        assert_eq!(base.with_accent(Accent::Blue), base);
        for accent in Accent::ALL {
            let t = base.with_accent(accent);
            let violations = audit_theme(&t);
            assert!(
                violations.is_empty(),
                "{:?} with {accent:?}: {violations:#?}",
                base.kind
            );
            for role in ColorRole::ALL {
                if !ACCENT_ROLES.contains(&role) {
                    assert_eq!(
                        t.color(role),
                        base.color(role),
                        "{role:?} is not the accent's"
                    );
                }
            }
            assert_eq!(t.type_bump(), base.type_bump());
        }
    }
    // The four are the canvas's: each one's hue is its canvas colour's, in every theme.
    for accent in [Accent::Violet, Accent::Teal, Accent::Orange] {
        let want = Oklch::from_rgba(accent.canvas()).h;
        for base in [Theme::studio(), Theme::light(), Theme::high_contrast()] {
            let t = base.with_accent(accent);
            let got = Oklch::from_rgba(t.color(ColorRole::Accent)).h;
            assert!(hue_gap(want, got) < 4.0, "{accent:?}: {want} vs {got}");
            assert_eq!(
                t.color(ColorRole::OverrideMarker),
                t.color(ColorRole::Accent)
            );
            assert_ne!(t.color(ColorRole::Accent), base.color(ColorRole::Accent));
        }
    }
    // The high-contrast focus ring stays yellow, apart from any accent.
    let hc = Theme::high_contrast();
    assert_eq!(
        hc.with_accent(Accent::Teal).color(ColorRole::FocusRing),
        hc.color(ColorRole::FocusRing)
    );
    assert_eq!(Accent::Blue.canvas(), hex(0x4c_8d_ff));
    for accent in Accent::ALL {
        assert_eq!(Accent::from_name(accent.name()), Some(accent));
    }
    assert_eq!(Accent::from_name("pink"), None);
}
