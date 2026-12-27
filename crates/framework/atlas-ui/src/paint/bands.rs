//! Row bands: one software paint split into rows, each painted on its own, on any thread.
//!
//! A pixel depends only on the list and on its own position, so a band is a paint clipped to its
//! rows and the bands together give the bytes of one paint, at any count and in any order. What
//! the painter asks of its sources is asked before the bands, on the calling thread, into tables
//! the bands only read: a [`GlyphSource`] answers through `&mut self`, and no source has to be
//! shared between threads.
//!
//! This crate starts no thread: a [`BandRunner`] does, and the host gives the painter one.

use std::time::Instant;

use crate::layout::PhysRect;
use crate::paint::batch::BatchPlan;
use crate::paint::geom::{area, intersect};
use crate::paint::list::{DrawCmd, DrawList, GlyphRunId, ImageHandle};
use crate::paint::profile::PaintProfile;
use crate::paint::soft::{replay, Rows};
use crate::paint::surface::{GlyphBitmap, GlyphSource, ImageSource, ImageView, Surface};

/// The fewest damaged pixels worth a band of their own.
pub(super) const BAND_PIXELS: i64 = 128 * 1024; // fixed: below it waking a thread costs more than the pixels

/// Runs the bands of a paint, on one thread or on several.
pub trait BandRunner {
    /// How many bands may be painted at the same time; with 1 the paint is never split.
    fn threads(&self) -> usize;
    /// Calls [`Band::paint`] on every band, in any order, and returns when all are done. The
    /// painter paints on the calling thread a band this leaves out.
    fn run(&self, bands: &mut [Band<'_>]);
}

/// Some rows of the surface and what to paint in them.
pub struct Band<'a> {
    frame: &'a BandFrame<'a>,
    rows: Rows<'a>,
    /// The rows as a rectangle of the surface.
    reach: PhysRect,
    painted: bool,
    pub(super) written: u64,
    pub(super) profile: PaintProfile,
}

impl Band<'_> {
    /// Paints the band: what the list draws in the damage of these rows.
    pub fn paint(&mut self) {
        let frame = self.frame;
        let started = frame.profiling.then(Instant::now);
        let mut profile = PaintProfile::default();
        self.written = 0;
        for d in &frame.damage {
            if let Some(area) = intersect(*d, self.reach) {
                let prof = frame.profiling.then_some(&mut profile);
                self.written += replay(frame, &mut self.rows, area, prof);
            }
        }
        if let Some(t) = started {
            profile.close(t.elapsed());
            self.profile = profile;
        }
        self.painted = true;
    }

    /// Whether [`Band::paint`] ran.
    #[must_use]
    pub fn is_painted(&self) -> bool {
        self.painted
    }
}

impl std::fmt::Debug for Band<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Band")
            .field("reach", &self.reach)
            .field("painted", &self.painted)
            .finish_non_exhaustive()
    }
}

/// What every band of one paint reads.
pub(super) struct BandFrame<'a> {
    pub list: &'a DrawList,
    pub plan: Option<BatchPlan>,
    /// Inside the surface.
    pub damage: Vec<PhysRect>,
    pub glyphs: &'a GlyphTable,
    /// Sorted by handle.
    pub images: Vec<(ImageHandle, ImageView<'a>)>,
    /// See `SoftPainter::set_reference`.
    pub reference: bool,
    pub profiling: bool,
}

impl BandFrame<'_> {
    /// The texels of an image, `None` when its source does not know it.
    pub(super) fn image(&self, handle: ImageHandle) -> Option<ImageView<'_>> {
        let i = self
            .images
            .binary_search_by_key(&handle, |(h, _)| *h)
            .ok()?;
        self.images.get(i).map(|(_, view)| *view)
    }

    /// The surface cut into bands of about the same damage: at most `most`, each with at least
    /// `pixels` of it, so a small damage is one band.
    pub(super) fn split<'a>(
        &'a self,
        surface: &'a mut Surface,
        most: usize,
        pixels: i64,
    ) -> Vec<Band<'a>> {
        let damaged: i64 = self.damage.iter().map(|d| area(*d)).sum();
        let worth = usize::try_from(damaged / pixels.max(1)).unwrap_or(usize::MAX);
        let all = surface.bounds();
        let stride = surface.stride;
        let mut cuts = row_cuts(&self.damage, all.h, worth.min(most));
        cuts.push(all.h);
        let mut rest = surface.data.as_mut_slice();
        let mut top = 0;
        let mut bands = Vec::with_capacity(cuts.len());
        for end in cuts {
            let h = end - top;
            let bytes = (h as usize * stride).min(rest.len());
            let (data, below) = std::mem::take(&mut rest).split_at_mut(bytes);
            rest = below;
            bands.push(Band {
                frame: self,
                rows: Rows { data, stride, top },
                reach: PhysRect { y: top, h, ..all },
                painted: false,
                written: 0,
                profile: PaintProfile::default(),
            });
            top = end;
        }
        bands
    }
}

/// The rows where a damage inside `height` rows is cut into `count` parts of about the same
/// number of pixels, top to bottom: at most `count - 1` of them, with damage on both sides.
fn row_cuts(damage: &[PhysRect], height: i32, count: usize) -> Vec<i32> {
    let mut cuts = Vec::new();
    if count < 2 {
        return cuts;
    }
    let mut weights = vec![0_i64; height.max(0) as usize];
    for d in damage {
        for w in &mut weights[d.y as usize..(d.y + d.h) as usize] {
            *w += i64::from(d.w);
        }
    }
    let total: i64 = weights.iter().sum();
    let parts = i64::try_from(count).unwrap_or(i64::MAX);
    let (mut sum, mut part) = (0, 1);
    for (end, w) in (1..).zip(&weights) {
        sum += w;
        if *w > 0 && sum < total && sum.saturating_mul(parts) >= total.saturating_mul(part) {
            cuts.push(end);
            part += 1;
        }
    }
    cuts
}

