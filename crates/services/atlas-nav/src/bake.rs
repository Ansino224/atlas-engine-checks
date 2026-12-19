//! The bake of a grid from colliders (NAV-2): where an agent can stand, and between which
//! neighbouring cells it can walk.
//!
//! **A cell** is open when the first surface below the top of the bounds is walkable at the
//! cell's centre and the agent's capsule, grown by its skin, fits there. What the capsule meets
//! only with its lower part may be a step or the foot of a ramp: then the capsule is raised, let
//! down again, and what it comes to rest on must be walkable or the edge of a step it can take
//! (the rule of the character controller of `atlas-physics`).
//!
//! **A step** between two open cells is open when the agent can stand all along it (at points
//! no further apart than its reach) and no rise between two of them is higher than the step
//! height, not counting what the slopes there explain. A diagonal step also needs the four side
//! steps around it, so the regions (which join sides only) are exactly what paths can join.
//!
//! **Open floor** is asked for in blocks first (NAV-10): where the source knows that the agent
//! stands on one level ground all over a block of cells, the cells and the steps between them are
//! open and nothing else is asked. The grid is the one the tests point by point give, bit for bit.
//!
//! Bands of rows are baked in parallel and put together in row order; each cell asks only the
//! source, so the grid is the same at any thread count.

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, SQRT_2};

use atlas_core::{err, Result};
use atlas_jobs::JobSystem;
use atlas_math::{det, Aabb, Real, Vec3};

use crate::errors::BAD_BAKE;
use crate::grid::{cell_center, real, Cell, NavGrid, Patch, MAX_CELLS, STEPS};
use crate::source::{NavCapsule, NavHit, NavSource};

/// Lengths closer than this are the same (m): the capsule is tested this far above its ground,
/// and a step this much over the limit is still taken.
const TOLERANCE: Real = 1e-3; // fixed: above the rounding of f32 metre values, far below a skin
/// The part of a cell by which the bounds may pass a whole number of cells without another one.
const ROUNDING: Real = 1e-6; // fixed: 2.1 / 0.3 is a rounding above 7

/// The cosine between two normals above which they are of the same face (about 1.8 degrees).
const SAME_FACE: f64 = 0.9995; // fixed: above the error of a contact normal of a sweep

/// The cosine of the steepest tread whose edge is a step (about 10 degrees). The controller does
/// not always get over the edge of a steeper one, such as the side of a ramp (measured by the
/// walk test of `atlas-runtime`), so no cell there is open.
const LEVEL: f64 = 0.985; // fixed: the walk test found no tread below it the controller fails on

/// The side of the largest block of cells asked for at once, and the rows of one job.
const BLOCK: u32 = 8; // fixed: the block of the design; a tile of 32 rows is four jobs

/// The side steps baked at each cell, towards the next column and the next row.
const SIDES: [usize; 2] = [0, 2]; // fixed: indices in STEPS; the other two are their mirrors
/// The diagonal steps baked at each cell, towards the next row.
const DIAGONALS: [usize; 2] = [4, 5]; // fixed: indices in STEPS; the other two are their mirrors

/// What is baked and for which agent. The agent's defaults are those of the character
/// controller (`CharacterSettings` of `atlas-physics`), so a path never goes where it cannot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BakeSettings {
    /// The space baked: the grid covers its XZ rectangle from its lowest corner, and the ground
    /// of a cell is the first surface below its top. Put the top under a roof to bake a room.
    pub bounds: Aabb,
    /// The side of a cell (m).
    pub cell_size: Real,
    /// The radius of the agent's capsule (m).
    pub agent_radius: Real,
    /// The height of the agent's capsule, both round ends included (m).
    pub agent_height: Real,
    /// The distance the agent keeps from what it touches (m).
    pub agent_skin: Real,
    /// The steepest slope it walks on (radians from level, below a right angle).
    pub max_slope: Real,
    /// The highest step it takes (m).
    pub step_height: Real,
    /// The collision layers that count (a bit mask).
    pub layers: u32,
}

impl BakeSettings {
    /// The default agent over `bounds`, on every layer.
    #[must_use]
    pub fn new(bounds: Aabb, cell_size: Real) -> Self {
        Self {
            bounds,
            cell_size,
            agent_radius: 0.3,
            agent_height: 1.8,
            agent_skin: 0.02,
            max_slope: FRAC_PI_4 as Real,
            step_height: 0.35,
            layers: u32::MAX,
        }
    }

