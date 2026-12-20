//! A* on a [`NavGrid`] with deterministic ties, a node budget that resumes, and batches.
//!
//! The open list is a binary heap of `(f, h, cell index)`, smallest first: equal `f` expands
//! the lower `h` (the cell nearer the goal), then the lower index. A cell's parent changes only
//! for a strictly cheaper `g`, so the first of two equal ways in expansion order is kept. The
//! heuristic is the octile distance in the base step costs, admissible and consistent because
//! every cell cost is at least 1, so a cell is final when it is first expanded. Nothing in the
//! search depends on a hash map, insertion order or the thread count.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use atlas_core::{err, Result};
use atlas_jobs::JobSystem;

use crate::errors::STALE_RESUME;
use crate::grid::{Cell, NavGrid, BLOCKED};

/// The cost of a straight step into a cell of cost 1.
const STRAIGHT: u64 = 10; // fixed: the integer step costs of the navigation design
/// The cost of a diagonal step into a cell of cost 1.
const DIAGONAL: u64 = 14; // fixed: the integer step costs of the navigation design
/// The parent of the start cell.
const NO_PARENT: u32 = u32::MAX; // fixed: no cell index reaches it
/// Chunks of a batch per worker thread (the split never changes a result, only the balance).
const CHUNKS_PER_THREAD: usize = 4; // fixed: enough chunks to balance queries of unequal length

/// The eight steps: the four sides, then the four diagonals.
const STEPS: [(i8, i8); 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (-1, 1),
    (1, -1),
    (-1, -1),
]; // fixed: the eight neighbours of a cell

/// How much one call may search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueryLimits {
    /// The most nodes one call expands before it returns [`PathResult::Partial`]; at least one
    /// node is expanded per call. `u32::MAX` is no limit.
    pub max_expanded: u32,
}

impl Default for QueryLimits {
    fn default() -> Self {
        Self {
            max_expanded: u32::MAX,
        }
    }
}

/// What a partial search needs to continue: it names the search the scratch holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resume {
    serial: u64,
    from: Cell,
    to: Cell,
}

impl Resume {
    /// The start cell of the search.
    #[must_use]
    pub fn from(&self) -> Cell {
        self.from
    }

    /// The goal cell of the search.
    #[must_use]
    pub fn to(&self) -> Cell {
        self.to
    }
}

/// The answer to a path query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathResult {
    /// The cheapest path, from the start cell to the goal cell, both included.
    Found(Vec<Cell>),
    /// The node budget ran out: `best` is the path to the expanded cell nearest the goal (by
    /// the heuristic, then the cell index), and [`resume_path`] with `resume` continues.
    Partial {
        /// The path to the expanded cell nearest the goal.
        best: Vec<Cell>,
        /// The token that continues the search.
        resume: Resume,
    },
    /// No path joins the two cells.
    Unreachable,
}

/// One query of a batch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Query {
    /// The start cell.
    pub from: Cell,
    /// The goal cell.
    pub to: Cell,
}

/// The search state of one cell; valid only when `seen` is the scratch's current stamp.
#[derive(Clone, Copy, Debug, Default)]
struct Node {
    g: u64,
    parent: u32,
    seen: u32,
    closed: u32,
}

/// The search the scratch holds between a partial result and its resume.
#[derive(Clone, Copy, Debug)]
struct Active {
    serial: u64,
    fingerprint: u64,
    from: Cell,
    to: Cell,
    to_index: u32,
    /// The expanded cell nearest the goal: `(h, index)`.
    best: (u64, u32),
}

/// The reusable memory of the search: after the first query on a grid, a query allocates only
/// the path it returns. A stamp per search marks which node entries are current, so nothing is
/// cleared between queries.
#[derive(Debug, Default)]
pub struct Scratch {
    nodes: Vec<Node>,
    open: BinaryHeap<Reverse<(u64, u64, u32)>>,
    path: Vec<u32>,
    stamp: u32,
    serial: u64,
    active: Option<Active>,
    expanded: u64,
}

