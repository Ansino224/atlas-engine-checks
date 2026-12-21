//! Fuzz-lite: damaged theme documents never panic, and whatever still loads is sound.

use atlas_core::fuzz::mutations;

use crate::serial::{theme_from_text, theme_to_text, NamedTheme};
use crate::theme::{ColorRole, Theme, ThemeKind};

fn sample(kind: ThemeKind) -> String {
    theme_to_text(&NamedTheme {
        name: "Sample".to_string(),
        theme: Theme::builtin(kind),
    })
    .unwrap()
}

#[test]
fn damaged_theme_documents_never_panic_and_survivors_are_canonical() {
    let mut loaded = 0_u32;
    let mut refused = 0_u32;
    for kind in ThemeKind::ALL {
        let valid = sample(kind);
        for bytes in mutations(valid.as_bytes(), 20_000) {
            let Ok(text) = String::from_utf8(bytes) else {
                continue;
            };
            match theme_from_text("fuzz.theme.atl", &text) {
                Ok(named) => {
                    loaded += 1;
                    // A document that loads writes back and loads to the same theme.
                    let again = theme_to_text(&named).unwrap();
                    assert_eq!(theme_from_text("fuzz.theme.atl", &again).unwrap(), named);
                    for role in ColorRole::ALL {
                        if role != ColorRole::Scrim {
                            assert_eq!(named.theme.color(role).a, 255);
                        }
                    }
                }
                Err(_) => refused += 1,
            }
        }
    }
    assert!(loaded > 100, "only {loaded} damaged documents still load");
    assert!(
        refused > 1_000,
        "only {refused} damaged documents were refused"
    );
}

#[test]
fn deep_and_huge_inputs_are_refused_not_followed() {
    let deep = format!(
        "//! atlas theme 1\n{}{}\n",
        "[".repeat(10_000),
        "]".repeat(10_000)
    );
    assert!(theme_from_text("deep", &deep).is_err());
    let huge = format!(
        "//! atlas theme 1\n{{ name: \"{}\", base: \"dark\" }}\n",
        "x".repeat(200_000)
    );
    assert!(theme_from_text("huge", &huge).is_err());
    let many: String = (0..5_000)
        .map(|i| i.to_string())
        .fold(String::new(), |mut acc, i| {
            acc.push('k');
            acc.push_str(&i);
            acc.push_str(": 1,");
            acc
        });
    let wide =
        format!("//! atlas theme 1\n{{ name: \"x\", base: \"dark\", colors: {{ {many} }} }}\n");
    assert!(theme_from_text("wide", &wide).is_err());
}
