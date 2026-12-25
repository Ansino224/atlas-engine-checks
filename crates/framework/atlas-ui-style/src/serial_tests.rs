//! Theme documents: round trip, strict validation, partial themes.

use proptest::prelude::*;

use crate::color::Rgba;
use atlas_core::{AtlasError, ErrorInfo};

use crate::errors::{
    BAD_NAME, INVALID_COLOUR, MISSING_FIELD, NOT_A_STRUCT, REGISTRY, UNKNOWN_BASE, UNKNOWN_FIELD,
    UNKNOWN_TOKEN, UNSUPPORTED_VERSION, WRONG_DOCUMENT_TYPE, WRONG_FIELD_TYPE,
};
use crate::serial::{theme_from_text, theme_to_text, NamedTheme, MAX_NAME};
use crate::theme::{ColorRole, Theme, ThemeKind};

fn named(kind: ThemeKind) -> NamedTheme {
    NamedTheme {
        name: format!("Test {}", kind.name()),
        theme: Theme::builtin(kind),
    }
}

fn read(text: &str) -> Result<NamedTheme, AtlasError> {
    theme_from_text("test.theme.atl", text)
}

fn is(error: &AtlasError, info: ErrorInfo) -> bool {
    error.code() == info.code
}

/// Passed through unchanged from the document reader or writer.
fn is_format(error: &AtlasError) -> bool {
    error.code().domain() == "FORMAT"
}

#[test]
fn builtin_themes_round_trip_exactly() {
    for kind in ThemeKind::ALL {
        let original = named(kind);
        let text = theme_to_text(&original).unwrap();
        assert_eq!(read(&text).unwrap(), original);
        assert_eq!(
            theme_to_text(&read(&text).unwrap()).unwrap(),
            text,
            "canonical"
        );
    }
}

#[test]
fn the_text_has_the_documented_shape() {
    let text = theme_to_text(&named(ThemeKind::Dark)).unwrap();
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some("//! atlas theme 1"));
    assert_eq!(lines.next(), Some("{"));
    assert_eq!(lines.next(), Some("  name: \"Test dark\","));
    assert_eq!(lines.next(), Some("  base: \"dark\","));
    assert_eq!(lines.next(), Some("  colors: {"));
    assert_eq!(lines.next(), Some("    bg_app: \"#141518\","));
    assert!(text.contains("    scrim: \"#00000096\",\n"));
    assert_eq!(text.matches("\": \"#").count(), 0);
    assert_eq!(
        text.lines()
            .filter(|l| l.starts_with("    ") && l.contains(": \"#"))
            .count(),
        ColorRole::COUNT
    );
}

#[test]
fn a_partial_theme_inherits_from_its_base() {
    let text = "//! atlas theme 1\n{ name: \"Amber\", base: \"light\", colors: { accent: \"#B26A00\" } }\n";
    let theme = read(text).unwrap();
    assert_eq!(theme.name, "Amber");
    assert_eq!(theme.theme.kind, ThemeKind::Light);
    assert_eq!(
        theme.theme.color(ColorRole::Accent),
        Rgba::rgb(0xb2, 0x6a, 0x00)
    );
    assert_eq!(
        theme.theme.color(ColorRole::Text),
        Theme::light().color(ColorRole::Text)
    );
    let bare = read("//! atlas theme 1\n{ name: \"Plain\", base: \"high-contrast\" }\n").unwrap();
    assert_eq!(bare.theme, Theme::high_contrast());
}

#[test]
fn the_scrim_may_be_translucent_and_nothing_else() {
    let ok = read(
        "//! atlas theme 1\n{ name: \"S\", base: \"dark\", colors: { scrim: \"#00000040\" } }\n",
    )
    .unwrap();
    assert_eq!(ok.theme.color(ColorRole::Scrim).a, 0x40);
    let bad = read(
        "//! atlas theme 1\n{ name: \"S\", base: \"dark\", colors: { bg_app: \"#00000040\" } }\n",
    );
    let bad = bad.unwrap_err();
    assert!(is(&bad, INVALID_COLOUR), "{bad}");
    assert!(bad.to_string().contains("`bg_app`"), "{bad}");
}

