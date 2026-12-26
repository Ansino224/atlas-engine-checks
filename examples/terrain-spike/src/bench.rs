//! Sets both ways to the same error on screen, and measures them.

use std::time::Instant;

use atlas_core::{AtlasError, Result};
use atlas_jobs::JobSystem;
use atlas_math::Vec3;
use atlas_rhi::Gpu;

use crate::bake::ERRORS;
use crate::draw::{finish, Drawn, Painter, Tiles};
use crate::field::Field;
use crate::grid::least_range;
use crate::score::{distances, errors, score, Score};
use crate::view::{walk, View};

pub use crate::draw::Way;

/// Halvings of the search for a setting.
// fixed: a spike; the last step changes a setting by less than 2 percent
const SEARCH: usize = 8;

/// What both ways are set to.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// Metres up to which level 0 of the grid is used.
    pub range: f64,
    /// The finest level of the tiles.
    pub finest: usize,
    /// Pixels the error of a tile may cover.
    pub pixels: f64,
}

/// What a walk showed.
#[derive(Clone, Copy, Debug, Default)]
pub struct Walk {
    /// Pixels that looked through the ground, all steps together.
    pub cracks: usize,
    /// The largest jump of the ground between two steps, in pixels (99.9 of 100 pixels).
    pub pop: f64,
    /// Pixels that jumped by more than half a pixel, in the worst step.
    pub popped: usize,
}

/// Times of one view, in milliseconds.
#[derive(Clone, Copy, Debug, Default)]
pub struct Times {
    /// On the card: fastest and median.
    pub gpu: [f64; 2],
    /// On the CPU: fastest and median.
    pub cpu: [f64; 2],
}

/// One device with one ground, drawn both ways.
pub struct Bench<'a> {
    gpu: &'a Gpu,
    jobs: &'a JobSystem,
    field: Field,
    painter: Painter,
    tiles: Tiles,
}

impl<'a> Bench<'a> {
    /// A bench with every level of the tiles.
    pub fn new(gpu: &'a Gpu, field: Field, size: (u32, u32), jobs: &'a JobSystem) -> Result<Self> {
        Self::with_levels(gpu, field, size, jobs, 0)
    }

    /// A bench with the levels of the tiles from `first` on.
    pub fn with_levels(
        gpu: &'a Gpu,
        field: Field,
        size: (u32, u32),
        jobs: &'a JobSystem,
        first: usize,
    ) -> Result<Self> {
        Ok(Self {
            painter: Painter::new(gpu, &field, size)?,
            tiles: Tiles::new(gpu, &field, first, true, jobs)?,
            gpu,
            jobs,
            field,
        })
    }

    /// The ground.
    #[cfg(test)]
    pub fn field(&self) -> &Field {
        &self.field
    }

    /// The baked tiles.
    pub fn tiles(&self) -> &Tiles {
        &self.tiles
    }

    /// Bytes of way (a) on the card.
    pub fn grid_bytes(&self) -> u64 {
        self.painter.grid_bytes()
    }

    /// Seconds to bring every height of way (a) to the card.
    pub fn upload_grid(&self) -> Result<f64> {
        let started = Instant::now();
        let last = [self.field.cells(); 2];
        self.painter.change(self.gpu, &self.field, [[0, 0], last]);
        finish(self.gpu)?;
        Ok(millis(started) / 1000.0)
    }

    /// Sets the range of the grid.
    pub fn set_grid(&mut self, range: f64) {
        self.painter.range = range;
    }

    /// Sets the finest level of the tiles, and the pixels an error may cover.
    pub fn set_tiles(&mut self, finest: usize, pixels: f64) {
        self.tiles.finest = finest;
        self.tiles.pixels = pixels;
    }

    /// Bakes the tiles again with the levels from the finest used one on.
    pub fn bake_again(&mut self) -> Result<()> {
        self.bake(true)
    }

    /// Bakes the tiles without skirts: the control of the search for cracks.
    #[cfg(test)]
    pub fn bake_without_skirts(&mut self) -> Result<()> {
        self.bake(false)
    }