    /// Checks every value and gives the number of columns and rows.
    fn size(&self) -> Result<(u32, u32)> {
        let (min, max) = (self.bounds.min, self.bounds.max);
        let positive = |v: Real| v.is_finite() && v > 0.0;
        if !positive(self.cell_size) {
            return Err(bad("the cell size is not a finite number above zero"));
        }
        if !(min.is_finite() && max.is_finite() && min.cmplt(max).all()) {
            return Err(bad("the bounds are not finite or are empty"));
        }
        if !positive(self.agent_radius) {
            return Err(bad("the agent's radius is not a finite number above zero"));
        }
        if !self.agent_height.is_finite() || self.agent_height <= 2.0 * self.agent_radius {
            return Err(bad("the agent's height is not above twice its radius"));
        }
        if !positive(self.agent_skin) {
            return Err(bad("the agent's skin is not a finite number above zero"));
        }
        if !self.step_height.is_finite() || self.step_height < 0.0 {
            return Err(bad("the step height is not a finite number from zero up"));
        }
        if !(self.max_slope >= 0.0 && self.max_slope < FRAC_PI_2 as Real) {
            return Err(bad("the steepest slope is not from zero to a right angle"));
        }
        let cells = |length: Real| (length / self.cell_size - ROUNDING).ceil().max(1.0);
        let (width, height) = (cells(max.x - min.x), cells(max.z - min.z));
        if width * height > MAX_CELLS as Real {
            return Err(bad("the bounds hold too many cells"));
        }
        Ok((width as u32, height as u32))
    }

    /// The radius of the agent's capsule grown by its skin.
    fn radius(&self) -> Real {
        self.agent_radius + self.agent_skin
    }

    /// How far from a cell's centre, or from a point of a step, a collider can change it.
    fn reach(&self) -> Real {
        self.radius() + self.agent_skin + TOLERANCE
    }

    /// How far the capsule is raised to pass over a step or the foot of a ramp: a ball rests
    /// this much higher in the foot of the steepest ramp than on the floor.
    fn raise(&self) -> Real {
        let foot = self.radius() / det::cos(wide(self.max_slope)) as Real - self.radius();
        self.step_height.max(foot)
    }

    /// The space over the cells of `block`, as high as the bounds.
    fn space(&self, block: Patch) -> Aabb {
        let corner = |x: u32, z: u32, y: Real| {
            let (x, z) = (real(x) * self.cell_size, real(z) * self.cell_size);
            Vec3::new(self.bounds.min.x + x, y, self.bounds.min.z + z)
        };
        let (from, bounds) = (block.from, &self.bounds);
        let (x, z) = (from.x + block.width, from.z + block.height);
        Aabb::new(
            corner(from.x, from.z, bounds.min.y),
            corner(x, z, bounds.max.y),
        )
    }
}

fn bad(reason: &str) -> atlas_core::AtlasError {
    err!(BAD_BAKE, reason = reason)
}

/// Bakes the grid of `settings` from the colliders of `source`. Open cells cost 1.
///
/// # Errors
/// `ATL-NAV-0004` naming the bad setting; the error of a query of `source`.
pub fn bake(jobs: &JobSystem, source: &dyn NavSource, settings: &BakeSettings) -> Result<NavGrid> {
    let (width, height) = settings.size()?;
    let whole = Patch {
        from: Cell::new(0, 0),
        width,
        height,
    };
    let (heights, links) = Baker::new(source, *settings).patch(jobs, whole)?;
    Ok(NavGrid::baked(jobs, *settings, whole, &heights, links))
}

/// The cells of `grid` a change inside `area` can have changed; `None` when it is out of reach.
fn touched(grid: &NavGrid, settings: &BakeSettings, area: Aabb) -> Option<Patch> {
    // What stands within the capsule's reach of a cell, or of a step from it, can change it;
    // past a step's end is the next cell, hence one cell more on each side.
    let far = settings.reach();
    let cells = |min: Real, max: Real, count: u32| {
        let first = ((min - far) / settings.cell_size).floor() - 1.0;
        let last = ((max + far) / settings.cell_size).floor() + 1.0;
        let end = (last + 1.0).clamp(0.0, real(count)) as u32;
        (first.clamp(0.0, real(count)) as u32, end)
    };
    let (low, high) = (area.min - grid.origin(), area.max - grid.origin());
    let (x0, x1) = cells(low.x, high.x, grid.width());
    let (z0, z1) = cells(low.z, high.z, grid.height());
    (x0 < x1 && z0 < z1).then(|| Patch {
        from: Cell::new(x0, z0),
        width: x1 - x0,
        height: z1 - z0,
    })
}

