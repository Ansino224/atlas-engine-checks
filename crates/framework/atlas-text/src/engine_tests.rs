//! T2: shaping, line breaking, bidi, alignment and the queries of a layout. The test font has
//! 1000 units per em, so at 10 px an advance of 600 units is 6 px, 300 is 3, 900 is 9, a Han
//! character is 10; the line is 11 px high (ascent 8, descent 2, gap 1) with the baseline at 8.5.

#![expect(
    clippy::float_cmp,
    reason = "the layout of the test font is exact in binary floating point: the expected numbers are exact"
)]

use crate::errors::INVALID_TEXT_INPUT;
use crate::test_font::TestFontSpec;
use crate::test_support::{lay, style, system};
use crate::{
    Affinity, Direction, FontSystem, LineHeight, ParleyEngine, TextAlign, TextLayoutEngine,
    WrapMode,
};

fn lay_with(
    text: &str,
    width: Option<f32>,
    edit: impl FnOnce(&mut crate::TextStyle),
) -> crate::TextLayout {
    let mut s = style();
    edit(&mut s);
    ParleyEngine::new()
        .layout(&mut system(), text, &s, width)
        .unwrap()
}

fn line_texts(l: &crate::TextLayout) -> Vec<String> {
    l.lines()
        .iter()
        .map(|x| l.text()[x.range.clone()].to_owned())
        .collect()
}

#[test]
fn one_line_has_the_font_metrics() {
    let l = lay("Hello world", None);
    assert_eq!(l.line_count(), 1);
    assert_eq!(l.width(), 57.0);
    assert_eq!(l.height(), 11.0);
    assert_eq!(l.baseline(), 8.5);
    assert_eq!(l.glyphs().len(), 11);
    assert_eq!(l.runs().len(), 1);
    let run = &l.runs()[0];
    assert_eq!((run.level, run.rtl, run.advance), (0, false, 57.0));
    let xs: Vec<f32> = l.glyphs().iter().map(|g| g.x).collect();
    assert_eq!(
        xs,
        [0.0, 6.0, 12.0, 15.0, 18.0, 24.0, 27.0, 36.0, 42.0, 48.0, 51.0]
    );
    assert_eq!(l.min_content_width(), 30.0);
    assert_eq!(l.max_content_width(), 57.0);
}

#[test]
fn empty_text_has_one_line() {
    let l = lay("", Some(50.0));
    assert_eq!(l.line_count(), 1);
    assert_eq!((l.height(), l.baseline(), l.width()), (11.0, 8.5, 0.0));
    assert!(l.glyphs().is_empty());
    assert_eq!((l.min_content_width(), l.max_content_width()), (0.0, 0.0));
    let c = l.caret_rect(0, Affinity::Downstream);
    assert_eq!((c.x, c.y, c.h), (0.0, 0.0, 11.0));
    assert_eq!(l.hit_test(30.0, 5.0).index, 0);
}

#[test]
fn kerning_pairs_move_the_glyphs() {
    let spec = TestFontSpec {
        kern: vec![('A', 'V', -100)],
        ..TestFontSpec::default()
    };
    let mut fs = FontSystem::new();
    fs.add_font_bytes(spec.build(), "CC0-1.0").unwrap();
    let mut e = ParleyEngine::new();
    let kerned = e.layout(&mut fs, "AV", &style(), None).unwrap();
    let plain = e.layout(&mut fs, "VA", &style(), None).unwrap();
    assert_eq!(plain.width(), 12.0);
    assert_eq!(
        kerned.width(),
        11.0,
        "the pair AV is pulled together by 1 px"
    );
}

#[test]
fn word_wrapping() {
    let t = "aaa bbb ccc";
    assert_eq!(line_texts(&lay(t, Some(100.0))), ["aaa bbb ccc"]);
    assert_eq!(line_texts(&lay(t, Some(40.0))), ["aaa bbb ", "ccc"]);
    assert_eq!(line_texts(&lay(t, Some(38.0))), ["aaa ", "bbb ", "ccc"]);
    assert_eq!(
        line_texts(&lay(t, Some(5.0))),
        ["aaa ", "bbb ", "ccc"],
        "a word wider than the width overflows"
    );
    let l = lay(t, Some(40.0));
    assert_eq!(l.line_count(), 2);
    assert_eq!(l.height(), 22.0);
    assert_eq!(l.lines()[1].top, 11.0);
    assert_eq!(l.lines()[1].baseline, 19.5);
    assert_eq!(line_texts(&lay("a\nb", None)), ["a\n", "b"]);
}

