//! Reachability regions: the connected parts of a grid's open cells, so a query between two
//! regions is answered "unreachable" without a search.
//!
//! They are kept by tiles of [`TILE`] cells a side (NAV-11). A tile has labels of its own, made
//! by a flood fill that stays inside it, and the pairs of labels that meet over its borders;
//! the labels of all the tiles are then joined into regions. A change of the grid fills only the
//! tiles it touches again; the join that follows goes over labels, about one a tile, not cells.

use atlas_jobs::JobSystem;

use crate::grid::{each, Cell, NavGrid, Patch, BLOCKED, TILE};

/// The label of a blocked cell.
const NONE: u16 = u16::MAX; // fixed: a tile has 1024 cells, so at most as many labels

/// The steps towards the next column and the next row, as bits of the links of a cell.
const RIGHT: u8 = 0b1; // fixed: the first entry of STEPS
const BELOW: u8 = 0b100; // fixed: the third entry of STEPS

/// The labels of one tile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Tile {
    /// The label of each cell, row after row of the tile.
    labels: Vec<u16>,
    count: u32,
    /// The labels that meet the tile in the next column, and the labels they meet there.
    right: Vec<(u16, u16)>,
    /// The same with the tile in the next row.
    below: Vec<(u16, u16)>,
}

impl Tile {
    /// A flood fill over the open cells of one tile. Labels follow the order of its cells.
    fn fill(grid: &NavGrid, patch: Patch) -> Self {
        let mut labels = vec![NONE; patch.width as usize * patch.height as usize];
        let mut stack: Vec<Cell> = Vec::new();
        let mut count = 0;
        for seed in patch.cells() {
            if labels[patch.index(seed)] != NONE || is_blocked(grid, seed) {
                continue;
            }
            let label = count as u16;
            labels[patch.index(seed)] = label;
            stack.push(seed);
            while let Some(cell) = stack.pop() {
                let links = grid.links(index(grid, cell));
                // The four sides are the first entries of STEPS.
                for step in (0..4).filter(|step| links & (1 << step) != 0) {
                    let Some(next) = patch.neighbour(cell, step) else {
                        continue;
                    };
                    let at = patch.index(next);
                    if labels[at] == NONE && !is_blocked(grid, next) {
                        labels[at] = label;
                        stack.push(next);
                    }
                }
            }
            count += 1;
        }
        Self {
            labels,
            count,
            ..Self::default()
        }
    }
}

fn index(grid: &NavGrid, cell: Cell) -> u32 {
    cell.z * grid.width() + cell.x
}

fn is_blocked(grid: &NavGrid, cell: Cell) -> bool {
    grid.costs()[index(grid, cell) as usize] == BLOCKED
}

/// The region of every cell of one grid.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Regions {
    width: u32,
    height: u32,
    tiles: Vec<Tile>,
    /// The number of labels in the tiles before each.
    firsts: Vec<u32>,
    /// The region of each label, tile after tile.
    of_label: Vec<u32>,
    count: u32,
}

impl Regions {
    pub(crate) fn empty() -> Self {
        Self::default()
    }

    /// The regions of a grid: its open cells joined with the four side neighbours a step joins.
    /// Under the corner rule a diagonal step needs both side cells open (and in a baked grid the
    /// side steps around it), so these are exactly the cells a path can join, also over the
    /// corner of two tiles. The number of a region is that of its first cell in the order of the
    /// tiles (the region of the first open cell is 0), so the same grid gives the same numbers.
    #[must_use]
    pub fn build(grid: &NavGrid) -> Self {
        let mut regions = Self::empty();
        regions.fill(None, grid, &Patch::whole(grid).tiles(grid.width()));
        regions
    }