/// The settings `grid` was baked with, once the area of a change is checked.
fn settings_for(grid: &NavGrid, area: Aabb) -> Result<BakeSettings> {
    let Some(settings) = grid.bake_settings().copied() else {
        return Err(bad("the grid was not baked from colliders"));
    };
    if !(area.min.is_finite() && area.max.is_finite()) {
        return Err(bad("the area is not finite"));
    }
    Ok(settings)
}

/// The space in which a [`rebake`] of `area` asks its source: what does not touch it changes
/// nothing, so the source may leave it out. `None` when the area is too far from the grid to
/// change it.
///
/// # Errors
/// `ATL-NAV-0004` when the grid was not baked or the area is not finite.
pub fn rebake_reach(grid: &NavGrid, area: Aabb) -> Result<Option<Aabb>> {
    let settings = settings_for(grid, area)?;
    Ok(touched(grid, &settings, area).map(|patch| {
        let cells = settings.space(patch);
        let reach = Vec3::splat(settings.reach());
        let head = settings.agent_height + settings.raise();
        Aabb::new(cells.min - reach, cells.max + reach + Vec3::Y * head)
    }))
}

/// Bakes again what a change inside `area` can have changed, with the settings `grid` was baked
/// with: the grid is then the one a full [`bake`] gives. `area` holds the old and the new place
/// of what changed (two calls do as well); its height does not count. Only the tiles
/// of the grid it touches have their regions and hashes made again.
///
/// # Errors
/// `ATL-NAV-0004` when the grid was not baked or the area is not finite; the error of a query
/// of `source`. The grid is then as it was.
pub fn rebake(
    jobs: &JobSystem,
    grid: &mut NavGrid,
    source: &dyn NavSource,
    area: Aabb,
) -> Result<()> {
    let settings = settings_for(grid, area)?;
    let Some(patch) = touched(grid, &settings, area) else {
        return Ok(());
    };
    let (heights, links) = Baker::new(source, settings).patch(jobs, patch)?;
    grid.replace(jobs, patch, &heights, &links);
    Ok(())
}

/// Where the agent stands at a point.
#[derive(Clone, Copy, Debug)]
struct Ground {
    /// The point of the ground.
    at: Vec3,
    /// Its normal (its Y is above zero: the ground is walkable).
    normal: Vec3,
}

impl Ground {
    /// How much the plane of the ground rises over `way`.
    fn rise(&self, way: Vec3) -> Real {
        -(self.normal.x * way.x + self.normal.z * way.z) / self.normal.y
    }
}

/// The agent on a source.
struct Baker<'a> {
    source: &'a dyn NavSource,
    settings: BakeSettings,
    /// The agent's capsule grown by its skin.
    capsule: NavCapsule,
    cos_slope: f64,
    /// How far the capsule is raised to pass over a step or the foot of a ramp.
    raise: Real,
}

impl<'a> Baker<'a> {
    fn new(source: &'a dyn NavSource, settings: BakeSettings) -> Self {
        Self {
            source,
            settings,
            capsule: NavCapsule {
                half_height: 0.5 * settings.agent_height - settings.agent_radius,
                radius: settings.radius(),
            },
            cos_slope: det::cos(wide(settings.max_slope)),
            raise: settings.raise(),
        }
    }

    /// The level ground of each cell that stands in a block the source knows; `None` is left
    /// to the tests point by point.
    fn levels(&self, jobs: &JobSystem, patch: Patch) -> Result<Vec<Option<Real>>> {
        bands(jobs, patch, |band| {
            let mut out = vec![None; band.width as usize * band.height as usize];
            self.level(band, band, BLOCK, &mut out)?;
            Ok(out)
        })
    }

    /// Asks for the blocks of `size` cells in `part` of `band`, and for the quarters of those
    /// the source does not know, down to one cell.
    fn level(&self, band: Patch, part: Patch, size: u32, out: &mut [Option<Real>]) -> Result<()> {
        for block in part.blocks(size) {
            // The bounds of a cell and the rounding of a point on them.
            let mut area = self.settings.space(block);
            let slack = Vec3::new(TOLERANCE, 0.0, TOLERANCE);
            (area.min, area.max) = (area.min - slack, area.max + slack);
            let known = self
                .source
                .level_ground(area, self.capsule, self.settings.layers)?;
            if known.is_some() {
                for cell in block.cells() {
                    out[band.index(cell)] = known;
                }
            } else if size > 1 {
                self.level(band, block, size / 2, out)?;
            }
        }
        Ok(())
    }

