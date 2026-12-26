//! Roles and built-in themes.

use crate::color::{relative_luminance, Oklch, Rgba};
use crate::theme::{ColorRole, Theme, ThemeKind};

#[test]
fn role_names_are_unique_and_read_back() {
    let mut names: Vec<&str> = ColorRole::ALL.iter().map(|r| r.name()).collect();
    assert_eq!(names.len(), ColorRole::COUNT);
    for role in ColorRole::ALL {
        assert_eq!(ColorRole::from_name(role.name()), Some(role));
        assert!(role
            .name()
            .chars()
            .all(|c| c.is_ascii_lowercase() || c == '_'));
    }
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), ColorRole::COUNT);
    assert_eq!(ColorRole::from_name("Text"), None);
    assert_eq!(ColorRole::from_name(""), None);
    assert_eq!(ColorRole::COUNT, 33);
    for new in ["bg_band", "bg_keycap", "border_strong", "text_tertiary"] {
        assert!(ColorRole::from_name(new).is_some(), "{new}");
    }
}

#[test]
fn kinds_have_names_and_minimums() {
    for kind in ThemeKind::ALL {
        assert_eq!(ThemeKind::from_name(kind.name()), Some(kind));
    }
    assert_eq!(ThemeKind::from_name("sepia"), None);
    let dark = ThemeKind::Dark.minimums();
    assert_eq!((dark.text, dark.ui, dark.disabled), (4.5, 3.0, 3.0));
    // A divider only has to be findable (1.15:1); a soft edge (a button or keycap whose
    // label identifies it) has to be seen without looking for it (1.3:1).
    assert_eq!((dark.divider, dark.soft, dark.fill), (1.15, 1.3, 1.15));
    assert_eq!(ThemeKind::Light.minimums(), dark);
    let high = ThemeKind::HighContrast.minimums();
    assert_eq!((high.text, high.ui, high.disabled), (7.0, 4.5, 4.5));
    assert_eq!((high.divider, high.soft, high.fill), (3.0, 4.5, 1.3));
    assert_eq!(Theme::dark().kind, ThemeKind::Dark);
    assert_eq!(Theme::light().kind, ThemeKind::Light);
    assert_eq!(Theme::high_contrast().kind, ThemeKind::HighContrast);
}

#[test]
fn only_the_scrim_is_translucent() {
    for kind in ThemeKind::ALL {
        let theme = Theme::builtin(kind);
        for role in ColorRole::ALL {
            let a = theme.color(role).a;
            if role == ColorRole::Scrim {
                assert!((64..255).contains(&a), "{kind:?} scrim alpha {a}");
            } else {
                assert_eq!(a, 255, "{kind:?} {role:?}");
            }
        }
    }
    assert_eq!(Theme::dark().color(ColorRole::Scrim).a, 150);
    assert_eq!(Theme::light().color(ColorRole::Scrim).a, 110);
    assert_eq!(Theme::high_contrast().color(ColorRole::Scrim).a, 200);
}

#[test]
fn the_themes_have_the_right_polarity() {
    let y = |t: &Theme, r| relative_luminance(t.color(r));
    let dark = Theme::dark();
    assert!(y(&dark, ColorRole::Text) > 0.6 && y(&dark, ColorRole::BgApp) < 0.02);
    let light = Theme::light();
    assert!(y(&light, ColorRole::Text) < 0.06 && y(&light, ColorRole::BgPanel) > 0.8);
    let high = Theme::high_contrast();
    assert_eq!(high.color(ColorRole::BgApp), Rgba::rgb(0, 0, 0));
    assert_eq!(high.color(ColorRole::Text), Rgba::rgb(255, 255, 255));
    // Surfaces rise with elevation in the dark theme (lighter is closer), as the guide says.
    assert!(y(&dark, ColorRole::BgPanel) > y(&dark, ColorRole::BgApp));
    assert!(y(&dark, ColorRole::BgBand) > y(&dark, ColorRole::BgPanel));
    assert!(y(&dark, ColorRole::BgOverlay) > y(&dark, ColorRole::BgBand));
    assert!(y(&dark, ColorRole::BgRaised) > y(&dark, ColorRole::BgOverlay));
    assert!(y(&dark, ColorRole::BgSelected) > y(&dark, ColorRole::BgPressed));
    assert!(y(&dark, ColorRole::BgKeycap) > y(&dark, ColorRole::BgSelected));
    assert!(y(&dark, ColorRole::BorderStrong) > y(&dark, ColorRole::Border));
    assert!(y(&dark, ColorRole::BorderControl) > y(&dark, ColorRole::BorderStrong));
    assert!(y(&dark, ColorRole::BgHover) > y(&dark, ColorRole::BgOverlay));
    assert!(y(&dark, ColorRole::BgPressed) > y(&dark, ColorRole::BgHover));
    assert!(y(&dark, ColorRole::BgInput) < y(&dark, ColorRole::BgPanel));
    // Text steps fall from primary to tertiary on every theme.
    for kind in ThemeKind::ALL {
        let t = Theme::builtin(kind);
        let order = [
            ColorRole::Text,
            ColorRole::TextMuted,
            ColorRole::TextTertiary,
            ColorRole::TextDisabled,
        ];
        let bg = t.color(ColorRole::BgPanel);
        let ratios: Vec<f64> = order
            .iter()
            .map(|r| crate::color::contrast_ratio(t.color(*r), bg))
            .collect();
        assert!(
            ratios.windows(2).all(|w| w[0] > w[1]),
            "{kind:?} text steps must lose contrast in order: {ratios:?}"
        );
    }
}

