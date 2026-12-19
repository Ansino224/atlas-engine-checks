//! The navigation grid: a rectangle of square cells on the world's XZ plane, one integer cost per
//! cell (0 is blocked), and its reachability regions. A grid baked from colliders also has the
//! ground height of each cell and which steps to its neighbours are open.
//!
//! World positions are `Real` (`f64` by default); a cell is found once, at the boundary, with
//! [`NavGrid::cell_of`]. Everything after that (the search, the regions) is integer.

use atlas_core::{err, Result};
use atlas_jobs::JobSystem;
use atlas_math::{Fnv1a64, Real, Vec3};

use crate::bake::BakeSettings;
use crate::errors::{BAD_GRID, OUT_OF_GRID};
use crate::regions::Regions;

/// The largest number of cells a grid may have: every index fits a `u32` and `u32::MAX` stays
/// free as the "no cell" mark.
pub(crate) const MAX_CELLS: u64 = u32::MAX as u64 - 1; // fixed: a cell index is a u32 and u32::MAX means none

/// The cost of a blocked cell.
pub const BLOCKED: u8 = 0; // fixed: the cost scale of the navigation design (0 is blocked)

/// The eight steps: the four sides, then the four diagonals.
pub(crate) const STEPS: [(i8, i8); 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (-1, 1),
    (1, -1),
    (-1, -1),
]; // fixed: the eight neighbours of a cell

/// The side of the tiles (in cells) whose regions and hashes are kept apart.
pub(crate) const TILE: u32 = 32; // fixed: the cluster side of the navigation design (NAV-7)

/// The step back from where `step` leads.
fn back(step: usize) -> usize {
    if step < 4 {
        step ^ 1
    } else {
        11 - step
    }
}

/// One cell of a grid: its column `x` and its row `z` (the world's X and Z axes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cell {
    /// The column, from 0 at the origin along +X.
    pub x: u32,
    /// The row, from 0 at the origin along +Z.
    pub z: u32,
}

impl Cell {
    /// The cell at column `x` and row `z`.
    #[must_use]
    pub const fn new(x: u32, z: u32) -> Self {
        Self { x, z }
    }

    /// The cell one step away, when its column and row are from 0 up.
    fn stepped(self, step: usize) -> Option<Self> {
        let (dx, dz) = STEPS[step];
        Some(Self {
            x: self.x.checked_add_signed(i32::from(dx))?,
            z: self.z.checked_add_signed(i32::from(dz))?,
        })
    }
}

/// A count as a `Real` of either precision.
pub(crate) fn real(n: u32) -> Real {
    f64::from(n) as Real
}

/// The centre of a cell on the plane of the origin.
pub(crate) fn cell_center(origin: Vec3, cell_size: Real, cell: Cell) -> Vec3 {
    let half = 0.5;
    Vec3::new(
        origin.x + (real(cell.x) + half) * cell_size,
        origin.y,
        origin.z + (real(cell.z) + half) * cell_size,
    )
}