    /// The ground heights (`None` is blocked) and the open steps inside `patch` of its cells.
    fn patch(&self, jobs: &JobSystem, patch: Patch) -> Result<(Vec<Option<Real>>, Vec<u8>)> {
        let levels = self.levels(jobs, patch)?;
        let grounds = rows(jobs, patch, |cell| {
            let at = cell_center(self.settings.bounds.min, self.settings.cell_size, cell);
            match levels[patch.index(cell)] {
                Some(y) => Ok(Some(Ground {
                    at: Vec3::new(at.x, y, at.z),
                    normal: Vec3::Y,
                })),
                None => self.stand(at.x, at.z),
            }
        })?;
        let walk = |cell: Cell, step: usize| -> Result<u8> {
            let Some(next) = patch.neighbour(cell, step) else {
                return Ok(0);
            };
            // Every point of the step is over one of the two cells, or on the corner they share.
            let level = levels[patch.index(cell)];
            if level.is_some() && level == levels[patch.index(next)] {
                return Ok(1 << step);
            }
            match (grounds[patch.index(cell)], grounds[patch.index(next)]) {
                (Some(a), Some(b)) => Ok(u8::from(self.walks(a, b, step)?) << step),
                _ => Ok(0),
            }
        };
        let mut links = vec![0_u8; grounds.len()];
        let sides = rows(jobs, patch, |cell| {
            Ok(walk(cell, SIDES[0])? | walk(cell, SIDES[1])?)
        })?;
        patch.join(&mut links, &sides, &SIDES);
        let around = &links;
        let diagonals = rows(jobs, patch, |cell| {
            let mut open = 0;
            for step in DIAGONALS {
                // The cell's two sides towards the corner, and those of the cell across it.
                let (dx, dz) = STEPS[step];
                let cornered = patch.neighbour(cell, step).is_some_and(|next| {
                    let near = bit(dx, 0) | bit(0, dz);
                    let across = bit(-dx, 0) | bit(0, -dz);
                    around[patch.index(cell)] & near == near
                        && around[patch.index(next)] & across == across
                });
                if cornered {
                    open |= walk(cell, step)?;
                }
            }
            Ok(open)
        })?;
        patch.join(&mut links, &diagonals, &DIAGONALS);
        let heights = grounds.iter().map(|g| g.map(|g| g.at.y)).collect();
        Ok((heights, links))
    }

    fn walkable(&self, normal: Vec3) -> bool {
        wide(normal.y) >= self.cos_slope
    }

    /// The ground at a place when the agent can stand there.
    fn stand(&self, x: Real, z: Real) -> Result<Option<Ground>> {
        let settings = &self.settings;
        let (top, low) = (settings.bounds.max.y, settings.bounds.min.y);
        let sky = Vec3::new(x, top, z);
        let hit = self.source.ray_down(sky, top - low, settings.layers)?;
        // At distance 0 the ray started inside something.
        let Some(hit) = hit.filter(|h| h.distance > 0.0 && self.walkable(h.normal)) else {
            return Ok(None);
        };
        let ground = Ground {
            at: Vec3::new(x, hit.point.y, z),
            normal: hit.normal,
        };
        // On a slope the round end rests higher than the ground below its centre.
        let radius = self.capsule.radius;
        let bottom = ground.at.y + radius / ground.normal.y - radius + TOLERANCE;
        let center = |bottom: Real| Vec3::new(x, bottom + radius + self.capsule.half_height, z);
        if !self.overlaps(center(bottom))? {
            return Ok(Some(ground));
        }
        let raised = center(bottom + self.raise);
        if self.overlaps(raised)? {
            return Ok(None);
        }
        let far = self.raise + TOLERANCE;
        let rest = self
            .source
            .capsule_down(self.capsule, raised, far, settings.layers)?;
        let stands = match rest {
            Some(rest) => self.rests(&ground, &rest)?,
            None => false,
        };
        Ok(stands.then_some(ground))
    }

    fn overlaps(&self, at: Vec3) -> Result<bool> {
        self.source
            .capsule_overlaps(self.capsule, at, self.settings.layers)
    }

