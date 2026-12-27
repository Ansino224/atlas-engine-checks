//! Golden images of a text field painted by the real paint pass and the software painter with
//! the test font: idle, focused with its caret, and focused with a selection.

use atlas_ui::paint::png::encode_rgba;
use atlas_ui::paint::{
    PaintFrame, PaintHooks, PaintState, SoftPainter, Surface, TextPlacement, UiPainter,
};
use atlas_ui::UiNode;
use atlas_ui_style::component::StyleValues;

use super::tests_support::{surface, Surface as Scene};
use super::{FieldSpec, TextFields};
use crate::{NodeText, TextBridge};
use atlas_ui::widgets::FieldKind;

/// The paint hooks of a host: a field's text from the field system, any other text (the
/// placeholder of an empty field) as a label.
struct Hooks<'a> {
    fields: &'a TextFields,
    bridge: &'a TextBridge,
}

impl PaintHooks for Hooks<'_> {
    fn glyph_run(
        &mut self,
        node: UiNode,
        text: &str,
        style: &StyleValues,
    ) -> Option<TextPlacement> {
        self.fields.glyph_run(node).or_else(|| {
            Some(TextPlacement {
                run: self.bridge.run_node(text, NodeText::of(style)),
                offset: [0.0, 0.0],
            })
        })
    }
}

/// Styles the scene, places the parts at input time `now_ms` and compares the top-left
/// 160 by 64 pixels with the golden image.
fn shot(s: &mut Scene, now_ms: u64, name: &str) {
    s.tree.style_pass();
    s.host
        .borrow_mut()
        .sync(&mut s.tree, &mut s.run.widgets, now_ms);
    // A second sync: the first one read the style of the text and moved the parts.
    s.host
        .borrow_mut()
        .sync(&mut s.tree, &mut s.run.widgets, now_ms);
    let h = s.host.borrow();
    let mut frame = PaintFrame::default();
    let mut hooks = Hooks {
        fields: &h.fields,
        bridge: &h.bridge,
    };
    s.tree
        .paint_pass(&mut PaintState::new(), &mut hooks, &mut frame);
    let (w, hgt) = (160, 64);
    let mut out = Surface::new(w, hgt, 1.0);
    let bounds = out.bounds();
    SoftPainter::new()
        .with_glyphs(Box::new(h.bridge.clone()))
        .paint(&frame.list, &mut out, &[bounds]);
    crate::tests::check(name, &encode_rgba(w, hgt, &out.data));
}

#[test]
fn a_field_matches_its_golden_images_idle_with_a_caret_and_with_a_selection() {
    let mut s = surface(FieldKind::Text, FieldSpec::default(), "Hello field", false);
    shot(&mut s, 0, "field_idle");
    let r = s.rect("f");
    s.run(&format!(
        "move {} {}; down left; up left",
        r.x + r.w - 2.0,
        r.y + r.h / 2.0
    ));
    s.run("key ctrl+Left");
    shot(&mut s, 0, "field_caret");
    s.run("key ctrl+shift+Left");
    shot(&mut s, 0, "field_selection");
}

#[test]
fn a_selected_number_matches_its_golden_image_in_every_theme() {
    use atlas_ui_style::Theme;
    // L-studio-101: the digits stay readable on the selection in each theme the Studio offers.
    let mut s = surface(FieldKind::Number, FieldSpec::default(), "12.5", false);
    let r = s.rect("f");
    s.run(&format!(
        "move {} {}; down left; up left; key ctrl+a",
        r.x + r.w - 2.0,
        r.y + r.h / 2.0
    ));
    for (theme, name) in [
        (Theme::dark(), "number_selected_dark"),
        (Theme::light(), "number_selected_light"),
        (Theme::high_contrast(), "number_selected_high_contrast"),
        (Theme::studio(), "number_selected_studio"),
    ] {
        s.tree.set_theme(theme);
        shot(&mut s, 0, name);
    }
}
