//! The default font and the text size (GUI1-1): a document with no font draws with the bundled
//! Noto Sans, a theme's font file still wins, and a text size on the theme or on an element
//! sets the size of its letters.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::sync::Arc;

use atlas_ecs::World;
use atlas_reflect::TypeRegistry;
use atlas_text::test_font::TestFontSpec;
use atlas_ui::layout::PhysRect;
use atlas_ui_runtime::{
    default_text, parse_document, text_for, GameUiView, UiModel, UiSources, UiState,
};

/// The state of the one document `text`, shown.
fn state(text: &str) -> UiState {
    let doc = parse_document("ui/sizes.atl", text).unwrap();
    let sources = UiSources::new(Arc::new(TypeRegistry::new()));
    UiModel::load(
        vec![("ui/sizes.atl".to_owned(), doc)],
        &sources,
        &World::new(),
    )
    .unwrap()
    .state()
}

/// A screen of three labels and a button; `theme` is the text of its theme struct.
fn sizes(theme: &str) -> String {
    format!(
        "//! atlas ui 1\n{{ name: \"sizes\", reference: [320, 180], theme: {{ {theme} }},\n\
         elements: [\n\
         {{ kind: \"label\", key: \"themed\", text: \"Hola\", anchor: {{ left: 0, top: 0 }} }},\n\
         {{ kind: \"label\", key: \"own\", text: \"Hola\", size: 32, anchor: {{ left: 0, top: 60 }} }},\n\
         {{ kind: \"button\", key: \"go\", text: \"Hola\", size: 8, anchor: {{ left: 0, top: 130 }} }} ] }}\n"
    )
}

/// The rectangles of the three elements, drawn at the reference size with the default font.
fn rects(theme: &str) -> [PhysRect; 3] {
    let mut view = GameUiView::new(default_text().unwrap());
    let out = view.frame(&state(&sizes(theme)), (320, 180), &[]);
    assert_eq!(out.error, None);
    ["themed", "own", "go"].map(|k| view.rect("sizes", &[k]).unwrap())
}

#[test]
fn text_size_per_element_overrides_theme() {
    let [plain, plain_own, plain_go] = rects("base: \"dark\"");
    let [themed, own, go] = rects("size: 20");
    // The theme's size makes the label without a size of its own larger.
    assert!(
        themed.h > plain.h && themed.w > plain.w,
        "{themed:?} {plain:?}"
    );
    // The element's own size wins over the theme's, both ways.
    assert_eq!((own.w, own.h), (plain_own.w, plain_own.h));
    assert!(own.h > themed.h && own.w > themed.w);
    assert_eq!(go.w, plain_go.w);
    // A size is 1 to 255 and only text takes it.
    let bad = |text: &str| {
        parse_document("ui/bad.atl", text)
            .err()
            .map(|e| e.code().to_string())
    };
    let invalid = Some("ATL-UIR-0001".to_owned());
    assert_eq!(bad(&sizes("size: 0")), invalid);
    assert_eq!(bad(&sizes("size: 256")), invalid);
    assert_eq!(bad(&sizes("size: \"big\"")), invalid);
    let panel = "//! atlas ui 1\n{ name: \"p\", reference: [10, 10], elements: [\n\
                 { kind: \"panel\", key: \"a\", size: 12 } ] }\n";
    assert_eq!(bad(panel), invalid);
    let doc = parse_document("ui/sizes.atl", &sizes("size: 20")).unwrap();
    assert_eq!(doc.theme.size, Some(20));
    assert_eq!(doc.element(&["own"]).unwrap().size, Some(32));
    assert_eq!(doc.element(&["themed"]).unwrap().size, None);
}

#[test]
fn theme_font_file_still_wins() {
    let project = text_for(Some(TestFontSpec::default().build())).unwrap();
    assert_eq!(project.style().families, ["Atlas Test"]);
    let default = text_for(None).unwrap();
    assert_eq!(default.style().families, ["Noto Sans"]);
    assert_eq!(default_text().unwrap().style().families, ["Noto Sans"]);
    // The two draw different pictures of the same screen.
    let draw = |text| {
        let mut view = GameUiView::new(text);
        view.frame(&state(&sizes("size: 20")), (320, 180), &[]);
        view.surface().data.clone()
    };
    assert_ne!(
        draw(text_for(Some(TestFontSpec::default().build())).unwrap()),
        draw(text_for(None).unwrap())
    );
}