    fn bake(&mut self, skirts: bool) -> Result<()> {
        let (finest, pixels) = (self.tiles.finest, self.tiles.pixels);
        self.tiles = Tiles::new(self.gpu, &self.field, finest, skirts, self.jobs)?;
        self.tiles.pixels = pixels;
        Ok(())
    }

    fn paint(&self, way: Way, view: &View, lod: Vec3, score: bool) -> Result<Drawn> {
        let tiles = (way == Way::Tiles).then_some(&self.tiles);
        self.painter
            .paint(self.gpu, &self.field, tiles, (view, lod), score, None)
    }

    /// The distances one way draws.
    fn far(&self, way: Way, view: &View, lod: Vec3) -> Result<Vec<f32>> {
        self.paint(way, view, lod, true)?;
        Ok(distances(&self.painter.read(self.gpu)?))
    }

    /// The shaded picture one way draws, and what it drew.
    pub fn picture(&self, way: Way, view: &View) -> Result<(Vec<u8>, Drawn)> {
        let drawn = self.paint(way, view, view.eye, false)?;
        Ok((self.painter.read(self.gpu)?, drawn))
    }

    /// Scores one way without a reference picture.
    #[cfg(test)]
    pub fn look(&self, way: Way, view: &View, lod: Vec3) -> Result<Score> {
        let far = self.far(way, view, lod)?;
        Ok(score(&self.field, view, &far, None, self.jobs))
    }

    /// Scores one way against the reference picture.
    pub fn look_against(&self, way: Way, view: &View, reference: &[f32]) -> Result<Score> {
        let far = self.far(way, view, view.eye)?;
        Ok(score(&self.field, view, &far, Some(reference), self.jobs))
    }

    /// The error on screen of the worst view, in pixels.
    pub fn worst_error(&self, way: Way, views: &[(String, View)]) -> Result<f64> {
        views.iter().try_fold(0.0_f64, |worst, (_, view)| {
            let far = self.far(way, view, view.eye)?;
            let errors = errors(&self.field, view, &far, self.jobs);
            let sizes = errors.into_iter().filter(|e| !e.is_nan()).map(f32::abs);
            Ok(worst.max(crate::score::quantile(sizes.collect(), 0.999)))
        })
    }

    /// Gives each way the cheapest setting whose worst view stays at or under `target` pixels.
    /// The tiles need every level that may be used ([`Bench::new`]).
    ///
    /// # Errors
    /// `AtlasError::InvalidArgument` if a way cannot reach the target.
    pub fn calibrate(&mut self, views: &[(String, View)], target: f64) -> Result<Settings> {
        let refused = |way| AtlasError::InvalidArgument(format!("{way:?} cannot reach {target}"));
        // The grid: the smallest range, never below the one that keeps its edges closed.
        let mut range = least_range(&self.field);
        let mut bad = None;
        while !self.grid_fits(range, views, target)? {
            if range > self.field.cells() as f64 {
                return Err(refused(Way::Grid));
            }
            bad = Some(range);
            range *= 2.0;
        }
        if let Some(mut bad) = bad {
            for _ in 0..SEARCH {
                let middle = (bad * range).sqrt();
                if self.grid_fits(middle, views, target)? {
                    range = middle;
                } else {
                    bad = middle;
                }
            }
        }
        self.set_grid(range);
        // The tiles: the coarsest finest level that can reach the target, then the most pixels.
        let (mut good, mut bad) = (target / 8.0, target * 16.0);
        let mut finest = ERRORS.len() - 1;
        while !self.tiles_fit(finest, good, views, target)? {
            finest = finest.checked_sub(1).ok_or_else(|| refused(Way::Tiles))?;
        }
        for _ in 0..SEARCH {
            let middle = (good * bad).sqrt();
            if self.tiles_fit(finest, middle, views, target)? {
                good = middle;
            } else {
                bad = middle;
            }
        }
        self.set_tiles(finest, good);
        Ok(Settings {
            range,
            finest,
            pixels: good,
        })
    }

    fn grid_fits(&mut self, range: f64, views: &[(String, View)], target: f64) -> Result<bool> {
        self.set_grid(range);
        Ok(self.worst_error(Way::Grid, views)? <= target)
    }