/// The coverage of every run a paint draws, asked of the source once and copied.
#[derive(Default)]
pub(super) struct GlyphTable {
    /// Sorted by run.
    runs: Vec<TableRun>,
    alpha: Vec<u8>,
}

struct TableRun {
    run: GlyphRunId,
    size: [u32; 2],
    offset: [i32; 2],
    /// Where its coverage starts and ends in the table's.
    alpha: [usize; 2],
}

impl GlyphTable {
    /// Forgets the last paint and asks for the runs `list` shows in `damage`.
    pub(super) fn resolve(
        &mut self,
        list: &DrawList,
        damage: &[PhysRect],
        scale: f32,
        source: Option<&mut (dyn GlyphSource + '_)>,
    ) {
        self.runs.clear();
        self.alpha.clear();
        let Some(source) = source else {
            return;
        };
        let wanted = shown(list, damage, |cmd| match cmd {
            DrawCmd::GlyphRun { run, .. } => Some(*run),
            _ => None,
        });
        for run in wanted {
            if let Some(b) = source.bitmap(run, scale) {
                let start = self.alpha.len();
                self.alpha.extend_from_slice(b.alpha);
                self.runs.push(TableRun {
                    run,
                    size: [b.width, b.height],
                    offset: [b.left, b.top],
                    alpha: [start, self.alpha.len()],
                });
            }
        }
    }

    /// How many runs it holds.
    pub(super) fn len(&self) -> usize {
        self.runs.len()
    }

    /// The bitmap of a run, `None` when the source does not know it.
    pub(super) fn get(&self, run: GlyphRunId) -> Option<GlyphBitmap<'_>> {
        let i = self.runs.binary_search_by_key(&run, |r| r.run).ok()?;
        let r = self.runs.get(i)?;
        Some(GlyphBitmap {
            width: r.size[0],
            height: r.size[1],
            left: r.offset[0],
            top: r.offset[1],
            alpha: self.alpha.get(r.alpha[0]..r.alpha[1])?,
        })
    }
}

/// The images `list` shows in `damage`, sorted by handle.
pub(super) fn images_of<'a>(
    list: &DrawList,
    damage: &[PhysRect],
    source: Option<&'a (dyn ImageSource + 'a)>,
) -> Vec<(ImageHandle, ImageView<'a>)> {
    let Some(source) = source else {
        return Vec::new();
    };
    let wanted = shown(list, damage, |cmd| match cmd {
        DrawCmd::Image { image, .. } => Some(*image),
        _ => None,
    });
    let views = wanted.into_iter();
    views
        .filter_map(|h| source.image(h).map(|view| (h, view)))
        .collect()
}

/// What `pick` takes of the commands that reach the damage, sorted, each once.
fn shown<T: Ord>(
    list: &DrawList,
    damage: &[PhysRect],
    pick: impl Fn(&DrawCmd) -> Option<T>,
) -> Vec<T> {
    let reaches = |cmd: &DrawCmd| {
        let bounds = cmd.bounds(&list.points);
        bounds.is_some_and(|b| damage.iter().any(|d| intersect(*d, b).is_some()))
    };
    let picked = list
        .cmds
        .iter()
        .filter_map(|c| pick(c).filter(|_| reaches(c)));
    let mut all: Vec<T> = picked.collect();
    all.sort_unstable();
    all.dedup();
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paint::testfont::{run_id, TestFont};

    const fn r(x: i32, y: i32, w: i32, h: i32) -> PhysRect {
        PhysRect { x, y, w, h }
    }

    #[test]
    fn the_cuts_share_the_damaged_pixels_and_leave_no_band_without_any() {
        assert_eq!(row_cuts(&[r(0, 0, 10, 100)], 100, 4), [25, 50, 75]);
        // The rows with no damage are not shared out.
        assert_eq!(row_cuts(&[r(0, 60, 10, 40)], 100, 2), [80]);
        assert_eq!(row_cuts(&[r(0, 0, 10, 10), r(5, 90, 10, 10)], 100, 2), [10]);
        // One full row and one pixel: a single cut, not one in each empty row after it.
        assert_eq!(row_cuts(&[r(0, 5, 100, 1), r(0, 50, 1, 1)], 100, 8), [6]);
        assert_eq!(row_cuts(&[r(0, 5, 100, 1)], 100, 8), [0; 0]);
        assert_eq!(row_cuts(&[r(0, 0, 10, 100)], 100, 1), [0; 0]);
        assert_eq!(row_cuts(&[], 0, 4), [0; 0]);
    }

    #[test]
    fn the_table_holds_one_paint_and_not_the_last_ones() {
        let mut list = DrawList::new();
        list.push(DrawCmd::GlyphRun {
            origin: [0, 0],
            color: atlas_ui_style::Rgba::rgb(1, 2, 3),
            run: run_id("Hi"),
            clip: r(0, 0, 20, 8),
        });
        let mut table = GlyphTable::default();
        let mut font = TestFont::default();
        for _ in 0..3 {
            table.resolve(&list, &[r(0, 0, 20, 8)], 1.0, Some(&mut font));
            assert_eq!((table.len(), table.alpha.len()), (1, 12 * 7));
        }
        table.resolve(&list, &[r(0, 20, 20, 8)], 1.0, Some(&mut font));
        assert_eq!((table.len(), table.alpha.len()), (0, 0));
    }
}
