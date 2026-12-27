//! Grapheme and word boundaries and the visual order, read from layouts of the test font.

use super::test_support::{Sys, E_ACUTE, FAMILY, HEBREW};
use super::{Caret, Segmenter, Segments};
use crate::engine::ParleyEngine;
use crate::layout::Affinity;
use crate::system::FontSystem;
use crate::test_support::style;
use crate::LayoutSegmenter;

fn seg(text: &str) -> Segments {
    Sys::new().seg().segments(text)
}

#[test]
fn ascii_has_a_boundary_at_every_byte() {
    let s = seg("abc");
    assert_eq!(s.boundaries(), &[0, 1, 2, 3]);
    assert_eq!((s.len(), s.count(), s.is_rtl()), (3, 3, false));
    assert_eq!((s.next(0), s.next(2), s.next(3)), (1, 3, 3));
    assert_eq!((s.prev(3), s.prev(1), s.prev(0)), (2, 0, 0));
    assert_eq!(seg("").boundaries(), &[0]);
    assert_eq!(seg("").count(), 0);
}

#[test]
fn a_combining_mark_and_a_joined_emoji_are_one_cluster_each() {
    let s = seg(&format!("a{E_ACUTE}b"));
    assert_eq!(s.boundaries(), &[0, 1, 4, 5]);
    let s = seg(&format!("a{FAMILY}b"));
    assert_eq!(s.boundaries(), &[0, 1, 19, 20]);
    assert_eq!((s.next(1), s.prev(19)), (19, 1));
    // Two regional indicators are one flag.
    let s = seg("\u{1F1EA}\u{1F1F8}x");
    assert_eq!(s.boundaries(), &[0, 8, 9]);
}

#[test]
fn any_byte_index_snaps_down_to_a_grapheme_boundary() {
    let text = format!("a{FAMILY}b");
    let s = seg(&text);
    for i in 0..40 {
        let want = match i {
            0 => 0,
            1..=18 => 1,
            19 => 19,
            _ => 20,
        };
        assert_eq!(s.snap(i), want, "index {i}");
        assert!(s.is_boundary(s.snap(i)));
    }
    assert_eq!(s.snap(usize::MAX), 20);
    assert_eq!(
        (s.ordinal(0), s.ordinal(1), s.ordinal(5), s.ordinal(19)),
        (0, 1, 1, 2)
    );
    // Inside a two-byte character of a plain word.
    let s = seg("n\u{f1}o");
    assert_eq!((s.snap(2), s.next(1), s.prev(3)), (1, 3, 1));
}

#[test]
fn words_are_the_segments_of_the_text_and_spaces_do_not_start_one() {
    let s = seg("one two, three");
    assert_eq!(
        [0, 4, 7, 9].map(|i| s.next_word(i)),
        [4, 7, 9, 14],
        "forward to the next start"
    );
    assert_eq!([14, 9, 7, 4].map(|i| s.prev_word(i)), [9, 7, 4, 0]);
    assert_eq!((s.next_word(5), s.prev_word(5)), (7, 4));
    assert_eq!((s.next_word(14), s.prev_word(0)), (14, 0));
    assert_eq!(s.word_at(5), (4, 7));
    assert_eq!(s.word_at(4), (4, 7));
    assert_eq!(s.word_at(3), (3, 4), "the space between two words");
    assert_eq!(s.word_at(7), (7, 8), "a comma is its own segment");
    assert_eq!(s.word_at(14), (9, 14), "the end belongs to the last word");
    assert_eq!(seg("").word_at(0), (0, 0));
    // A text that starts with a space: the first word starts after it.
    assert_eq!(seg(" ab").next_word(0), 1);
}

#[test]
fn a_visual_step_in_left_to_right_text_is_the_next_cluster() {
    let s = seg(&format!("a{E_ACUTE}b"));
    let mut c = Caret::at(0);
    let mut seen = vec![c.index];
    for _ in 0..5 {
        c = s.visual_step(c, true);
        seen.push(c.index);
    }
    assert_eq!(seen, vec![0, 1, 4, 5, 5, 5]);
    assert_eq!(c.affinity, Affinity::Downstream);
    assert_eq!(s.visual_step(Caret::at(0), false), Caret::at(0));
    assert_eq!(s.visual_step(Caret::at(4), false).index, 1);
    // An index inside a cluster is snapped first.
    assert_eq!(s.visual_step(Caret::at(2), true).index, 4);
}

#[test]
fn a_visual_step_in_mixed_text_always_moves_the_caret_the_way_of_the_arrow() {
    for text in [
        format!("ab {HEBREW} cd"),
        format!("{HEBREW} ab {HEBREW}"),
        HEBREW.to_owned(),
        format!("a{HEBREW}"),
        format!("{HEBREW}1 2a"),
    ] {
        let mut sys = Sys::new();
        let layout = sys.layout(&text);
        let s = Segments::from_layout(&layout);
        let x = |c: Caret| layout.caret_rect(c.index, c.affinity).x;
        // Go to the far left, then walk right over every cluster.
        let mut c = Caret::at(0);
        for _ in 0..=s.count() {
            c = s.visual_step(c, false);
        }
        let mut steps = 0;
        loop {
            let next = s.visual_step(c, true);
            if next == c {
                break;
            }
            assert!(x(next) > x(c), "{text:?}: {c:?} -> {next:?}");
            assert!(s.is_boundary(next.index));
            c = next;
            steps += 1;
        }
        assert_eq!(steps, s.count(), "{text:?}: every cluster is crossed once");
        loop {
            let next = s.visual_step(c, false);
            if next == c {
                break;
            }
            assert!(x(next) < x(c), "{text:?}: {c:?} -> {next:?}");
            c = next;
            steps -= 1;
        }
        assert_eq!(steps, 0);
    }
}

#[test]
fn right_to_left_text_runs_from_the_right() {
    let s = seg(HEBREW);
    assert!(s.is_rtl());
    // Index 0 is the right edge: the left arrow goes forward in the text.
    assert_eq!(s.visual_step(Caret::at(0), false).index, 2);
    assert_eq!(s.visual_step(Caret::at(0), true).index, 0);
    assert_eq!(s.visual_step(Caret::at(6), true).index, 4);
}

#[test]
fn without_a_font_the_boundaries_are_the_characters() {
    let mut fonts = FontSystem::new();
    let mut engine = ParleyEngine::new();
    let style = style();
    let mut seg = LayoutSegmenter {
        fonts: &mut fonts,
        engine: &mut engine,
        style: &style,
    };
    let s = seg.segments("a\u{f1}b");
    assert_eq!(s.boundaries(), &[0, 1, 3, 4]);
    assert_eq!(s, Segments::by_char("a\u{f1}b"));
    assert_eq!(s.visual_step(Caret::at(1), true).index, 3);
    assert_eq!(s.word_at(1), (0, 4));
}