    fn tiles_fit(
        &mut self,
        finest: usize,
        pixels: f64,
        views: &[(String, View)],
        target: f64,
    ) -> Result<bool> {
        self.set_tiles(finest, pixels);
        Ok(self.worst_error(Way::Tiles, views)? <= target)
    }

    /// Draws a view `repeats` times in turn both ways and returns the times of each.
    pub fn time(&self, view: &View, repeats: usize) -> Result<[Times; 2]> {
        let timer = if self.gpu.supports_timestamps() {
            Some(self.gpu.create_timer(1)?)
        } else {
            None
        };
        let mut all = [[Vec::new(), Vec::new()], [Vec::new(), Vec::new()]];
        // The first two pictures warm up.
        for repeat in 0..repeats + 2 {
            for (way, [on_card, on_cpu]) in Way::BOTH.into_iter().zip(&mut all) {
                let tiles = (way == Way::Tiles).then_some(&self.tiles);
                let started = Instant::now();
                let eye = (view, view.eye);
                let timer = timer.as_ref();
                let drawn = self
                    .painter
                    .paint(self.gpu, &self.field, tiles, eye, false, timer)?;
                let took = if let Some(timer) = timer {
                    self.gpu.read_timer(timer, 1)?[0]
                } else {
                    finish(self.gpu)?;
                    millis(started)
                };
                if repeat >= 2 {
                    on_card.push(took);
                    on_cpu.push(drawn.cpu.as_secs_f64() * 1000.0);
                }
            }
        }
        Ok(all.map(|[on_card, on_cpu]| Times {
            gpu: fastest_and_median(on_card),
            cpu: fastest_and_median(on_cpu),
        }))
    }

    /// Walks `steps` steps and looks for cracks, and for ground that moves when only the levels
    /// change: the same view with the levels of the step before.
    pub fn walk(&self, way: Way, steps: usize, size: (u32, u32)) -> Result<Walk> {
        let mut seen = Walk::default();
        for step in 1..=steps {
            let view = walk(&self.field, step, size);
            let before = walk(&self.field, step - 1, size).eye;
            let now = self.far(way, &view, view.eye)?;
            seen.cracks += score(&self.field, &view, &now, None, self.jobs).cracks;
            let old = self.far(way, &view, before)?;
            let [now, old] = [now, old].map(|far| errors(&self.field, &view, &far, self.jobs));
            let jumps = now.iter().zip(&old).map(|(a, b)| (a - b).abs());
            let jumps: Vec<f32> = jumps.filter(|j| !j.is_nan()).collect();
            let popped = jumps.iter().filter(|j| **j > 0.5).count();
            seen.popped = seen.popped.max(popped);
            seen.pop = seen.pop.max(crate::score::quantile(jumps, 0.999));
        }
        Ok(seen)
    }

    /// Presses `count` craters into the ground in front of the view and returns, for each way,
    /// the milliseconds from the change to its finished picture: fastest and median.
    pub fn craters(&mut self, view: &View, count: usize) -> Result<[[f64; 2]; 2]> {
        let mut all = [Vec::new(), Vec::new()];
        for i in 0..count {
            let far = 20.0 + 25.0 * i as f64;
            let at = view.eye + view.forward * far;
            let started = Instant::now();
            let changed = self.field.crater([at.x as usize, at.z as usize], 8, 3.0);
            let shared = millis(started);
            for (way, times) in Way::BOTH.into_iter().zip(&mut all) {
                let started = Instant::now();
                match way {
                    Way::Grid => self.painter.change(self.gpu, &self.field, changed),
                    Way::Tiles => {
                        self.tiles.change(self.gpu, &self.field, changed, self.jobs);
                    }
                }
                self.paint(way, view, view.eye, false)?;
                finish(self.gpu)?;
                times.push(shared + millis(started));
            }
        }
        Ok(all.map(fastest_and_median))
    }
}

/// Milliseconds since `started`.
pub fn millis(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

fn fastest_and_median(mut times: Vec<f64>) -> [f64; 2] {
    times.sort_by(f64::total_cmp);
    match times.first() {
        Some(fastest) => [*fastest, times[times.len() / 2]],
        None => [0.0; 2],
    }
}