#[test]
fn an_unknown_colour_token_is_refused_by_name() {
    let err = read(
        "//! atlas theme 1\n{ name: \"X\", base: \"dark\", colors: { accnt: \"#ffffff\" } }\n",
    )
    .unwrap_err();
    assert!(is(&err, UNKNOWN_TOKEN), "{err}");
    assert!(err.to_string().contains("accnt"));
}

#[test]
fn invalid_colours_are_refused() {
    for bad in [
        "red",
        "#fff",
        "#12345g",
        "",
        "ffffff",
        "#ffffff0",
        "#ffffffffff",
        "rgb(1,2,3)",
    ] {
        let text = format!("//! atlas theme 1\n{{ name: \"X\", base: \"dark\", colors: {{ accent: \"{bad}\" }} }}\n");
        let err = read(&text).unwrap_err();
        assert!(is(&err, INVALID_COLOUR), "{bad:?} -> {err}");
        assert!(
            err.to_string()
                .contains(&format!("`{}` for `accent`", bad.escape_debug())),
            "{bad:?} -> {err}"
        );
    }
    let number =
        read("//! atlas theme 1\n{ name: \"X\", base: \"dark\", colors: { accent: 16777215 } }\n")
            .unwrap_err();
    assert!(is(&number, INVALID_COLOUR), "{number}");
}

#[test]
fn structure_errors_are_specific() {
    let h = "//! atlas theme 1\n";
    let e = |body: &str| read(&format!("{h}{body}\n")).unwrap_err();
    let missing_name = e("{ base: \"dark\" }");
    assert!(is(&missing_name, MISSING_FIELD) && missing_name.to_string().contains("`name`"));
    let missing_base = e("{ name: \"x\" }");
    assert!(is(&missing_base, MISSING_FIELD) && missing_base.to_string().contains("`base`"));
    let sepia = e("{ name: \"x\", base: \"sepia\" }");
    assert!(is(&sepia, UNKNOWN_BASE) && sepia.to_string().contains("`sepia`"));
    let extra = e("{ name: \"x\", base: \"dark\", extra: 1 }");
    assert!(is(&extra, UNKNOWN_FIELD) && extra.to_string().contains("`extra`"));
    for (body, field) in [
        ("{ name: 5, base: \"dark\" }", "name"),
        ("{ name: \"x\", base: true }", "base"),
        ("{ name: \"x\", base: \"dark\", colors: [] }", "colors"),
    ] {
        let wrong = e(body);
        assert!(is(&wrong, WRONG_FIELD_TYPE), "{wrong}");
        assert!(wrong.to_string().contains(&format!("`{field}`")), "{wrong}");
    }
    assert!(is(&e("[1, 2]"), NOT_A_STRUCT));
    assert!(is(&e("{ name: \"\", base: \"dark\" }"), BAD_NAME));
    let control = e("{ name: \"a\\u{7}b\", base: \"dark\" }");
    assert!(is_format(&control) || is(&control, BAD_NAME), "{control}");
}

#[test]
fn wrong_document_kinds_and_versions_are_refused() {
    let wrong = read("//! atlas scene 1\n{ name: \"x\", base: \"dark\" }\n").unwrap_err();
    assert!(is(&wrong, WRONG_DOCUMENT_TYPE));
    assert!(wrong.to_string().contains("`scene`"), "{wrong}");
    let v2 = read("//! atlas theme 2\n{ name: \"x\", base: \"dark\" }\n").unwrap_err();
    assert!(is(&v2, UNSUPPORTED_VERSION));
    assert!(v2.to_string().contains("version 2 ") && v2.to_string().contains("expected 1"));
    // Version 0 never reaches the theme reader: the document header refuses it.
    let v0 = read("//! atlas theme 0\n{ name: \"x\", base: \"dark\" }\n").unwrap_err();
    assert!(is_format(&v0), "{v0}");
    let syntax = read("not a document").unwrap_err();
    assert!(is_format(&syntax), "{syntax}");
    assert!(!is_format(&v2));
}

