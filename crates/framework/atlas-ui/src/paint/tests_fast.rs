//! The fast paths of the software painter (row fills, spans, replay culling) against the
//! reference path: seeded, bit for bit, pixel counts included.

use atlas_ui_style::Rgba;

use crate::layout::PhysRect;
use crate::paint::list::{DrawCmd, DrawList, Fill};
use crate::paint::tests_props::random_list;
use crate::paint::tests_soft::{painter, r};
use crate::paint::{PaintStats, SoftPainter, Surface, UiPainter};
use crate::test_support::Rng;

const SEEDS: u64 = 200; // fixed: seeds per property, enough to hit every fast-path branch
const SIZE: u32 = 48; // fixed: the test surface side

fn radii(rng: &mut Rng) -> [u16; 4] {
    if rng.below(2) == 0 {
        [0; 4]
    } else {
        [0; 4].map(|_| rng.below(12) as u16)
    }
}

fn colour(rng: &mut Rng) -> Rgba {
    let a = match rng.below(4) {
        0 => 0,
        1 | 2 => 255,
        _ => rng.below(256) as u8,
    };
    Rgba {
        r: rng.below(256) as u8,
        g: rng.below(256) as u8,
        b: rng.below(256) as u8,
        a,
    }
}

fn rect(rng: &mut Rng) -> PhysRect {
    r(
        rng.below(44) as i32 - 6,
        rng.below(44) as i32 - 6,
        rng.below(40) as i32,
        rng.below(40) as i32,
    )
}

/// A list of fills and borders (the commands with a fast path) under clips and groups.
pub(crate) fn fill_list(rng: &mut Rng) -> DrawList {
    let mut list = DrawList::new();
    let (mut clips, mut layers) = (0, 0);
    for _ in 0..30 {
        match rng.below(12) {
            0 => {
                list.push(DrawCmd::PushClip {
                    rect: rect(rng),
                    radii: radii(rng),
                });
                clips += 1;
            }
            1 if clips > 0 => {
                list.push(DrawCmd::PopClip);
                clips -= 1;
            }
            2 => {
                list.push(DrawCmd::PushOpacity {
                    alpha: rng.below(256) as u8,
                });
                layers += 1;
            }
            3 if layers > 0 => {
                list.push(DrawCmd::PopOpacity);
                layers -= 1;
            }
            4 | 5 => list.push(DrawCmd::Border {
                rect: rect(rng),
                widths: [0; 4].map(|_| rng.below(5) as u16),
                radii: radii(rng),
                color: colour(rng),
            }),
            _ => list.push(DrawCmd::Rect {
                rect: rect(rng),
                radii: radii(rng),
                fill: Fill::Solid(colour(rng)),
            }),
        }
    }
    for _ in 0..clips {
        list.push(DrawCmd::PopClip);
    }
    for _ in 0..layers {
        list.push(DrawCmd::PopOpacity);
    }
    list
}

fn reference() -> SoftPainter {
    let mut p = painter();
    p.set_reference(true);
    p
}

fn paint_with(
    p: &mut SoftPainter,
    list: &DrawList,
    base: &Surface,
    damage: &[PhysRect],
) -> (Surface, PaintStats) {
    let mut s = base.clone();
    let stats = p.paint(list, &mut s, damage);
    (s, stats)
}

pub(crate) fn random_damage(rng: &mut Rng) -> Vec<PhysRect> {
    (0..=rng.below(3)).map(|_| rect(rng)).collect()
}

#[test]
fn the_fast_paths_equal_the_reference_path() {
    for seed in 0..SEEDS {
        let mut rng = Rng(seed + 11_000);
        let list = fill_list(&mut rng);
        let base = Surface::new(SIZE, SIZE, 1.0);
        let full = [base.bounds()];
        for batching in [false, true] {
            let mut fast = painter();
            let mut slow = reference();
            fast.set_batching(batching);
            slow.set_batching(batching);
            let want = paint_with(&mut slow, &list, &base, &full);
            let got = paint_with(&mut fast, &list, &base, &full);
            assert!(got.0 == want.0, "seed {seed} batching {batching}");
            assert_eq!(got.1, want.1, "seed {seed} batching {batching}");
        }
    }
}