#[test]
fn wrap_modes() {
    let none = lay_with("aaa bbb ccc", Some(10.0), |s| s.wrap = WrapMode::None);
    assert_eq!((none.line_count(), none.width()), (1, 60.0));
    assert_eq!(none.min_content_width(), none.max_content_width());
    let word = lay_with("abcdefgh", Some(20.0), |_| {});
    assert_eq!(word.line_count(), 1, "a single word is not broken");
    let any = lay_with("abcdefgh", Some(20.0), |s| s.wrap = WrapMode::Anywhere);
    assert_eq!(line_texts(&any), ["abc", "def", "gh"]);
    assert_eq!(any.min_content_width(), 6.0);
}

#[test]
fn uax14_break_opportunities() {
    // After a hyphen.
    assert_eq!(line_texts(&lay("ab-cd", Some(15.0))), ["ab-", "cd"]);
    // Between Han characters, which have no spaces.
    let han = lay("\u{4e00}\u{4e8c}\u{4e09}", Some(20.0));
    assert_eq!(line_texts(&han), ["\u{4e00}\u{4e8c}", "\u{4e09}"]);
    // Not before a closing full stop-like character: the break waits for the space.
    assert_eq!(line_texts(&lay("ab cd.", Some(20.0))), ["ab ", "cd."]);
    // A no-break space does not break.
    assert_eq!(lay("ab\u{a0}cd", Some(5.0)).line_count(), 1);
}

#[test]
fn bidi_levels_and_visual_order() {
    // Left to right paragraph with a Hebrew word inside.
    let l = lay("abc \u{5d0}\u{5d1}\u{5d2} def", None);
    assert!(!l.is_rtl());
    let runs = l.runs();
    assert_eq!(
        runs.iter().map(|r| (r.level, r.rtl)).collect::<Vec<_>>(),
        [(0, false), (1, true), (0, false), (0, false)],
        "the space after the Hebrew word is its own run"
    );
    let hebrew = l.run_glyphs(&runs[1]);
    // The first letter of the logical text is the rightmost glyph of the run.
    let starts: Vec<usize> = hebrew.iter().map(|g| g.cluster.0).collect();
    assert_eq!(starts, [8, 6, 4]);
    assert!(hebrew.windows(2).all(|w| w[0].x < w[1].x));
    // Logical order of the runs is by byte; visual order is by x.
    assert!(runs.windows(2).all(|w| w[0].text.start < w[1].text.start));

    // Right to left paragraph: the Latin word sits to the left of the Hebrew one.
    let r = lay("\u{5d0}\u{5d1} abc", None);
    assert!(r.is_rtl());
    let order: Vec<(u8, bool)> = r.runs().iter().map(|x| (x.level, x.rtl)).collect();
    assert_eq!(
        order.first(),
        Some(&(2, false)),
        "Latin first on the screen: {order:?}"
    );
    assert_eq!(order.last().map(|v| v.1), Some(true));
    let forced = lay_with("abc", Some(100.0), |s| s.direction = Direction::Rtl);
    assert!(forced.is_rtl());
    assert_eq!(
        forced.lines()[0].x,
        82.0,
        "start alignment in a right to left paragraph is the right edge"
    );
    let ltr = lay_with("\u{5d0}\u{5d1}", None, |s| s.direction = Direction::Ltr);
    assert!(!ltr.is_rtl());
}

#[test]
fn alignment() {
    let at = |a: TextAlign| lay_with("abc", Some(100.0), move |s| s.align = a).lines()[0].x;
    assert_eq!(at(TextAlign::Start), 0.0);
    assert_eq!(at(TextAlign::Center), 41.0);
    assert_eq!(at(TextAlign::End), 82.0);
    let j = lay_with("aaa bbb ccc", Some(40.0), |s| s.align = TextAlign::Justify);
    let last = |line: usize| {
        let r = j.runs().iter().find(|r| r.line == line).unwrap();
        let g = j
            .run_glyphs(r)
            .iter()
            .rev()
            .find(|g| j.text().as_bytes()[g.cluster.0] != b' ')
            .unwrap();
        g.x + g.advance
    };
    assert!(
        (last(0) - 40.0).abs() < 0.01,
        "the first line is spread to the width: {}",
        last(0)
    );
    assert!(last(1) < 20.0, "the last line stays at the start");
}

#[test]
fn hit_test_caret_and_selection() {
    let l = lay("abc", None);
    assert_eq!(l.hit_test(1.0, 5.0).index, 0);
    assert_eq!(l.hit_test(4.0, 5.0).index, 1);
    assert_eq!(l.hit_test(100.0, 5.0).index, 3);
    assert_eq!(l.hit_test(-20.0, 5.0).index, 0);
    for i in 0..=3 {
        let c = l.caret_rect(i, Affinity::Downstream);
        assert_eq!(c.x, 6.0 * i as f32);
        assert_eq!(c.h, 11.0);
        assert_eq!(l.hit_test(c.centre().0, c.centre().1).index, i);
    }
    let sel = l.selection_rects(1..3);
    assert_eq!(sel.len(), 1);
    assert_eq!((sel[0].x, sel[0].w, sel[0].h), (6.0, 12.0, 11.0));

    let two = lay("aaa bbb ccc", Some(40.0));
    let sel = two.selection_rects(4..11);
    assert_eq!(
        sel.len(),
        2,
        "a selection over a line break has a rectangle per line"
    );
    assert!(sel[1].y >= sel[0].y + 10.0);
}

