//! The geometry queries a text field asks of the bridge: hit test, caret, selection and the
//! segmentation of the editing model, in the style of a node.

#![expect(
    clippy::float_cmp,
    reason = "the test font gives exact sizes: 6 px per glyph at 10 px, 11 px lines"
)]

use atlas_text::test_font::TestFontSpec;
use atlas_text::{Affinity, EditOp, FontSystem, Segmenter, TextEdit, TextStyle};

use crate::{NodeText, TextBridge};

fn bridge() -> TextBridge {
    let mut fonts = FontSystem::new();
    fonts
        .add_font_bytes(TestFontSpec::default().build(), "CC0-1.0")
        .unwrap();
    TextBridge::new(fonts, TextStyle::new(&["Atlas Test"], 10.0))
}

/// The default size (a size of 0 keeps the bridge's 10 px).
const PLAIN: NodeText = NodeText {
    size: 0,
    line_height: 0,
    weight: 400,
    mono: false,
    letter_spacing_milli: 0,
}; // fixed: the default text of the tests

#[test]
fn a_hit_test_gives_the_nearest_caret_position() {
    let b = bridge();
    let at = |x: f32| b.hit_index("abc", PLAIN, x, 5.0).index;
    assert_eq!(
        [-5.0, 0.0, 2.9, 3.1, 7.0, 11.0, 13.0, 17.0, 100.0].map(at),
        [0, 0, 0, 1, 1, 2, 2, 3, 3]
    );
    assert_eq!(b.hit_index("", PLAIN, 50.0, 5.0).index, 0);
}

#[test]
fn the_caret_and_the_selection_are_rectangles_of_the_layout() {
    let b = bridge();
    let c = b.caret_rect("abc", PLAIN, 2, Affinity::Downstream);
    assert_eq!((c.x, c.y, c.h), (12.0, 0.0, 11.0));
    assert!(c.w > 0.0);
    let r = b.selection_rects("abc", PLAIN, 1..3);
    assert_eq!(r.len(), 1);
    assert_eq!((r[0].x, r[0].w, r[0].h), (6.0, 12.0, 11.0));
    assert!(b.selection_rects("abc", PLAIN, 2..2).is_empty());
    // The empty text still has a caret one line high.
    let e = b.caret_rect("", PLAIN, 0, Affinity::Downstream);
    assert_eq!((e.x, e.h), (0.0, 11.0));
    // A larger node style lays out larger.
    let big = NodeText { size: 20, ..PLAIN };
    assert_eq!(b.caret_rect("abc", big, 1, Affinity::Downstream).x, 12.0);
    assert_eq!(b.hit_index("abc", big, 13.0, 5.0).index, 1);
}

#[test]
fn caret_positions_round_trip_through_the_hit_test() {
    let b = bridge();
    let text = "ab cd, ef";
    for i in 0..=text.len() {
        let c = b.caret_rect(text, PLAIN, i, Affinity::Downstream);
        let hit = b.hit_index(text, PLAIN, c.x, c.y + c.h / 2.0);
        assert_eq!(hit.index, i, "index {i}");
    }
}

#[test]
fn the_segmenter_of_a_node_drives_the_editing_model() {
    let b = bridge();
    let mut seg = b.segmenter(PLAIN);
    let s = seg.segments("one two");
    assert_eq!(s.boundaries().len(), 8);
    assert_eq!((s.next_word(0), s.word_at(5)), (4, (4, 7)));
    let mut e = TextEdit::new("one two", &mut seg);
    e.apply(&EditOp::DeleteWordBackward, &mut seg, 0);
    assert_eq!(e.text(), "one ");
}
