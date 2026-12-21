//! The bundled faces of the Studio: Inter for the interface and `JetBrains Mono` for numbers, ids
//! and code (L-studio-01), loaded from the crate with their licences, never from the machine.

use atlas_text::{ParleyEngine, TextLayoutEngine, TextStyle};
use atlas_ui_text::NodeText;

use crate::fonts::{
    bundled_fonts, licence_notices, FONT_LICENCE, INTER_LICENCE_TEXT, MONO_FAMILY,
    MONO_LICENCE_TEXT, UI_FAMILY,
};
use crate::session::{studio_text, TEXT_SIZE_PX};

/// The family and weight of every face a line of `text` is drawn with. The family is the one
/// the shaper matched: `atlas-text` names a static face by its legacy family (name id 1,
/// "Inter Medium"), the shaper by its typographic family (name id 16, "Inter").
fn faces_of(text: &str, families: &[&str], weight: u16) -> Vec<(String, u16)> {
    let mut fonts = bundled_fonts().unwrap();
    let mut style = TextStyle::new(families, TEXT_SIZE_PX);
    style.weight = weight;
    let layout = ParleyEngine::new()
        .layout(&mut fonts, text, &style, None)
        .unwrap();
    let mut out: Vec<(String, u16)> = layout
        .runs()
        .iter()
        .map(|r| {
            let info = fonts.face(r.font).unwrap().info();
            let family = families
                .iter()
                .find(|f| info.family == **f || info.family.starts_with(&format!("{f} ")))
                .map_or_else(|| info.family.clone(), |f| (*f).to_owned());
            (family, info.weight)
        })
        .collect();
    out.dedup();
    out
}

#[test]
fn studio_uses_the_bundled_faces() {
    // The interface face at each weight the type scale uses.
    for weight in [400, 500, 600] {
        assert_eq!(
            faces_of("Sky Zenith", &[UI_FAMILY], weight),
            [(UI_FAMILY.to_owned(), weight)],
            "weight {weight}"
        );
    }
    // The monospace face for numbers and ids, regular and medium (keycaps, badges).
    for weight in [400, 500] {
        assert_eq!(
            faces_of("ent_environment1 0.50", &[MONO_FAMILY], weight),
            [(MONO_FAMILY.to_owned(), weight)],
            "weight {weight}"
        );
    }
    // Every face is under the SIL Open Font License, and nothing comes from the machine.
    let fonts = bundled_fonts().unwrap();
    assert!(!fonts.has_system_fonts());
    let manifest = fonts.manifest();
    assert_eq!(manifest.entries.len(), 5);
    assert!(manifest.entries.iter().all(|e| e.licence == FONT_LICENCE));
    // The Studio's text system: Inter at 14 px, JetBrains Mono for a monospace node.
    let text = studio_text().unwrap();
    assert_eq!(text.style().families, [UI_FAMILY]);
    assert!((text.style().size_px - 14.0).abs() < 1e-6);
    let label = NodeText {
        size: 13,
        line_height: 18,
        weight: 400,
        mono: false,
        letter_spacing_milli: 0,
    };
    assert_eq!(text.node_style(label).families[0], UI_FAMILY);
    assert!((text.node_style(label).size_px - 13.0).abs() < 1e-6);
    let mono = NodeText {
        mono: true,
        ..label
    };
    assert_eq!(text.node_style(mono).families[0], MONO_FAMILY);
}

#[test]
fn the_licence_of_each_family_ships_with_it() {
    assert!(INTER_LICENCE_TEXT.contains("SIL Open Font License, Version 1.1"));
    assert!(INTER_LICENCE_TEXT.contains("The Inter Project Authors"));
    assert!(MONO_LICENCE_TEXT.contains("SIL Open Font License, Version 1.1"));
    assert!(MONO_LICENCE_TEXT.contains("The JetBrains Mono Project Authors"));
    let notices = licence_notices();
    assert_eq!(notices.len(), 2);
    let names: Vec<&str> = notices.iter().map(|n| n.0).collect();
    assert_eq!(names, ["Inter-OFL.txt", "JetBrainsMono-OFL.txt"]);
    assert!(notices
        .iter()
        .all(|n| n.1.contains("SIL OPEN FONT LICENSE")));
}