impl Scratch {
    /// An empty scratch; it grows on the first query.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The nodes the last call expanded.
    #[must_use]
    pub fn last_expanded(&self) -> u64 {
        self.expanded
    }

    /// The capacities of the buffers (nodes, open list, path), to check that a query reuses
    /// them.
    #[must_use]
    pub fn capacities(&self) -> [usize; 3] {
        [
            self.nodes.capacity(),
            self.open.capacity(),
            self.path.capacity(),
        ]
    }

    /// Starts a search between two cells already checked to be in the grid.
    fn start(&mut self, grid: &NavGrid, from: Cell, to: Cell, limits: QueryLimits) -> PathResult {
        self.serial += 1;
        self.active = None;
        self.expanded = 0;
        if !grid.regions().same_region(from, to) {
            return PathResult::Unreachable;
        }
        if from == to {
            return PathResult::Found(vec![from]);
        }
        if self.nodes.len() < grid.cell_count() {
            self.nodes.resize(grid.cell_count(), Node::default());
        }
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            // Once in four billion searches: the old marks could look current, so clear them.
            self.nodes.fill(Node::default());
            self.stamp = 1;
        }
        self.open.clear();
        let (from_index, to_index) = (index(grid, from), index(grid, to));
        let h = octile(from, to);
        self.nodes[from_index as usize] = Node {
            g: 0,
            parent: NO_PARENT,
            seen: self.stamp,
            closed: 0,
        };
        self.open.push(Reverse((h, h, from_index)));
        self.active = Some(Active {
            serial: self.serial,
            fingerprint: grid.fingerprint(),
            from,
            to,
            to_index,
            best: (h, from_index),
        });
        self.run(grid, limits)
    }

    /// Expands nodes until the goal, an empty open list or the budget.
    fn run(&mut self, grid: &NavGrid, limits: QueryLimits) -> PathResult {
        let Some(mut active) = self.active else {
            return PathResult::Unreachable;
        };
        let budget = u64::from(limits.max_expanded.max(1));
        let mut done = 0;
        let result = loop {
            let Some(Reverse((f, h, at))) = self.open.pop() else {
                self.active = None;
                break PathResult::Unreachable;
            };
            let node = self.nodes[at as usize];
            if node.closed == self.stamp {
                // An entry left behind by a cheaper one: that one had the lower f, so it was
                // expanded first.
                continue;
            }
            if at == active.to_index {
                self.active = None;
                break PathResult::Found(self.path_to(grid, at));
            }
            if done == budget {
                self.open.push(Reverse((f, h, at)));
                self.active = Some(active);
                let resume = Resume {
                    serial: active.serial,
                    from: active.from,
                    to: active.to,
                };
                let best = self.path_to(grid, active.best.1);
                break PathResult::Partial { best, resume };
            }
            self.nodes[at as usize].closed = self.stamp;
            done += 1;
            if (h, at) < active.best {
                active.best = (h, at);
            }
            self.expand(grid, at, node.g, active.to);
        };
        self.expanded = done;
        result
    }

    /// Relaxes the neighbours of an expanded cell.
    fn expand(&mut self, grid: &NavGrid, at: u32, g: u64, to: Cell) {
        let (width, height) = (grid.width(), grid.height());
        let costs = grid.costs();
        let cell = grid.cell_at(at);
        let open = |x: u32, z: u32| costs[(z * width + x) as usize] != BLOCKED;
        for (dx, dz) in STEPS {
            let (Some(x), Some(z)) = (
                cell.x.checked_add_signed(i32::from(dx)),
                cell.z.checked_add_signed(i32::from(dz)),
            ) else {
                continue;
            };
            if x >= width || z >= height || !open(x, z) {
                continue;
            }
            let diagonal = dx != 0 && dz != 0;
            if diagonal && !(open(x, cell.z) && open(cell.x, z)) {
                continue; // a diagonal never cuts a blocked corner
            }
            let next = z * width + x;
            let base = if diagonal { DIAGONAL } else { STRAIGHT };
            let ng = g + base * u64::from(costs[next as usize]);
            let node = &mut self.nodes[next as usize];
            if node.seen == self.stamp && (node.closed == self.stamp || ng >= node.g) {
                continue;
            }
            *node = Node {
                g: ng,
                parent: at,
                seen: self.stamp,
                closed: 0,
            };
            let h = octile(Cell::new(x, z), to);
            self.open.push(Reverse((ng + h, h, next)));
        }
    }

    /// The path from the start to a reached cell, through the parents.
    fn path_to(&mut self, grid: &NavGrid, end: u32) -> Vec<Cell> {
        self.path.clear();
        let mut at = end;
        while at != NO_PARENT {
            self.path.push(at);
            at = self.nodes[at as usize].parent;
        }
        self.path.iter().rev().map(|&i| grid.cell_at(i)).collect()
    }
}