#[test]
fn duplicate_tokens_and_fields_are_refused() {
    let dup_token = "//! atlas theme 1\n{ name: \"x\", base: \"dark\", colors: { accent: \"#ffffff\", accent: \"#000000\" } }\n";
    assert!(is_format(&read(dup_token).unwrap_err()));
    let dup_field = "//! atlas theme 1\n{ name: \"x\", name: \"y\", base: \"dark\" }\n";
    assert!(is_format(&read(dup_field).unwrap_err()));
}

#[test]
fn names_are_bounded() {
    let theme = Theme::dark();
    let at_limit = NamedTheme {
        name: "n".repeat(MAX_NAME),
        theme,
    };
    assert_eq!(read(&theme_to_text(&at_limit).unwrap()).unwrap(), at_limit);
    let too_long = NamedTheme {
        name: "n".repeat(MAX_NAME + 1),
        theme,
    };
    assert!(is(&theme_to_text(&too_long).unwrap_err(), BAD_NAME));
    let control = NamedTheme {
        name: "a\nb".to_string(),
        theme,
    };
    assert!(is(&theme_to_text(&control).unwrap_err(), BAD_NAME));
    let empty = NamedTheme {
        name: String::new(),
        theme,
    };
    assert!(is(&theme_to_text(&empty).unwrap_err(), BAD_NAME));
    let wide = NamedTheme {
        name: "é".repeat(MAX_NAME), // lang-ignore
        theme,
    }; // lang-ignore
    assert!(
        theme_to_text(&wide).is_ok(),
        "the limit counts characters, not bytes"
    );
    let reading = format!(
        "//! atlas theme 1\n{{ name: \"{}\", base: \"dark\" }}\n",
        "n".repeat(MAX_NAME + 1)
    );
    assert!(is(&read(&reading).unwrap_err(), BAD_NAME));
}

/// One input per code of the registry (the format error is passed through, so it has none).
fn one_error_per_code() -> Vec<(ErrorInfo, AtlasError, &'static str)> {
    let h = "//! atlas theme 1\n";
    let body = |body: &str| read(&format!("{h}{body}\n")).unwrap_err();
    let dark = Theme::dark();
    vec![
        (
            WRONG_DOCUMENT_TYPE,
            read("//! atlas scene 1\n{ name: \"x\", base: \"dark\" }\n").unwrap_err(),
            "scene",
        ),
        (
            UNSUPPORTED_VERSION,
            read("//! atlas theme 7\n{ name: \"x\", base: \"dark\" }\n").unwrap_err(),
            "version 7",
        ),
        (NOT_A_STRUCT, body("[1]"), "struct"),
        (
            UNKNOWN_FIELD,
            body("{ name: \"x\", base: \"dark\", sepia: 1 }"),
            "sepia",
        ),
        (MISSING_FIELD, body("{ name: \"x\" }"), "base"),
        (WRONG_FIELD_TYPE, body("{ name: \"x\", base: 3 }"), "base"),
        (
            UNKNOWN_BASE,
            body("{ name: \"x\", base: \"sepia\" }"),
            "sepia",
        ),
        (
            BAD_NAME,
            theme_to_text(&NamedTheme {
                name: "bad\tname".to_string(),
                theme: dark,
            })
            .unwrap_err(),
            "bad\\tname",
        ),
        (
            UNKNOWN_TOKEN,
            body("{ name: \"x\", base: \"dark\", colors: { accnt: \"#ffffff\" } }"),
            "accnt",
        ),
        (
            INVALID_COLOUR,
            body("{ name: \"x\", base: \"dark\", colors: { accent: \"blue\" } }"),
            "blue",
        ),
    ]
}

