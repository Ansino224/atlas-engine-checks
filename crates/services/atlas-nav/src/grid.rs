//! The navigation grid: a rectangle of square cells on the world's XZ plane, one integer cost per
//! cell (0 is blocked), and its reachability regions.
//!
//! World positions are `Real` (`f64` by default); a cell is found once, at the boundary, with
//! [`NavGrid::cell_of`]. Everything after that (the search, the regions) is integer.

use atlas_core::{err, Result};
use atlas_math::{Fnv1a64, Real, Vec3};

use crate::errors::{BAD_GRID, OUT_OF_GRID};
use crate::regions::Regions;

/// The largest number of cells a grid may have: every index fits a `u32` and `u32::MAX` stays
/// free as the "no cell" mark.
pub(crate) const MAX_CELLS: u64 = u32::MAX as u64 - 1; // fixed: a cell index is a u32 and u32::MAX means none

/// The cost of a blocked cell.
pub const BLOCKED: u8 = 0; // fixed: the cost scale of the navigation design (0 is blocked)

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
}

/// A grid of square cells with an integer cost each. Immutable once built, so its regions always
/// match its costs.
#[derive(Clone, Debug)]
pub struct NavGrid {
    origin: Vec3,
    cell_size: Real,
    width: u32,
    height: u32,
    costs: Vec<u8>,
    regions: Regions,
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
        let fingerprint = grid_fingerprint(width, height, &costs);
        let mut grid = Self {
            origin,
            cell_size,
            width,
            height,
            costs,
            regions: Regions::empty(),
            fingerprint,
        };
        grid.regions = Regions::build(&grid);
        Ok(grid)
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

    /// A hash of the size and the costs; a resume token carries it so it is not used on another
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
        let inside = |v: Real, n: u32| v >= 0.0 && v < Real::from(n);
        (inside(x, self.width) && inside(z, self.height)).then(|| Cell::new(x as u32, z as u32))
    }

    /// The centre of a cell on the grid's plane (the origin's Y). Any cell gives a position,
    /// also one outside the grid.
    #[must_use]
    pub fn center_of(&self, cell: Cell) -> Vec3 {
        let half = 0.5;
        Vec3::new(
            self.origin.x + (Real::from(cell.x) + half) * self.cell_size,
            self.origin.y,
            self.origin.z + (Real::from(cell.z) + half) * self.cell_size,
        )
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

fn grid_fingerprint(width: u32, height: u32, costs: &[u8]) -> u64 {
    let mut hasher = Fnv1a64::new();
    hasher.write(&width.to_le_bytes());
    hasher.write(&height.to_le_bytes());
    hasher.write(costs);
    hasher.finish()
}