    /// Whether the agent over `ground` may come to rest on `hit`. The surface just past the
    /// contact (a ray, as the character controller looks for the tread of a step) must be
    /// walkable, and be either the face of a ramp whose foot is beside the agent (it passes no
    /// higher than the ground under it) or a level tread at most a step above that ground.
    fn rests(&self, ground: &Ground, hit: &NavHit) -> Result<bool> {
        let (step, skin) = (self.settings.step_height, self.settings.agent_skin);
        let lift = self.raise + skin;
        let above = hit.point - hit.normal * skin + Vec3::Y * lift;
        let past = self
            .source
            .ray_down(above, lift + skin, self.settings.layers)?;
        // A walkable surface is at most this much above the contact, a skin past it.
        let near = lift - skin / self.cos_slope as Real;
        let Some(past) =
            past.filter(|p| p.distance > 0.0 && p.distance >= near && self.walkable(p.normal))
        else {
            return Ok(false);
        };
        let face = Ground {
            at: hit.point,
            normal: past.normal,
        };
        let foot = wide(past.normal.dot(hit.normal)) > SAME_FACE
            && hit.point.y + face.rise(ground.at - hit.point) <= ground.at.y + TOLERANCE;
        let tread = wide(past.normal.y) >= LEVEL && hit.point.y - ground.at.y <= step + TOLERANCE;
        Ok(foot || tread)
    }

    /// Whether the agent walks from `a` straight to `b`, the cell `step` away.
    fn walks(&self, a: Ground, b: Ground, step: usize) -> Result<bool> {
        let (dx, dz) = STEPS[step];
        let length = if dx != 0 && dz != 0 { SQRT_2 } else { 1.0 };
        let parts = (self.settings.cell_size * length as Real / self.capsule.radius).ceil();
        let way = b.at - a.at;
        let mut last = a;
        for k in 1..parts as u32 {
            let at = a.at + way * (real(k) / parts);
            let Some(next) = self.stand(at.x, at.z)? else {
                return Ok(false);
            };
            if !self.steps(&last, &next) {
                return Ok(false);
            }
            last = next;
        }
        Ok(self.steps(&last, &b))
    }

    /// Whether the rise from `a` to `b` is a step at most, or the two slopes meet between them
    /// and explain it (a rise with a step on a slope counts whole).
    fn steps(&self, a: &Ground, b: &Ground) -> bool {
        let way = b.at - a.at;
        let (p, q) = (a.rise(way), b.rise(way));
        let bends = way.y >= p.min(q) - TOLERANCE && way.y <= p.max(q) + TOLERANCE;
        bends || way.y.abs() <= self.settings.step_height + TOLERANCE
    }
}

/// The bit of the step `(dx, dz)`.
fn bit(dx: i8, dz: i8) -> u8 {
    STEPS
        .iter()
        .position(|&step| step == (dx, dz))
        .map_or(0, |k| 1 << k)
}

/// A `Real` of either precision as an `f64` (widening `f32` is exact).
fn wide<T: Into<f64>>(value: T) -> f64 {
    value.into()
}

/// `f` of every cell of `patch`, row after row.
fn rows<T: Send>(
    jobs: &JobSystem,
    patch: Patch,
    f: impl Fn(Cell) -> Result<T> + Sync,
) -> Result<Vec<T>> {
    bands(jobs, patch, |band| band.cells().map(&f).collect())
}

/// `f` of the bands of [`BLOCK`] rows of `patch` in parallel, joined in row order; the first
/// error in that order ends it.
fn bands<T: Send>(
    jobs: &JobSystem,
    patch: Patch,
    f: impl Fn(Patch) -> Result<Vec<T>> + Sync,
) -> Result<Vec<T>> {
    let mut out: Vec<(Patch, Result<Vec<T>>)> = (0..patch.height)
        .step_by(BLOCK as usize)
        .map(|z| {
            let band = Patch {
                from: Cell::new(patch.from.x, patch.from.z + z),
                width: patch.width,
                height: BLOCK.min(patch.height - z),
            };
            (band, Ok(Vec::new()))
        })
        .collect();
    jobs.parallel_for_each_mut(&mut out, |(band, done)| *done = f(*band));
    let mut all = Vec::with_capacity(patch.width as usize * patch.height as usize);
    for (_, band) in out {
        all.extend(band?);
    }
    Ok(all)
}
