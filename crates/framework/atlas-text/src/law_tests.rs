//! Layout laws, checked on seeded random texts (own generator, no dependency).

#![expect(
    clippy::many_single_char_names,
    reason = "t is the text, w the width, i the index, s and e the ends of a range"
)]

use crate::test_support::{style, system, Rng};
use crate::{Affinity, ParleyEngine, TextAlign, TextLayout, TextLayoutEngine, WrapMode};

const LTR: &[char] = &['a', 'b', 'c', 'i', 'm', 'w', 'A', ' ', ' ', '-', 'o'];
const MIXED: &[char] = &[
    'a', 'b', 'i', ' ', '\u{5d0}', '\u{5d1}', '\u{5d2}', '1', '-',
];

fn text(rng: &mut Rng, alphabet: &[char], max: usize) -> String {
    (0..=rng.below(max))
        .map(|_| alphabet[rng.below(alphabet.len())])
        .collect()
}

fn lay(t: &str, width: Option<f32>, wrap: WrapMode) -> TextLayout {
    let mut s = style();
    s.wrap = wrap;
    ParleyEngine::new()
        .layout(&mut system(), t, &s, width)
        .unwrap()
}

fn boundaries(t: &str) -> impl Iterator<Item = usize> + '_ {
    (0..=t.len()).filter(|i| t.is_char_boundary(*i))
}

#[test]
fn a_line_is_never_wider_than_the_layout_unless_one_cluster_is() {
    let mut rng = Rng(11);
    for _ in 0..300 {
        let t = text(&mut rng, LTR, 40);
        let w = 6.0 + rng.below(60) as f32;
        let any = lay(&t, Some(w), WrapMode::Anywhere);
        for (i, line) in any.lines().iter().enumerate() {
            let clusters = any.text()[line.range.clone()].trim_end().chars().count();
            assert!(
                line.width <= w + 1e-3 || clusters <= 1,
                "{t:?} at {w}: line {i} {:?} is {} wide",
                &any.text()[line.range.clone()],
                line.width
            );
        }
        let word = lay(&t, Some(w), WrapMode::Word);
        for line in word.lines() {
            let piece = word.text()[line.range.clone()].trim_end();
            let breakable = piece.contains(' ') || piece.trim_end_matches('-').contains('-');
            assert!(
                line.width <= w + 1e-3 || !breakable,
                "{t:?} at {w}: {piece:?} ({:?}) is {} wide",
                line.range,
                line.width
            );
        }
    }
}

#[test]
fn wrapping_loses_and_duplicates_no_cluster() {
    let mut rng = Rng(12);
    for _ in 0..300 {
        let t = text(&mut rng, MIXED, 40);
        let l = lay(&t, Some(6.0 + rng.below(80) as f32), WrapMode::Word);
        let mut ranges: Vec<(usize, usize)> = l.glyphs().iter().map(|g| g.cluster).collect();
        ranges.sort_unstable();
        ranges.dedup();
        let mut at = 0;
        for (s, e) in ranges {
            assert_eq!(s, at, "{t:?}: a gap or an overlap before byte {s}");
            at = e;
        }
        assert_eq!(at, t.len(), "{t:?}");
        let covered: usize = l.lines().iter().map(|x| x.range.len()).sum();
        assert_eq!(covered, t.len(), "the lines partition the text");
    }
}

#[test]
fn run_advance_is_the_width_it_measures() {
    let mut rng = Rng(13);
    for _ in 0..200 {
        let t = text(&mut rng, MIXED, 30);
        let t = t.trim_end().to_owned();
        if t.is_empty() {
            continue;
        }
        let l = lay(&t, None, WrapMode::None);
        let sum: f32 = l.runs().iter().map(|r| r.advance).sum();
        assert!(
            (sum - l.width()).abs() < 1e-3,
            "{t:?}: {sum} against {}",
            l.width()
        );
        for r in l.runs() {
            let gl = l.run_glyphs(r);
            let (first, last) = (gl.first().unwrap(), gl.last().unwrap());
            assert!(
                ((last.x + last.advance) - first.x - r.advance).abs() < 1e-3,
                "{t:?}"
            );
        }
    }
}

#[test]
fn every_boundary_has_a_caret_and_it_hits_back() {
    let mut rng = Rng(14);
    for _ in 0..200 {
        let t = text(&mut rng, LTR, 30);
        let l = lay(&t, Some(6.0 + rng.below(70) as f32), WrapMode::Word);
        for i in boundaries(&t) {
            for aff in [Affinity::Downstream, Affinity::Upstream] {
                let c = l.caret_rect(i, aff);
                assert!(c.h > 0.0 && c.x.is_finite() && c.y.is_finite(), "{t:?} {i}");
                let hit = l.hit_test(c.centre().0, c.centre().1);
                let back = l.caret_rect(hit.index, hit.affinity);
                assert_eq!(
                    (back.x, back.y),
                    (c.x, c.y),
                    "{t:?} index {i} {aff:?} hit {hit:?}"
                );
            }
        }
    }
}