/// The integer octile distance in base step costs.
fn octile(a: Cell, b: Cell) -> u64 {
    let dx = u64::from(a.x.abs_diff(b.x));
    let dz = u64::from(a.z.abs_diff(b.z));
    let (low, high) = if dx < dz { (dx, dz) } else { (dz, dx) };
    DIAGONAL * low + STRAIGHT * (high - low)
}

/// The index of a cell already checked to be in the grid.
fn index(grid: &NavGrid, cell: Cell) -> u32 {
    cell.z * grid.width() + cell.x
}

/// The cheapest path from `from` to `to`. Two cells in different regions (or a blocked one)
/// are answered [`PathResult::Unreachable`] without a search. A new query drops the partial
/// search the scratch held.
///
/// # Errors
/// `ATL-NAV-0002` when a cell is outside the grid.
pub fn find_path(
    grid: &NavGrid,
    from: Cell,
    to: Cell,
    limits: &QueryLimits,
    scratch: &mut Scratch,
) -> Result<PathResult> {
    grid.checked_index(from)?;
    grid.checked_index(to)?;
    Ok(scratch.start(grid, from, to, *limits))
}

/// Continues a partial search with a new budget. The search goes on exactly where it stopped,
/// so the final path is the one an unlimited query gives.
///
/// # Errors
/// `ATL-NAV-0003` when the token is not the search the scratch holds, or the grid is not the
/// one it started on.
pub fn resume_path(
    grid: &NavGrid,
    resume: &Resume,
    limits: &QueryLimits,
    scratch: &mut Scratch,
) -> Result<PathResult> {
    // The serial names one start, and the scratch keeps the fingerprint of that start's grid.
    let held = scratch.active.is_some_and(|active| {
        active.serial == resume.serial && active.fingerprint == grid.fingerprint()
    });
    if !held {
        return Err(err!(STALE_RESUME));
    }
    Ok(scratch.run(grid, *limits))
}

/// Runs the queries on the job system, each with the same limits; the results are in query
/// order and the same with any number of threads (every query is independent and the search
/// is deterministic). A partial result cannot be resumed: its scratch belongs to the batch.
///
/// # Errors
/// `ATL-NAV-0002` when a cell of a query is outside the grid (the first such query).
pub fn find_paths_batch(
    jobs: &JobSystem,
    grid: &NavGrid,
    queries: &[Query],
    limits: &QueryLimits,
) -> Result<Vec<PathResult>> {
    for query in queries {
        grid.checked_index(query.from)?;
        grid.checked_index(query.to)?;
    }
    if queries.is_empty() {
        return Ok(Vec::new());
    }
    let chunk_count = (jobs.threads() * CHUNKS_PER_THREAD).clamp(1, queries.len());
    let chunk_len = queries.len().div_ceil(chunk_count);
    let mut chunks: Vec<(&[Query], Vec<PathResult>)> = queries
        .chunks(chunk_len)
        .map(|chunk| (chunk, Vec::with_capacity(chunk.len())))
        .collect();
    jobs.parallel_for_each_mut(&mut chunks, |(chunk, out)| {
        let mut scratch = Scratch::new();
        for query in *chunk {
            out.push(scratch.start(grid, query.from, query.to, *limits));
        }
    });
    Ok(chunks.into_iter().flat_map(|(_, out)| out).collect())
}
