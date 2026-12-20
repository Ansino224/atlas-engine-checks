//! Row bands: a split paint gives the bytes and the counts of one paint, at any number of
//! bands, whoever runs them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use atlas_ui_style::Rgba;

use crate::layout::PhysRect;
use crate::paint::list::{DrawCmd, DrawList};
use crate::paint::testfont::{run_id, TestFont, TestImages};
use crate::paint::tests_fast::{fill_list, random_damage, Counting};
use crate::paint::tests_props::random_list;
use crate::paint::tests_soft::{painter, r, solid};
use crate::paint::{Band, BandRunner, PaintStats, SoftPainter, Surface, UiPainter};
use crate::test_support::Rng;

const SEEDS: u64 = 120; // fixed: seeds of the property, enough for every command in every band
const MOST: usize = 8; // fixed: the band counts the paint is checked at, 1 to 8

/// Paints each band on a thread of its own, the last one first, and notes how many there were.
struct Scoped {
    threads: usize,
    seen: Rc<RefCell<Vec<usize>>>,
}

impl BandRunner for Scoped {
    fn threads(&self) -> usize {
        self.threads
    }

    fn run(&self, bands: &mut [Band<'_>]) {
        self.seen.borrow_mut().push(bands.len());
        std::thread::scope(|scope| {
            for band in bands.iter_mut().rev() {
                scope.spawn(move || band.paint());
            }
        });
    }
}

/// The test painter on `threads` bands whatever the damage, and the band counts it made.
pub fn banded(threads: usize) -> (SoftPainter, Rc<RefCell<Vec<usize>>>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let runner = Scoped {
        threads,
        seen: seen.clone(),
    };
    let mut p = painter().with_bands(Box::new(runner));
    p.set_band_pixels(1);
    (p, seen)
}

/// A surface whose pixels are all different from what any list paints.
fn noise(rng: &mut Rng, w: u32, h: u32) -> Surface {
    let mut s = Surface::new(w, h, 1.0);
    s.data.fill_with(|| rng.below(256) as u8);
    s
}

fn painted(
    p: &mut SoftPainter,
    list: &DrawList,
    base: &Surface,
    damage: &[PhysRect],
) -> (Surface, PaintStats) {
    let mut s = base.clone();
    let stats = p.paint(list, &mut s, damage);
    (s, stats)
}

#[test]
fn band_paint_equals_single_band_paint() {
    let mut made = [0usize; MOST + 1];
    for seed in 0..SEEDS {
        let mut rng = Rng(seed + 47_000);
        let mut list = random_list(&mut rng);
        list.cmds.extend(fill_list(&mut rng).cmds);
        let base = noise(&mut rng, 48, 48);
        let damage = if seed % 4 == 0 {
            vec![base.bounds()]
        } else {
            random_damage(&mut rng)
        };
        let mut one = painter();
        one.set_batching(seed % 3 == 0);
        let want = painted(&mut one, &list, &base, &damage);
        for threads in 1..=MOST {
            let (mut p, seen) = banded(threads);
            p.set_batching(seed % 3 == 0);
            p.set_profiling(seed % 5 == 0);
            let got = painted(&mut p, &list, &base, &damage);
            assert!(got.0 == want.0, "seed {seed}, {threads} bands: pixels");
            assert_eq!(got.1, want.1, "seed {seed}, {threads} bands: counts");
            if seed % 5 == 0 {
                let pixels: u64 = p.profile().pixels.iter().sum();
                assert_eq!(pixels, got.1.pixels_written, "seed {seed}, {threads} bands");
            }
            for n in seen.borrow().iter() {
                made[*n] += 1;
            }
        }
    }
    // The property is worth something only when the paint is really split.
    assert_eq!(made[0] + made[1], 0, "one band is never handed over");
    assert!(made[2..].iter().all(|n| *n > 20), "{made:?}");
}

/// Says how often the source was asked when the bands start.
struct AskedBefore {
    asked: Rc<Cell<u32>>,
    at_start: Rc<Cell<u32>>,
}

impl BandRunner for AskedBefore {
    fn threads(&self) -> usize {
        4
    }

    fn run(&self, bands: &mut [Band<'_>]) {
        self.at_start.set(self.asked.get());
        bands.iter_mut().for_each(Band::paint);
    }
}

fn label(text: &str, x: i32, y: i32) -> DrawCmd {
    DrawCmd::GlyphRun {
        origin: [x, y],
        color: Rgba::rgb(255, 255, 255),
        run: run_id(text),
        clip: r(x, y, 30, 8),
    }
}

#[test]
fn glyph_table_is_resolved_before_the_bands() {
    let (asked, at_start) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let mut p = SoftPainter::new()
        .with_glyphs(Box::new(Counting(asked.clone(), TestFont::default())))
        .with_images(Box::new(TestImages::default()))
        .with_bands(Box::new(AskedBefore {
            asked: asked.clone(),
            at_start: at_start.clone(),
        }));
    p.set_band_pixels(1);
    let mut list = DrawList::new();
    for y in 0..5 {
        list.push(label("Hi", 0, y * 9));
        list.push(label("42", 30, y * 9));
    }
    // Outside the damage: never asked.
    list.push(label("H4", 0, 60));
    let mut s = Surface::new(60, 80, 1.0);
    p.paint(&list, &mut s, &[r(0, 0, 60, 45)]);
    assert_eq!(at_start.get(), 2, "each run once, before the first band");
    assert_eq!(asked.get(), 2, "the bands ask nothing");
    let mut whole = Surface::new(60, 80, 1.0);
    painter().paint(&list, &mut whole, &[r(0, 0, 60, 45)]);
    assert!(s == whole);
    assert!(s.data.iter().any(|b| *b == 255), "the text is drawn");
}

#[test]
fn small_damage_uses_one_band() {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let mut p = painter().with_bands(Box::new(Scoped {
        threads: 4,
        seen: seen.clone(),
    }));
    let mut list = DrawList::new();
    list.push(solid(r(0, 0, 1280, 720), [0; 4], Rgba::rgb(9, 8, 7)));
    let mut s = Surface::new(1280, 720, 1.0);
    // The boxes of two labels, then one row short of two bands.
    for small in [
        vec![r(10, 10, 60, 16), r(900, 600, 60, 16)],
        vec![r(0, 0, 1024, 255)],
    ] {
        p.paint(&list, &mut s, &small);
        assert!(seen.borrow().is_empty(), "{small:?} was split");
    }
    p.paint(&list, &mut s, &[r(0, 0, 1024, 256)]);
    assert_eq!(seen.take(), [2], "two bands' worth of pixels");
    p.paint(&list, &mut s, &[r(0, 0, 1280, 720)]);
    assert_eq!(seen.take(), [4], "never more bands than threads");
}

/// Asks for bands and paints none of them, or only the first.
struct Lazy(usize);

impl BandRunner for Lazy {
    fn threads(&self) -> usize {
        4
    }

    fn run(&self, bands: &mut [Band<'_>]) {
        bands.iter_mut().take(self.0).for_each(Band::paint);
    }
}

#[test]
fn a_band_the_runner_leaves_out_is_still_painted() {
    let mut rng = Rng(5);
    let list = random_list(&mut rng);
    let base = noise(&mut rng, 48, 48);
    let want = painted(&mut painter(), &list, &base, &[base.bounds()]);
    for painted_by_it in [0, 1] {
        let mut p = painter().with_bands(Box::new(Lazy(painted_by_it)));
        p.set_band_pixels(1);
        let got = painted(&mut p, &list, &base, &[base.bounds()]);
        assert!(got == want, "{painted_by_it}");
    }
}