#[test]
fn affinity_at_a_line_break() {
    let l = lay("aaa bbb", Some(20.0));
    assert_eq!(line_texts(&l), ["aaa ", "bbb"]);
    let end_of_first = l.caret_rect(4, Affinity::Upstream);
    let start_of_second = l.caret_rect(4, Affinity::Downstream);
    assert_eq!(end_of_first.y, 0.0, "upstream: the end of the first line");
    assert_eq!(
        start_of_second.y, 11.0,
        "downstream: the start of the second line"
    );
    assert_ne!(end_of_first.x, start_of_second.x);
}

#[test]
fn glyph_and_byte_mapping() {
    let l = lay("a\u{5d0}b", None);
    assert_eq!(l.byte_to_glyph(0), Some(0));
    let g = l.byte_to_glyph(1).unwrap();
    assert_eq!(l.glyph_to_bytes(g), Some(1..3));
    assert_eq!(
        l.byte_to_glyph(2),
        Some(g),
        "inside a character: the glyph of the character"
    );
    let b = l.byte_to_glyph(3).unwrap();
    assert_eq!(l.glyph_to_bytes(b), Some(3..4));
    assert_eq!(l.byte_to_glyph(99), None);
    assert_eq!(l.glyph_to_bytes(99), None);
}

#[test]
fn style_effects() {
    let spaced = lay_with("abc", None, |s| s.letter_spacing = 2.0);
    assert_eq!(spaced.width(), 24.0);
    assert_eq!(
        lay_with("abc", None, |s| s.line_height = LineHeight::Px(20.0)).height(),
        20.0
    );
    assert_eq!(
        lay_with("abc", None, |s| s.line_height = LineHeight::Factor(2.0)).height(),
        20.0
    );
    let big = lay_with("abc", None, |s| s.size_px = 20.0);
    assert_eq!((big.width(), big.height()), (36.0, 22.0));
    // A style that names fonts the system lacks falls back to the default family.
    let fallback = lay_with("abc", None, |s| s.families = vec!["Nowhere".into()]);
    assert_eq!(fallback.width(), 18.0);
    let bold = lay_with("abc", None, |s| {
        s.weight = 700;
        s.italic = true;
        s.language = Some("en-US".into());
    });
    assert_eq!(bold.width(), 18.0, "only a regular face exists: it is used");
}

#[test]
fn width_changes_do_not_reshape() {
    let mut l = lay("aaa bbb ccc", None);
    assert_eq!(l.line_count(), 1);
    let h = |l: &crate::TextLayout, w| l.height_for_width(w);
    assert_eq!((h(&l, 100.0), h(&l, 40.0), h(&l, 38.0)), (11.0, 22.0, 33.0));
    assert_eq!(
        l.line_count(),
        1,
        "height_for_width does not change the layout"
    );
    l.relayout(Some(38.0));
    assert_eq!(l.line_count(), 3);
    assert_eq!(l.height(), 33.0);
}

#[test]
fn invalid_input_is_a_coded_error() {
    let mut fs = system();
    let mut e = ParleyEngine::new();
    let mut ok = |s: &crate::TextStyle, w: Option<f32>| e.layout(&mut fs, "a", s, w);
    let code = INVALID_TEXT_INPUT.code;
    for bad in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let mut s = style();
        s.size_px = bad;
        assert_eq!(ok(&s, None).unwrap_err().code(), code);
    }
    for w in [-1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(ok(&style(), Some(w)).unwrap_err().code(), code);
    }
    for tag in ["", "en US", "en_US", "a\u{301}"] {
        let mut s = style();
        s.language = Some(tag.to_owned());
        assert_eq!(ok(&s, None).unwrap_err().code(), code, "{tag:?}");
    }
    let mut s = style();
    s.letter_spacing = f32::NAN;
    assert!(ok(&s, None).is_err());
    s = style();
    s.line_height = LineHeight::Px(0.0);
    assert!(ok(&s, None).is_err());
    assert!(ok(&style(), Some(0.0)).is_ok());
    let mut empty = FontSystem::new();
    assert_eq!(
        e.layout(&mut empty, "a", &style(), None)
            .unwrap_err()
            .code(),
        code
    );
}