/// A rectangle of cells of a grid, indexed row after row on its own.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Patch {
    pub(crate) from: Cell,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl Patch {
    /// All the cells of `grid`.
    pub(crate) fn whole(grid: &NavGrid) -> Self {
        Self {
            from: Cell::new(0, 0),
            width: grid.width,
            height: grid.height,
        }
    }

    /// The cells of one tile of `grid`; the tiles are counted row after row.
    pub(crate) fn tile(grid: &NavGrid, tile: u32) -> Self {
        let across = grid.width.div_ceil(TILE);
        let from = Cell::new(tile % across * TILE, tile / across * TILE);
        Self {
            from,
            width: TILE.min(grid.width - from.x),
            height: TILE.min(grid.height - from.z),
        }
    }

    /// The tiles it touches in a grid of `width` columns, in rising order.
    pub(crate) fn tiles(self, width: u32) -> Vec<u32> {
        let across = width.div_ceil(TILE);
        let columns = self.from.x / TILE..(self.from.x + self.width).div_ceil(TILE);
        let rows = self.from.z / TILE..(self.from.z + self.height).div_ceil(TILE);
        rows.flat_map(|z| columns.clone().map(move |x| z * across + x))
            .collect()
    }

    /// The index in the patch of a grid cell inside it.
    pub(crate) fn index(self, cell: Cell) -> usize {
        ((cell.z - self.from.z) * self.width + cell.x - self.from.x) as usize
    }

    /// The cell one step away, when it is inside the patch.
    pub(crate) fn neighbour(self, cell: Cell, step: usize) -> Option<Cell> {
        cell.stepped(step).filter(|next| {
            let inside = |v: u32, from: u32, n: u32| v >= from && v - from < n;
            inside(next.x, self.from.x, self.width) && inside(next.z, self.from.z, self.height)
        })
    }

    /// Its blocks of `size` cells a side, row after row; those at the far sides are cut short.
    pub(crate) fn blocks(self, size: u32) -> impl Iterator<Item = Self> {
        let starts = move |length: u32| (0..length).step_by(size as usize);
        starts(self.height).flat_map(move |z| {
            starts(self.width).map(move |x| Self {
                from: Cell::new(self.from.x + x, self.from.z + z),
                width: size.min(self.width - x),
                height: size.min(self.height - z),
            })
        })
    }

    pub(crate) fn cells(self) -> impl Iterator<Item = Cell> {
        let columns = self.from.x..self.from.x + self.width;
        let rows = self.from.z..self.from.z + self.height;
        rows.flat_map(move |z| columns.clone().map(move |x| Cell::new(x, z)))
    }

    /// Adds to `links` the `steps` that are set in `open` (one mask per cell) and their way
    /// back.
    pub(crate) fn join(self, links: &mut [u8], open: &[u8], steps: &[usize]) {
        for cell in self.cells() {
            let at = self.index(cell);
            for &step in steps {
                if open[at] & (1 << step) == 0 {
                    continue;
                }
                if let Some(next) = self.neighbour(cell, step) {
                    links[at] |= 1 << step;
                    links[self.index(next)] |= 1 << back(step);
                }
            }
        }
    }
}

/// `f` of each item, in parallel when there are `jobs`.
pub(crate) fn each<T: Send>(jobs: Option<&JobSystem>, items: &mut [T], f: impl Fn(&mut T) + Sync) {
    match jobs {
        Some(jobs) => jobs.parallel_for_each_mut(items, f),
        None => items.iter_mut().for_each(f),
    }
}

/// A grid of square cells with an integer cost each. Only [`rebake`](crate::rebake) changes one
/// once it is built, and it brings the regions and the hashes up to date, so they always match.
#[derive(Clone, Debug)]
pub struct NavGrid {
    origin: Vec3,
    cell_size: Real,
    width: u32,
    height: u32,
    costs: Vec<u8>,
    /// The open steps of each cell, a bit per entry of [`STEPS`]; empty when only the costs
    /// decide (a grid not baked).
    links: Vec<u8>,
    /// The ground height of each cell (the origin's Y where blocked); empty when every cell is
    /// on the origin's plane (a grid not baked).
    heights: Vec<Real>,
    bake: Option<BakeSettings>,
    regions: Regions,
    /// Two hashes a tile: of its costs and open steps, and of its ground heights.
    hashes: Vec<[u64; 2]>,
    fingerprint: u64,
}