    /// Fills the tiles `touched` (in rising order) again and joins all of them.
    pub(crate) fn fill(&mut self, jobs: Option<&JobSystem>, grid: &NavGrid, touched: &[u32]) {
        (self.width, self.height) = (grid.width(), grid.height());
        let across = self.width.div_ceil(TILE);
        let tiles = across as usize * self.height.div_ceil(TILE) as usize;
        self.tiles.resize_with(tiles, Tile::default);
        let mut filled: Vec<(u32, Tile)> = touched.iter().map(|&t| (t, Tile::default())).collect();
        each(jobs, &mut filled, |(tile, labels)| {
            *labels = Tile::fill(grid, Patch::tile(grid, *tile));
        });
        for (tile, labels) in filled {
            self.tiles[tile as usize] = labels;
        }
        // A tile holds the pairs of its right and lower borders, so those of the tiles before
        // it and above it are found again with it.
        let mut borders: Vec<u32> = Vec::with_capacity(3 * touched.len());
        for &tile in touched {
            borders.push(tile);
            borders.extend((tile % across > 0).then(|| tile - 1));
            borders.extend(tile.checked_sub(across));
        }
        borders.sort_unstable();
        borders.dedup();
        for tile in borders {
            self.meet(grid, tile, across);
        }
        self.join(across);
    }

    /// Finds the pairs of labels that meet over the right and the lower border of `tile`.
    fn meet(&mut self, grid: &NavGrid, tile: u32, across: u32) {
        let patch = Patch::tile(grid, tile);
        let (x, z) = (
            patch.from.x + patch.width - 1,
            patch.from.z + patch.height - 1,
        );
        let pairs = |cells: &mut dyn Iterator<Item = Cell>, step: u8, other: u32| {
            let mut pairs: Vec<(u16, u16)> = Vec::new();
            for cell in cells {
                let over = if step == RIGHT {
                    Cell::new(cell.x + 1, cell.z)
                } else {
                    Cell::new(cell.x, cell.z + 1)
                };
                let here = self.tiles[tile as usize].labels[patch.index(cell)];
                let there = self.tiles[other as usize].labels[Patch::tile(grid, other).index(over)];
                let open = grid.links(index(grid, cell)) & step != 0;
                if open && here != NONE && there != NONE && pairs.last() != Some(&(here, there)) {
                    pairs.push((here, there));
                }
            }
            pairs
        };
        let right = if x + 1 < self.width {
            let mut column = (patch.from.z..=z).map(|z| Cell::new(x, z));
            pairs(&mut column, RIGHT, tile + 1)
        } else {
            Vec::new()
        };
        let below = if z + 1 < self.height {
            let mut row = (patch.from.x..=x).map(|x| Cell::new(x, z));
            pairs(&mut row, BELOW, tile + across)
        } else {
            Vec::new()
        };
        let own = &mut self.tiles[tile as usize];
        (own.right, own.below) = (right, below);
    }

    /// Joins the labels of all tiles into regions, always towards the lower label, and numbers
    /// them in that order.
    fn join(&mut self, across: u32) {
        self.firsts.clear();
        let mut labels = 0;
        for tile in &self.tiles {
            self.firsts.push(labels);
            labels += tile.count;
        }
        let mut parents: Vec<u32> = (0..labels).collect();
        for (at, tile) in self.tiles.iter().enumerate() {
            let sides = [(&tile.right, at + 1), (&tile.below, at + across as usize)];
            for (pairs, other) in sides {
                for &(here, there) in pairs {
                    let a = root(&mut parents, self.firsts[at] + u32::from(here));
                    let b = root(&mut parents, self.firsts[other] + u32::from(there));
                    parents[a.max(b) as usize] = a.min(b);
                }
            }
        }
        self.count = 0;
        self.of_label.clear();
        for label in 0..labels {
            let first = root(&mut parents, label);
            if first == label {
                self.of_label.push(self.count);
                self.count += 1;
            } else {
                // The root is a lower label, so it has its number.
                self.of_label.push(self.of_label[first as usize]);
            }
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
        let across = self.width.div_ceil(TILE);
        let at = (cell.z / TILE * across + cell.x / TILE) as usize;
        let column = cell.x / TILE * TILE;
        let wide = TILE.min(self.width - column);
        let label = self.tiles[at].labels[(cell.z % TILE * wide + cell.x - column) as usize];
        (label != NONE).then(|| self.of_label[(self.firsts[at] + u32::from(label)) as usize])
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

/// The lowest label joined with `label`; the way there is made shorter.
fn root(parents: &mut [u32], mut label: u32) -> u32 {
    while parents[label as usize] != label {
        let above = parents[parents[label as usize] as usize];
        parents[label as usize] = above;
        label = above;
    }
    label
}