#[test]
fn caret_centre_hits_its_index_on_one_line() {
    let mut rng = Rng(15);
    for _ in 0..200 {
        let t = text(&mut rng, LTR, 30);
        let l = lay(&t, None, WrapMode::None);
        for i in boundaries(&t) {
            let c = l.caret_rect(i, Affinity::Downstream);
            assert_eq!(l.hit_test(c.centre().0, c.centre().1).index, i, "{t:?}");
        }
    }
}

#[test]
fn bidi_positions_round_trip_too() {
    let mut rng = Rng(16);
    for _ in 0..200 {
        let t = text(&mut rng, MIXED, 24);
        let l = lay(&t, Some(30.0 + rng.below(80) as f32), WrapMode::Word);
        for i in boundaries(&t) {
            let c = l.caret_rect(i, Affinity::Downstream);
            let hit = l.hit_test(c.centre().0, c.centre().1);
            let back = l.caret_rect(hit.index, hit.affinity);
            assert_eq!((back.x, back.y), (c.x, c.y), "{t:?} index {i}");
        }
    }
}

#[test]
fn reordering_is_a_permutation_within_a_line() {
    let mut rng = Rng(17);
    for _ in 0..200 {
        let t = text(&mut rng, MIXED, 30);
        let l = lay(&t, Some(40.0), WrapMode::Word);
        for (i, line) in l.lines().iter().enumerate() {
            let mut starts: Vec<usize> = l
                .runs()
                .iter()
                .filter(|r| r.line == i)
                .flat_map(|r| l.run_glyphs(r).iter().map(|g| g.cluster.0))
                .collect();
            assert!(starts.iter().all(|s| line.range.contains(s)), "{t:?}");
            let n = starts.len();
            starts.sort_unstable();
            starts.dedup();
            assert_eq!(starts.len(), n, "no glyph is shown twice: {t:?}");
        }
    }
}

#[test]
fn selection_rectangles_cover_the_range() {
    let mut rng = Rng(18);
    for _ in 0..200 {
        let t = text(&mut rng, LTR, 24);
        let l = lay(&t, None, WrapMode::None);
        let b: Vec<usize> = boundaries(&t).collect();
        let (x, y) = (b[rng.below(b.len())], b[rng.below(b.len())]);
        let (s, e) = (x.min(y), x.max(y));
        let width: f32 = l.selection_rects(s..e).iter().map(|r| r.w).sum();
        let expect =
            l.caret_rect(e, Affinity::Downstream).x - l.caret_rect(s, Affinity::Downstream).x;
        assert!(
            (width - expect).abs() < 1e-3,
            "{t:?} {s}..{e}: {width} against {expect}"
        );
    }
}

#[test]
fn height_for_width_never_grows_with_width() {
    let mut rng = Rng(19);
    for _ in 0..100 {
        let t = text(&mut rng, LTR, 40);
        let l = lay(&t, None, WrapMode::Word);
        let mut last = f32::MAX;
        for w in (6..120).step_by(7) {
            let h = l.height_for_width(w as f32);
            assert!(h <= last + 1e-3, "{t:?} at {w}");
            last = h;
        }
        assert!(l.min_content_width() <= l.max_content_width() + 1e-3);
        assert!(
            l.height_for_width(l.max_content_width()) <= l.height_for_width(l.min_content_width())
        );
    }
}

fn dump(l: &TextLayout) -> String {
    format!(
        "{:?}{:?}{:?}{:?}",
        l.lines(),
        l.runs(),
        l.glyphs(),
        (l.width(), l.height(), l.min_content_width())
    )
}

#[test]
fn layout_is_deterministic_between_runs_and_threads() {
    let mut rng = Rng(20);
    let cases: Vec<(String, f32)> = (0..40)
        .map(|_| (text(&mut rng, MIXED, 60), 20.0 + rng.below(100) as f32))
        .collect();
    let run = |cases: &[(String, f32)]| -> Vec<String> {
        let mut fs = system();
        let mut e = ParleyEngine::new();
        let mut s = style();
        s.align = TextAlign::Justify;
        cases
            .iter()
            .map(|(t, w)| dump(&e.layout(&mut fs, t, &s, Some(*w)).unwrap()))
            .collect()
    };
    let one = run(&cases);
    assert_eq!(one, run(&cases), "two runs");
    let eight: Vec<Vec<String>> = std::thread::scope(|sc| {
        let handles: Vec<_> = (0..8).map(|_| sc.spawn(|| run(&cases))).collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for (i, r) in eight.iter().enumerate() {
        assert_eq!(*r, one, "thread {i} differs from the single thread");
    }
}
