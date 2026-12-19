//! Reachability regions: the connected parts of a grid's open cells, so a query between two
//! regions is answered "unreachable" without a search.

use crate::grid::{Cell, NavGrid, BLOCKED};

/// The region of a blocked cell.
const NONE: u32 = u32::MAX; // fixed: no region index reaches it (a grid has fewer cells)

/// The region of every cell of one grid.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Regions {
    width: u32,
    height: u32,
    of_cell: Vec<u32>,
    count: u32,
}

impl Regions {
    pub(crate) fn empty() -> Self {
        Self::default()
    }

    /// The regions of a grid: a flood fill over the open cells, joining the four side
    /// neighbours a step joins. Under the corner rule a diagonal step needs both side cells open
    /// (and in a baked grid the side steps around it), so these are exactly the cells a path can
    /// join. Labels follow the cell order (the region of the
    /// first open cell is 0), so the same grid gives the same labels.
    #[must_use]
    pub fn build(grid: &NavGrid) -> Self {
        let (width, height) = (grid.width(), grid.height());
        let costs = grid.costs();
        let mut of_cell = vec![NONE; costs.len()];
        let mut stack: Vec<u32> = Vec::new();
        let mut count = 0;
        for seed in 0..costs.len() {
            if costs[seed] == BLOCKED || of_cell[seed] != NONE {
                continue;
            }
            of_cell[seed] = count;
            stack.push(seed as u32);
            while let Some(index) = stack.pop() {
                let (x, z) = (index % width, index / width);
                // The low bits are the four side steps, in the order of `STEPS`.
                let links = grid.links(index);
                let mut visit = |next: u32| {
                    let at = next as usize;
                    if costs[at] != BLOCKED && of_cell[at] == NONE {
                        of_cell[at] = count;
                        stack.push(next);
                    }
                };
                if x > 0 && links & 0b10 != 0 {
                    visit(index - 1);
                }
                if x + 1 < width && links & 0b1 != 0 {
                    visit(index + 1);
                }
                if z > 0 && links & 0b1000 != 0 {
                    visit(index - width);
                }
                if z + 1 < height && links & 0b100 != 0 {
                    visit(index + width);
                }
            }
            count += 1;
        }
        Self {
            width,
            height,
            of_cell,
            count,
        }
    }

    /// The number of regions.
    #[must_use]
    pub fn count(&self) -> u32 {
        self.count
    }

    /// The region of a cell, or `None` for a blocked cell or one outside the grid.
    #[must_use]
    pub fn region_of(&self, cell: Cell) -> Option<u32> {
        if cell.x >= self.width || cell.z >= self.height {
            return None;
        }
        self.of_index(cell.z * self.width + cell.x)
    }

    pub(crate) fn of_index(&self, index: u32) -> Option<u32> {
        self.of_cell
            .get(index as usize)
            .copied()
            .filter(|&region| region != NONE)
    }

    /// Whether a path can join the two cells: both open and in the same region.
    #[must_use]
    pub fn same_region(&self, a: Cell, b: Cell) -> bool {
        match (self.region_of(a), self.region_of(b)) {
            (Some(ra), Some(rb)) => ra == rb,
            _ => false,
        }
    }
}