impl NavGrid {
    /// A grid whose corner cell `(0, 0)` starts at `origin` (its lowest X and Z), with `width`
    /// columns and `height` rows of `cell_size` each. `costs` holds one cost per cell, row after
    /// row (`index = z * width + x`): 0 is blocked, 1 to 255 multiply the step cost of entering
    /// the cell. Builds the reachability regions too.
    ///
    /// # Errors
    /// `ATL-NAV-0001` when the origin is not finite, the cell size is not a finite number above
    /// zero, the width or height is zero, the grid has more than `u32::MAX - 1` cells, or
    /// `costs` does not hold exactly one cost per cell.
    pub fn from_cells(
        origin: Vec3,
        cell_size: Real,
        width: u32,
        height: u32,
        costs: Vec<u8>,
    ) -> Result<Self> {
        if !origin.is_finite() {
            return Err(err!(BAD_GRID, reason = "the origin is not finite"));
        }
        if !cell_size.is_finite() || cell_size <= 0.0 {
            return Err(err!(
                BAD_GRID,
                reason = "the cell size is not a finite number above zero"
            ));
        }
        if width == 0 || height == 0 {
            return Err(err!(BAD_GRID, reason = "the width or the height is zero"));
        }
        let cells = u64::from(width) * u64::from(height);
        if cells > MAX_CELLS {
            return Err(err!(BAD_GRID, reason = "it has too many cells"));
        }
        if costs.len() as u64 != cells {
            let reason = format!("it has {} costs for {cells} cells", costs.len());
            return Err(err!(BAD_GRID, reason = reason));
        }
        let mut grid = Self {
            origin,
            cell_size,
            width,
            height,
            costs,
            links: Vec::new(),
            heights: Vec::new(),
            bake: None,
            regions: Regions::empty(),
            hashes: Vec::new(),
            fingerprint: 0,
        };
        grid.refresh(None, Patch::whole(&grid));
        Ok(grid)
    }

    /// The grid a bake of the whole rectangle gives.
    pub(crate) fn baked(
        jobs: &JobSystem,
        settings: BakeSettings,
        whole: Patch,
        ground: &[Option<Real>],
        links: Vec<u8>,
    ) -> Self {
        let origin = settings.bounds.min;
        let mut grid = Self {
            origin,
            cell_size: settings.cell_size,
            width: whole.width,
            height: whole.height,
            costs: ground.iter().map(|g| cost_of(*g)).collect(),
            links,
            heights: ground.iter().map(|g| g.unwrap_or(origin.y)).collect(),
            bake: Some(settings),
            regions: Regions::empty(),
            hashes: Vec::new(),
            fingerprint: 0,
        };
        grid.refresh(Some(jobs), whole);
        grid
    }

    /// Puts a patch baked again in place. A step out of the patch stays as it was.
    pub(crate) fn replace(
        &mut self,
        jobs: &JobSystem,
        patch: Patch,
        ground: &[Option<Real>],
        links: &[u8],
    ) {
        for cell in patch.cells() {
            let from = patch.index(cell);
            let at = (cell.z * self.width + cell.x) as usize;
            self.costs[at] = cost_of(ground[from]);
            self.heights[at] = ground[from].unwrap_or(self.origin.y);
            let inside = (0..STEPS.len())
                .filter(|&step| patch.neighbour(cell, step).is_some())
                .fold(0, |mask, step| mask | (1 << step));
            self.links[at] = (self.links[at] & !inside) | links[from];
        }
        self.refresh(Some(jobs), patch);
    }

    /// Makes the regions and the hashes those of the cells, where only those of `changed` are
    /// not what they were.
    fn refresh(&mut self, jobs: Option<&JobSystem>, changed: Patch) {
        let touched = changed.tiles(self.width);
        let mut regions = std::mem::replace(&mut self.regions, Regions::empty());
        regions.fill(jobs, self, &touched);
        self.regions = regions;
        let mut hashes: Vec<(u32, [u64; 2])> = touched.iter().map(|&t| (t, [0; 2])).collect();
        each(jobs, &mut hashes, |(tile, hash)| {
            *hash = self.hash_tile(Patch::tile(self, *tile));
        });
        let tiles = self.width.div_ceil(TILE) as usize * self.height.div_ceil(TILE) as usize;
        self.hashes.resize(tiles, [0; 2]);
        for (tile, hash) in hashes {
            self.hashes[tile as usize] = hash;
        }
        let mut hasher = Fnv1a64::new();
        hasher.write(&self.width.to_le_bytes());
        hasher.write(&self.height.to_le_bytes());
        for [cells, _] in &self.hashes {
            hasher.write(&cells.to_le_bytes());
        }
        self.fingerprint = hasher.finish();
    }

