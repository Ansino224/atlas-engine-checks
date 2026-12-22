//! The layout and run caches against an uncached bridge: same answers bit for bit over random
//! sequences of text, style, width and scale, and the stated bounds.

#![expect(
    clippy::float_cmp,
    reason = "sizes from tokens and line heights are exact small integers"
)]

use atlas_text::test_font::TestFontSpec;
use atlas_text::{FontSystem, TextStyle};
use atlas_ui::layout::{Avail, Constraint, MeasureCall, Size};
use atlas_ui::paint::GlyphSource;
use atlas_ui::{Decl, NodeKind, UiNode, UiTree};

use crate::{TextBridge, MEASURE_ENTRIES, RUN_BYTES};

/// `SplitMix64`: the tests' own generator.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) % n.max(1)
    }
}

const TEXTS: [&str; 6] = [
    "",
    "Hi",
    "Hello world",
    "Row 42",
    "a much longer label that wraps at a narrow width",
    "Hi ",
]; // fixed: short, empty, spaced and wrapping texts

fn styles() -> Vec<TextStyle> {
    let base = TextStyle::new(&["Atlas Test"], 10.0);
    let mut big = base.clone();
    big.size_px = 16.0;
    let mut spaced = base.clone();
    spaced.letter_spacing = 1.5;
    let mut bold = base.clone();
    bold.weight = 700;
    vec![base, big, spaced, bold]
}

fn bridge() -> TextBridge {
    let mut fonts = FontSystem::new();
    fonts
        .add_font_bytes(TestFontSpec::default().build(), "CC0-1.0")
        .unwrap();
    TextBridge::new(fonts, TextStyle::new(&["Atlas Test"], 10.0))
}

fn node() -> UiNode {
    let mut tree = UiTree::new();
    tree.reconcile(&Decl::named("root", NodeKind::Label))
        .unwrap();
    tree.root().unwrap()
}

fn constraint(rng: &mut Rng) -> Constraint {
    let width = |rng: &mut Rng| rng.below(4000) as f32 / 16.0;
    let avail_w = match rng.below(3) {
        0 => Avail::Definite(width(rng)),
        1 => Avail::MinContent,
        _ => Avail::MaxContent,
    };
    Constraint {
        known_w: (rng.below(4) == 0).then(|| width(rng)),
        known_h: (rng.below(4) == 0).then(|| width(rng)),
        avail_w,
        avail_h: Avail::MaxContent,
    }
}

fn bits(s: Size) -> (u32, u32) {
    (s.w.to_bits(), s.h.to_bits())
}

type Bitmap = Option<(u32, u32, i32, i32, Vec<u8>)>;

fn bitmap(b: &mut TextBridge, text: &str, style: &TextStyle, scale: f32) -> Bitmap {
    let run = b.run_styled(text, style);
    b.bitmap(run, scale)
        .map(|g| (g.width, g.height, g.left, g.top, g.alpha.to_vec()))
}

#[test]
fn cached_text_equals_uncached_text_over_random_changes() {
    let styles = styles();
    let node = node();
    for seed in 0..12 {
        let mut rng = Rng(seed + 21_000);
        let (mut cached, mut plain) = (bridge(), bridge());
        plain.set_caching(false);
        let mut painter = cached.clone();
        for step in 0..300 {
            let text = TEXTS[rng.below(TEXTS.len() as u64) as usize];
            let style = &styles[rng.below(styles.len() as u64) as usize];
            if rng.below(2) == 0 {
                let call = MeasureCall {
                    node,
                    kind: NodeKind::Label,
                    text,
                    constraint: constraint(&mut rng),
                };
                let want = plain.measure_styled(&call, style);
                let got = cached.measure_styled(&call, style);
                assert_eq!(bits(got), bits(want), "seed {seed} step {step} {call:?}");
            } else {
                let scale = [1.0, 1.25, 1.5, 2.0][rng.below(4) as usize];
                let want = bitmap(&mut plain, text, style, scale);
                let got = bitmap(&mut painter, text, style, scale);
                assert!(got == want, "seed {seed} step {step} {text:?} x{scale}");
            }
        }
    }
}

#[test]
fn a_new_style_or_width_is_never_answered_from_the_old_entry() {
    let styles = styles();
    let node = node();
    let mut b = bridge();
    let call = |w: f32| MeasureCall {
        node,
        kind: NodeKind::Label,
        text: "Hello world",
        constraint: Constraint {
            known_w: None,
            known_h: None,
            avail_w: Avail::Definite(w),
            avail_h: Avail::MaxContent,
        },
    };
    let small = b.measure_styled(&call(500.0), &styles[0]);
    let big = b.measure_styled(&call(500.0), &styles[1]);
    assert!(big.w > small.w && big.h > small.h, "{small:?} {big:?}");
    let narrow = b.measure_styled(&call(20.0), &styles[0]);
    assert!(narrow.h > small.h, "{small:?} {narrow:?}");
    assert_eq!(
        bits(b.measure_styled(&call(500.0), &styles[0])),
        bits(small)
    );
    let one = bitmap(&mut b, "Hi", &styles[0], 1.0).unwrap();
    let two = bitmap(&mut b, "Hi", &styles[0], 2.0).unwrap();
    assert!(two.0 > one.0 && two.1 > one.1);
    assert_eq!(bitmap(&mut b, "Hi", &styles[0], 1.0).unwrap(), one);
}