#[test]
fn a_culled_replay_equals_a_full_replay_inside_random_damage() {
    for seed in 0..SEEDS {
        let mut rng = Rng(seed + 12_000);
        let mut list = random_list(&mut rng);
        list.cmds.extend(fill_list(&mut rng).cmds);
        let mut base = Surface::new(SIZE, SIZE, 1.0);
        let b = base.bounds();
        painter().paint(&fill_list(&mut rng), &mut base, &[b]);
        let damage = random_damage(&mut rng);
        let want = paint_with(&mut reference(), &list, &base, &damage);
        let got = paint_with(&mut painter(), &list, &base, &damage);
        assert!(got.0 == want.0, "seed {seed} damage {damage:?}");
        assert_eq!(got.1, want.1, "seed {seed}");
    }
}

#[test]
fn profiling_never_changes_the_pixels() {
    for seed in 0..SEEDS / 4 {
        let mut rng = Rng(seed + 13_000);
        let mut list = random_list(&mut rng);
        list.cmds.extend(fill_list(&mut rng).cmds);
        let base = Surface::new(SIZE, SIZE, 1.0);
        let damage = random_damage(&mut rng);
        let mut profiled = painter();
        profiled.set_profiling(true);
        let want = paint_with(&mut painter(), &list, &base, &damage);
        let got = paint_with(&mut profiled, &list, &base, &damage);
        assert!(got.0 == want.0, "seed {seed}");
        assert_eq!(got.1, want.1, "seed {seed}");
        let p = profiled.profile();
        assert_eq!(
            p.pixels.iter().sum::<u64>(),
            got.1.pixels_written,
            "seed {seed}"
        );
    }
}

/// A glyph source that counts its requests.
pub(crate) struct Counting(
    pub std::rc::Rc<std::cell::Cell<u32>>,
    pub crate::paint::testfont::TestFont,
);

impl crate::paint::GlyphSource for Counting {
    fn bitmap(
        &mut self,
        run: crate::paint::GlyphRunId,
        scale: f32,
    ) -> Option<crate::paint::GlyphBitmap<'_>> {
        self.0.set(self.0.get() + 1);
        self.1.bitmap(run, scale)
    }
}

#[test]
fn a_command_outside_the_damage_does_no_work() {
    let asked = std::rc::Rc::new(std::cell::Cell::new(0));
    let mut p = SoftPainter::new().with_glyphs(Box::new(Counting(
        asked.clone(),
        crate::paint::testfont::TestFont::default(),
    )));
    let mut list = DrawList::new();
    list.push(DrawCmd::GlyphRun {
        origin: [20, 20],
        color: Rgba::rgb(255, 255, 255),
        run: crate::paint::testfont::run_id("Hi"),
        clip: r(20, 20, 20, 10),
    });
    let mut s = Surface::new(SIZE, SIZE, 1.0);
    // The damage ends one pixel before the run's clip.
    p.paint(&list, &mut s, &[r(0, 0, 20, SIZE.cast_signed())]);
    assert_eq!(asked.get(), 0);
    p.paint(&list, &mut s, &[r(0, 0, 21, SIZE.cast_signed())]);
    assert_eq!(asked.get(), 1);
}

/// One run of 16 by 16 pixels whose coverage takes every value.
struct Ramp(Vec<u8>);

impl crate::paint::GlyphSource for Ramp {
    fn bitmap(
        &mut self,
        _run: crate::paint::GlyphRunId,
        _scale: f32,
    ) -> Option<crate::paint::GlyphBitmap<'_>> {
        Some(crate::paint::GlyphBitmap {
            width: 16,
            height: 16,
            left: 1,
            top: 2,
            alpha: &self.0,
        })
    }
}

#[test]
fn a_run_of_any_coverage_equals_the_reference_path() {
    let ramp = || SoftPainter::new().with_glyphs(Box::new(Ramp((0..=255).collect())));
    // Faint colours round to nothing under a low coverage: no write is counted there.
    for a in [255, 128, 3, 1] {
        for clip in [r(0, 0, 48, 48), r(7, 9, 6, 5)] {
            let mut list = DrawList::new();
            list.push(DrawCmd::Rect {
                rect: r(0, 0, 48, 48),
                radii: [0; 4],
                fill: Fill::Solid(Rgba::rgb(40, 90, 200)),
            });
            list.push(DrawCmd::GlyphRun {
                origin: [3, 4],
                color: Rgba {
                    r: 250,
                    g: 120,
                    b: 10,
                    a,
                },
                run: crate::paint::GlyphRunId(1),
                clip,
            });
            let base = Surface::new(SIZE, SIZE, 1.0);
            let mut slow = ramp();
            slow.set_reference(true);
            let want = paint_with(&mut slow, &list, &base, &[base.bounds()]);
            let got = paint_with(&mut ramp(), &list, &base, &[base.bounds()]);
            assert!(got == want, "alpha {a} clip {clip:?}");
        }
    }
}