    /// The hash of the costs and the open steps of a tile, and that of its ground heights.
    fn hash_tile(&self, tile: Patch) -> [u64; 2] {
        let (mut cells, mut heights) = (Fnv1a64::new(), Fnv1a64::new());
        for z in tile.from.z..tile.from.z + tile.height {
            let from = (z * self.width + tile.from.x) as usize;
            let row = from..from + tile.width as usize;
            cells.write(&self.costs[row.clone()]);
            // A grid not baked has neither steps nor heights.
            cells.write(self.links.get(row.clone()).unwrap_or_default());
            for height in self.heights.get(row).unwrap_or_default() {
                heights.write(&height.to_le_bytes());
            }
        }
        [cells.finish(), heights.finish()]
    }

    /// The number of columns.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// The number of rows.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The side of a cell in world units.
    #[must_use]
    pub fn cell_size(&self) -> Real {
        self.cell_size
    }

    /// The corner of cell `(0, 0)`.
    #[must_use]
    pub fn origin(&self) -> Vec3 {
        self.origin
    }

    /// The costs, row after row.
    #[must_use]
    pub fn costs(&self) -> &[u8] {
        &self.costs
    }

    /// The reachability regions of this grid.
    #[must_use]
    pub fn regions(&self) -> &Regions {
        &self.regions
    }

    /// What the grid was baked with, or `None` for one built from costs.
    #[must_use]
    pub fn bake_settings(&self) -> Option<&BakeSettings> {
        self.bake.as_ref()
    }

    /// A hash of everything in the grid: its place, size, costs, open steps and ground heights.
    /// The same scene baked with the same settings gives the same hash at any thread count.
    #[must_use]
    pub fn grid_hash(&self) -> u64 {
        let mut hasher = Fnv1a64::new();
        hasher.write(&self.fingerprint.to_le_bytes());
        let place = [self.origin.x, self.origin.y, self.origin.z, self.cell_size];
        for value in place {
            hasher.write(&value.to_le_bytes());
        }
        for [_, heights] in &self.hashes {
            hasher.write(&heights.to_le_bytes());
        }
        hasher.finish()
    }

    /// The open steps of a cell, a bit per entry of [`STEPS`] (all of them when only the costs
    /// decide).
    pub(crate) fn links(&self, index: u32) -> u8 {
        self.links.get(index as usize).copied().unwrap_or(u8::MAX)
    }

    /// The cell one step from a cell of the grid, when a path may take that step: the cell is
    /// open, a diagonal does not cut a blocked corner, and the bake left the step open.
    pub(crate) fn step_from(&self, from: Cell, step: usize) -> Option<Cell> {
        let to = from.stepped(step)?;
        let open = |cell: Cell| self.cost(cell).is_some_and(|cost| cost != BLOCKED);
        let corner = open(Cell::new(to.x, from.z)) && open(Cell::new(from.x, to.z));
        let linked = self.links(from.z * self.width + from.x) & (1 << step) != 0;
        (open(to) && corner && linked).then_some(to)
    }

    /// Whether a path may go from a cell to the neighbour `to` in one step (false for two cells
    /// that are not neighbours).
    #[must_use]
    pub fn is_step_open(&self, from: Cell, to: Cell) -> bool {
        self.cost(from).is_some_and(|cost| cost != BLOCKED)
            && (0..STEPS.len()).any(|step| self.step_from(from, step) == Some(to))
    }

    /// Where an agent stands in an open cell: its centre, at the height of the ground (the
    /// origin's plane for a grid not baked). `None` for a blocked cell or one outside the grid.
    #[must_use]
    pub fn ground_at(&self, cell: Cell) -> Option<Vec3> {
        let index = self.index_of(cell)? as usize;
        let mut at = self.center_of(cell);
        at.y = self.heights.get(index).copied().unwrap_or(at.y);
        (self.costs[index] != BLOCKED).then_some(at)
    }