#[test]
fn the_caches_stay_within_their_bounds() {
    let node = node();
    let mut b = bridge();
    let style = TextStyle::new(&["Atlas Test"], 10.0);
    let n = MEASURE_ENTRIES + MEASURE_ENTRIES / 2;
    for i in 0..n {
        let text = i.to_string();
        let call = MeasureCall {
            node,
            kind: NodeKind::Label,
            text: &text,
            constraint: Constraint {
                known_w: None,
                known_h: None,
                avail_w: Avail::MaxContent,
                avail_h: Avail::MaxContent,
            },
        };
        b.measure_styled(&call, &style);
    }
    let ((entries, evictions), _) = b.text_cache_counters();
    assert!(entries <= MEASURE_ENTRIES, "{entries}");
    assert!(evictions >= (n - MEASURE_ENTRIES) as u64, "{evictions}");
    // The most recent entries survive.
    b.set_profiling(true);
    let last = (n - 1).to_string();
    b.measure_styled(
        &MeasureCall {
            node,
            kind: NodeKind::Label,
            text: &last,
            constraint: Constraint {
                known_w: None,
                known_h: None,
                avail_w: Avail::MaxContent,
                avail_h: Avail::MaxContent,
            },
        },
        &style,
    );
    assert_eq!(b.take_profile().measure_hits, 1);
}

/// A text that changes in every frame (a clock, a revision) fills the pictures of runs up to
/// their bound and no further.
#[test]
fn the_pictures_of_runs_stay_within_their_bytes() {
    let mut b = bridge();
    let style = TextStyle::new(&["Atlas Test"], 10.0);
    let mut most = 0;
    for i in 0..400 {
        let text = format!("{i:0>40}");
        assert!(bitmap(&mut b, &text, &style, 8.0).is_some());
        let (_, (_, bytes, _)) = b.text_cache_counters();
        most = most.max(bytes);
    }
    let (_, (runs, _, evictions)) = b.text_cache_counters();
    assert!(most <= RUN_BYTES, "{most} bytes");
    assert!(runs < 400 && evictions > 0, "{runs} runs, {evictions} gone");
}

#[test]
fn a_repeated_measure_or_run_is_a_cache_hit() {
    let style = TextStyle::new(&["Atlas Test"], 10.0);
    let node = node();
    let mut b = bridge();
    b.set_profiling(true);
    for text in ["Hi", "Row 42", "Hi", "Row 42"] {
        let call = MeasureCall {
            node,
            kind: NodeKind::Label,
            text,
            constraint: Constraint {
                known_w: None,
                known_h: None,
                avail_w: Avail::MaxContent,
                avail_h: Avail::MaxContent,
            },
        };
        b.measure_styled(&call, &style);
        bitmap(&mut b, text, &style, 1.0);
    }
    let p = b.take_profile();
    assert_eq!((p.measures, p.measure_hits), (4, 2));
    assert_eq!((p.bitmaps, p.bitmap_hits), (4, 2));
}

fn node_text(size: u8, line_height: u8) -> crate::NodeText {
    crate::NodeText {
        size,
        line_height,
        weight: 400,
        mono: false,
        letter_spacing_milli: 0,
    }
}

#[test]
fn a_node_in_a_larger_type_step_measures_and_draws_larger() {
    let node = node();
    let mut b = bridge();
    let call = MeasureCall {
        node,
        kind: NodeKind::Label,
        text: "Title",
        constraint: Constraint {
            known_w: None,
            known_h: None,
            avail_w: Avail::MaxContent,
            avail_h: Avail::MaxContent,
        },
    };
    let row = b.measure_node(&call, node_text(11, 0));
    let title = b.measure_node(&call, node_text(16, 0));
    assert!(title.w > row.w && title.h > row.h, "{row:?} {title:?}");
    // A line height token sets the height of a line.
    let tall = b.measure_node(&call, node_text(11, 30));
    assert_eq!(tall.h, 30.0);
    let small = b
        .bitmap(b.run_node("Title", node_text(11, 0)), 1.0)
        .unwrap()
        .height;
    let large = b
        .bitmap(b.run_node("Title", node_text(16, 0)), 1.0)
        .unwrap()
        .height;
    assert!(large > small);
    // The line height scales with the bitmap: the glyph top moves with it.
    let top = |b: &mut TextBridge, scale: f32| {
        b.bitmap(b.run_node("Title", node_text(11, 30)), scale)
            .unwrap()
            .top
    };
    let (one, two) = (top(&mut b, 1.0), top(&mut b, 2.0));
    assert!((two - 2 * one).abs() <= 2, "top {one} at 1x, {two} at 2x");
}

#[test]
fn a_monospace_node_tries_the_monospace_families_first() {
    let b = bridge();
    b.set_mono_families(&["Mono A"]);
    let mut t = node_text(12, 0);
    t.mono = true;
    assert_eq!(b.node_style(t).families, ["Mono A", "Atlas Test"]);
    t.mono = false;
    assert_eq!(b.node_style(t).families, ["Atlas Test"]);
    assert_eq!(b.node_style(node_text(16, 0)).size_px, 16.0);
    assert_eq!(b.node_style(node_text(0, 0)).size_px, 10.0);
    t.letter_spacing_milli = 100;
    assert!((b.node_style(t).letter_spacing - 1.2).abs() < 1e-6);
}