#[test]
fn neutrals_stay_neutral_and_colour_is_kept_for_meaning() {
    // The look is quiet because every surface, border and text step is a near-grey with a slight
    // cool bias; colour only appears in the accent family and the status roles.
    let neutral = [
        ColorRole::BgApp,
        ColorRole::BgPanel,
        ColorRole::BgBand,
        ColorRole::BgRaised,
        ColorRole::BgInput,
        ColorRole::BgOverlay,
        ColorRole::BgHover,
        ColorRole::BgPressed,
        ColorRole::BgKeycap,
        ColorRole::Border,
        ColorRole::BorderStrong,
        ColorRole::BorderControl,
        ColorRole::Text,
        ColorRole::TextMuted,
        ColorRole::TextTertiary,
        ColorRole::TextDisabled,
    ];
    for kind in [ThemeKind::Dark, ThemeKind::Light] {
        let t = Theme::builtin(kind);
        for role in neutral.into_iter().chain([ColorRole::BgSelected]) {
            let chroma = Oklch::from_rgba(t.color(role)).c;
            assert!(chroma <= 0.02, "{kind:?} {role:?} chroma {chroma:.3}");
        }
    }
    // Exactly one accent hue: the accent, its states, the focus ring and the override marker
    // share it (within a few degrees) in the dark and light themes.
    for kind in [ThemeKind::Dark, ThemeKind::Light] {
        let t = Theme::builtin(kind);
        let hue = |r| Oklch::from_rgba(t.color(r)).h;
        for r in [
            ColorRole::AccentHover,
            ColorRole::AccentPressed,
            ColorRole::FocusRing,
            ColorRole::OverrideMarker,
        ] {
            assert!(
                (hue(r) - hue(ColorRole::Accent)).abs() < 8.0,
                "{kind:?} {r:?}"
            );
        }
    }
}

#[test]
fn the_themes_are_distinct_and_stable() {
    assert_ne!(Theme::dark(), Theme::light());
    assert_ne!(Theme::dark(), Theme::high_contrast());
    assert_eq!(Theme::dark(), Theme::builtin(ThemeKind::Dark));
    // Golden values: the built-in palettes only change on purpose.
    let golden = |t: &Theme, r: ColorRole| t.color(r).to_string();
    let (dark, light) = (Theme::dark(), Theme::light());
    assert_eq!(golden(&dark, ColorRole::BgApp), "#141518");
    assert_eq!(golden(&dark, ColorRole::BgPanel), "#1a1c1f");
    assert_eq!(golden(&dark, ColorRole::BgBand), "#202225");
    assert_eq!(golden(&dark, ColorRole::BgRaised), "#242528");
    assert_eq!(golden(&dark, ColorRole::BgOverlay), "#212326");
    assert_eq!(golden(&dark, ColorRole::BgHover), "#292a2d");
    assert_eq!(golden(&dark, ColorRole::BgSelected), "#2f3033");
    assert_eq!(golden(&dark, ColorRole::BgKeycap), "#333437");
    assert_eq!(golden(&dark, ColorRole::Border), "#313336");
    assert_eq!(golden(&dark, ColorRole::BorderStrong), "#4b4d50");
    assert_eq!(golden(&dark, ColorRole::Text), "#edeef1");
    assert_eq!(golden(&dark, ColorRole::TextMuted), "#b4b6ba");
    assert_eq!(golden(&dark, ColorRole::TextTertiary), "#96989c");
    assert_eq!(golden(&dark, ColorRole::Accent), "#5eb6e6");
    assert_eq!(golden(&light, ColorRole::Text), "#181b1f");
    assert_eq!(golden(&light, ColorRole::BgPanel), "#f9fafb");
    assert_eq!(golden(&light, ColorRole::TextTertiary), "#5b5e63");
    assert_eq!(golden(&light, ColorRole::Accent), "#006a9d");
    assert_eq!(
        Theme::high_contrast()
            .color(ColorRole::FocusRing)
            .to_string(),
        "#ffefb2"
    );
}

#[test]
fn with_replaces_one_role_only() {
    let base = Theme::dark();
    let red = Rgba::rgb(255, 0, 0);
    let changed = base.with(ColorRole::Accent, red);
    assert_eq!(changed.color(ColorRole::Accent), red);
    for role in ColorRole::ALL {
        if role != ColorRole::Accent {
            assert_eq!(changed.color(role), base.color(role));
        }
    }
    assert_eq!(changed.kind, ThemeKind::Dark);
}