#[test]
fn every_code_of_the_registry_is_produced_by_some_input() {
    let produced = one_error_per_code();
    for info in REGISTRY {
        assert!(
            produced
                .iter()
                .any(|(expected, error, _)| expected.code == info.code && is(error, *info)),
            "{} is never produced",
            info.code
        );
    }
    assert_eq!(produced.len(), REGISTRY.len());
}

#[test]
fn messages_name_the_offending_value() {
    for (info, error, value) in one_error_per_code() {
        let text = error.to_string();
        assert!(text.contains(value), "{} -> {text}", info.code);
        assert!(text.len() > 10, "{text}");
    }
    let bad = NamedTheme {
        name: "n".repeat(MAX_NAME + 1),
        theme: Theme::dark(),
    };
    let text = theme_to_text(&bad).unwrap_err().to_string();
    assert!(
        text.contains(&format!("1 to {MAX_NAME} characters")),
        "{text}"
    );
}

fn arb_theme() -> impl Strategy<Value = NamedTheme> {
    let kind = prop::sample::select(ThemeKind::ALL.to_vec());
    let colors = prop::collection::vec((any::<u8>(), any::<u8>(), any::<u8>()), ColorRole::COUNT);
    (kind, colors, any::<u8>(), "[A-Za-z0-9 _.-]{1,40}").prop_map(
        |(kind, colors, scrim_alpha, name)| {
            let mut theme = Theme::builtin(kind);
            for (role, (r, g, b)) in ColorRole::ALL.iter().zip(colors) {
                let a = if *role == ColorRole::Scrim {
                    scrim_alpha
                } else {
                    255
                };
                theme = theme.with(*role, Rgba { r, g, b, a });
            }
            NamedTheme { name, theme }
        },
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn any_theme_round_trips_and_its_text_is_canonical(original in arb_theme()) {
        let text = theme_to_text(&original).unwrap();
        let back = read(&text).unwrap();
        prop_assert_eq!(&back, &original);
        prop_assert_eq!(theme_to_text(&back).unwrap(), text);
    }

    #[test]
    fn arbitrary_text_never_panics(text in "\\PC{0,200}") {
        let _ = read(&text);
    }
}

#[test]
fn limits_of_the_reader_are_the_small_theme_ones() {
    // With the library defaults a 300-character name would reach the name check; with the
    // theme limits the document itself is refused first.
    let text = theme_to_text(&named(ThemeKind::Dark)).unwrap();
    let long = text.replace("Test dark", &"a".repeat(300));
    assert_ne!(long, text);
    assert!(is_format(&read(&long).unwrap_err()));
}

#[test]
fn a_theme_document_from_before_the_visual_language_still_reads() {
    // A document written with the 28 original roles only: the four roles added with the visual
    // language (bg_band, bg_keycap, border_strong, text_tertiary) come from the base theme.
    let text = "//! atlas theme 1
{ name: \"Old\", base: \"dark\", colors: { bg_app: \"#101418\", bg_panel: \"#14181c\", accent: \"#e8a33d\" } }
";
    let theme = read(text).unwrap();
    assert_eq!(
        theme.theme.color(ColorRole::BgApp),
        Rgba::rgb(0x10, 0x14, 0x18)
    );
    for role in [
        ColorRole::BgBand,
        ColorRole::BgKeycap,
        ColorRole::BorderStrong,
        ColorRole::TextTertiary,
    ] {
        assert_eq!(
            theme.theme.color(role),
            Theme::dark().color(role),
            "{role:?}"
        );
    }
    // And saving it writes every role, new ones included, in a form that reads back equal.
    let saved = theme_to_text(&theme).unwrap();
    assert!(saved.contains("    text_tertiary: \"#"));
    assert!(saved.contains("    border_strong: \"#"));
    assert_eq!(read(&saved).unwrap(), theme);
}