    /// A hash of the size, the costs and the open steps; a resume token carries it so it is not used on another
    /// grid.
    #[must_use]
    pub fn fingerprint(&self) -> u64 {
        self.fingerprint
    }

    /// The cell under a world position (its Y is ignored), or `None` outside the grid or for a
    /// position that is not finite.
    #[must_use]
    pub fn cell_of(&self, position: Vec3) -> Option<Cell> {
        let x = ((position.x - self.origin.x) / self.cell_size).floor();
        let z = ((position.z - self.origin.z) / self.cell_size).floor();
        let inside = |v: Real, n: u32| v >= 0.0 && v < real(n);
        (inside(x, self.width) && inside(z, self.height)).then(|| Cell::new(x as u32, z as u32))
    }

    /// The cell under `position` (its Y is ignored) when it is open, or the open cell whose
    /// centre is nearest among those at most `reach` columns and rows away; of two as near, the
    /// lower index. An agent
    /// against a wall, or one just outside the grid, is in no open cell but near one.
    #[must_use]
    pub fn nearest_open(&self, position: Vec3, reach: u32) -> Option<Cell> {
        let x = (position.x - self.origin.x) / self.cell_size - 0.5;
        let z = (position.z - self.origin.z) / self.cell_size - 0.5;
        let open = |cell: &Cell| self.cost(*cell) != Some(BLOCKED);
        if let Some(own) = self.cell_of(position).filter(open) {
            return Some(own);
        }
        let near = |v: Real, n: u32| {
            let own = (v + 0.5).floor();
            let first = (own - real(reach)).clamp(0.0, real(n)) as u32;
            first..(own + real(reach) + 1.0).clamp(0.0, real(n)) as u32
        };
        let away = |cell: Cell| {
            let (dx, dz) = (real(cell.x) - x, real(cell.z) - z);
            dx * dx + dz * dz
        };
        near(z, self.height)
            .flat_map(|z| near(x, self.width).map(move |x| Cell::new(x, z)))
            .filter(open)
            .min_by(|a, b| away(*a).total_cmp(&away(*b)))
    }

    /// The centre of a cell on the grid's plane (the origin's Y). Any cell gives a position,
    /// also one outside the grid.
    #[must_use]
    pub fn center_of(&self, cell: Cell) -> Vec3 {
        cell_center(self.origin, self.cell_size, cell)
    }

    /// The cost of a cell (0 is blocked), or `None` outside the grid.
    #[must_use]
    pub fn cost(&self, cell: Cell) -> Option<u8> {
        self.index_of(cell).map(|i| self.costs[i as usize])
    }

    /// The index of a cell (`z * width + x`), or `None` outside the grid.
    #[must_use]
    pub fn index_of(&self, cell: Cell) -> Option<u32> {
        (cell.x < self.width && cell.z < self.height).then(|| cell.z * self.width + cell.x)
    }

    /// The cell of an index. The index must be below `width * height`.
    #[must_use]
    pub fn cell_at(&self, index: u32) -> Cell {
        Cell::new(index % self.width, index / self.width)
    }

    /// The cell's index, or `ATL-NAV-0002` when it is outside the grid.
    pub(crate) fn checked_index(&self, cell: Cell) -> Result<u32> {
        self.index_of(cell).ok_or_else(|| {
            err!(
                OUT_OF_GRID,
                x = cell.x,
                z = cell.z,
                width = self.width,
                height = self.height
            )
        })
    }

    /// The number of cells.
    #[must_use]
    pub fn cell_count(&self) -> usize {
        self.costs.len()
    }
}

/// The cost of a baked cell: 1 with a ground to stand on.
fn cost_of(ground: Option<Real>) -> u8 {
    u8::from(ground.is_some())
}

#[cfg(test)]
#[path = "grid_tests.rs"]
mod tests;
