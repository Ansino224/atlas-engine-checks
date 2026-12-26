//! The mockup kit: every Studio value in one generated CSS file, the bundled faces by relative
//! path, and the committed copy equal to the generator's output.

use std::path::Path;

use crate::mockup_css::{mockup_css, FACES, KIT_PATH};
use crate::theme::{ColorRole, Theme};
use crate::tokens::{CanvasSize, Density, IconSize, Radius, Space, TypeStep};

fn kit_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(KIT_PATH)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

#[test]
fn mockup_css_names_every_colour_role_of_the_studio_theme() {
    let css = mockup_css();
    let theme = Theme::studio();
    for role in ColorRole::ALL {
        let want = format!("--{}:{};", role.name().replace('_', "-"), theme.color(role));
        assert!(css.contains(&want), "missing {want}");
    }
    // The Studio's own values, not the dark theme's.
    assert!(css.contains("--bg-app:#121419;"));
    assert!(css.contains("--accent:#4c8dff;"));
}

#[test]
fn mockup_css_type_steps_carry_the_studio_bump() {
    let css = mockup_css();
    let bump = Theme::studio().type_bump();
    for step in TypeStep::ALL {
        let size = step.size_bumped(Density::Compact, bump);
        let line = step.line_height_bumped(Density::Compact, bump);
        let name = step.name();
        assert!(
            css.contains(&format!("--type-{name}-size:{size}px;")),
            "{name} size"
        );
        assert!(
            css.contains(&format!("--type-{name}-line:{line}px;")),
            "{name} line"
        );
        assert!(css.contains(&format!(".type-{name}{{")), "{name} class");
    }
    // The values of visual language 5.6: body 14 / 20, caption 12 / 18, label 13 / 18.
    assert!(css.contains("--type-body-size:14px;--type-body-line:20px;"));
    assert!(css.contains("--type-caption-size:12px;--type-caption-line:18px;"));
    assert!(css.contains("--type-label-size:13px;--type-label-line:18px;"));
    assert!(css.contains("--type-title-size:16px;--type-title-line:24px;"));
}

#[test]
fn mockup_css_loads_the_bundled_faces() {
    let css = mockup_css();
    let dir = kit_dir();
    assert_eq!(
        FACES.len(),
        5,
        "Inter 400, 500, 600 and JetBrains Mono 400, 500"
    );
    for face in FACES {
        let rule = format!(
            "@font-face{{font-family:\"{}\";font-style:normal;font-weight:{};src:url(\"{}\") format(\"truetype\")}}",
            face.family, face.weight, face.url
        );
        assert!(css.contains(&rule), "missing {rule}");
        assert!(
            dir.join(face.url).is_file(),
            "{} does not reach a bundled font from {}",
            face.url,
            KIT_PATH
        );
    }
    assert!(css.contains("--font-ui:\"Inter\","));
    assert!(css.contains("--font-mono:\"JetBrains Mono\","));
}

#[test]
fn mockup_css_lists_every_canvas_size_token() {
    let css = mockup_css();
    for size in CanvasSize::ALL {
        let want = format!("--size-{}:{}px;", size.name(), size.px());
        assert!(css.contains(&want), "missing {want}");
    }
    for s in Space::ALL {
        assert!(css.contains(&format!("--space-{}:{}px;", s.name(), s.px())));
    }
    for r in Radius::ALL {
        assert!(css.contains(&format!("--radius-{}:", r.name())));
    }
    for i in IconSize::ALL {
        assert!(css.contains(&format!("--icon-{}:{}px;", i.name(), i.px())));
    }
    assert!(css.contains("--size-panel-gap:6px;"));
    assert!(css.contains("--size-header:44px;"));
}

#[test]
fn mockup_css_has_a_class_per_component() {
    let css = mockup_css();
    for c in crate::component::Component::ALL {
        let class = format!(".ui-{}{{", c.name().replace('_', "-"));
        assert!(css.contains(&class), "missing {class}");
    }
}

#[test]
fn mockup_css_writes_only_the_states_that_change_a_component() {
    let css = mockup_css();
    // The primary button changes under the pointer, with the Studio's hover accent.
    assert!(css.contains(".ui-button-primary.is-hover{color:#0b1220;background:#6a9fff;"));
    assert!(css.contains(".ui-dock-tab.is-selected{color:#e8eaee;background:#262a33;"));
    // A keycap looks the same under the pointer: no rule.
    assert!(!css.contains(".ui-keycap.is-hover{"));
    assert!(!css.contains(".is-rest{"));
}

#[test]
fn mockup_css_is_plain_ascii_and_deterministic() {
    let css = mockup_css();
    assert!(css.is_ascii());
    assert_eq!(css, mockup_css());
    assert!(css.ends_with('\n'));
}

#[test]
fn mockup_css_file_is_current() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(KIT_PATH);
    let committed = std::fs::read(&path).unwrap_or_default();
    assert!(!committed.is_empty(), "{KIT_PATH} is missing or empty");
    assert!(
        committed == mockup_css().into_bytes(),
        "{KIT_PATH} is stale: run 'cargo run -p atlas-ui-style --example mockup_css'"
    );
}
