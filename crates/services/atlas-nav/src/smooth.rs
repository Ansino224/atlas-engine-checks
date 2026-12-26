//! String pulling on the grid (NAV-3): the corners of a path, joined by straight lines an agent
//! can walk.
//!
//! The centres of four neighbouring cells make a square. Where both of its diagonal steps are
//! open (and so the four side steps round it), an agent fits along every line the bake checked
//! there, hence anywhere in the square: what would be in its way inside is nearer to one of
//! those lines than its reach. So a line from one cell centre to another is clear when every
//! square it passes through has both diagonals open. All in whole numbers.

use crate::grid::{Cell, NavGrid};

/// How many cells ahead a corner is looked for: the work is linear in the path, and a straight
/// line longer than this gets a corner that does not turn it.
const LOOK_AHEAD: usize = 64; // fixed: at 0.5 m a cell, a corner every 32 m costs nothing to walk

/// The corners of `path` (cells of a path of `grid`, as [`find_path`](crate::find_path) gives
/// it): the first and the last cell and those between where it must turn. The straight line
/// between two corners crosses no blocked cell and no closed step, and only cells of the cost of
/// the first one, so a way round dear ground stays a way round.
#[must_use]
pub fn smooth_path(grid: &NavGrid, path: &[Cell]) -> Vec<Cell> {
    let mut corners: Vec<Cell> = path.first().copied().into_iter().collect();
    let mut at = 0;
    while at + 1 < path.len() {
        // The next cell is one step of the path away, whatever its cost.
        let ahead = path.iter().enumerate().skip(at + 2).take(LOOK_AHEAD);
        let clear = ahead.take_while(|(_, cell)| is_clear(grid, path[at], **cell));
        at = clear.last().map_or(at + 1, |(index, _)| index);
        corners.push(path[at]);
    }
    corners
}

/// Whether an agent can go straight from the centre of `a` to the centre of `b` over cells of
/// the cost of `a`.
fn is_clear(grid: &NavGrid, a: Cell, b: Cell) -> bool {
    let cost = grid.cost(a);
    let step = |from: Cell, to: Cell| grid.cost(to) == cost && grid.is_step_open(from, to);
    let (dx, dz) = (a.x.abs_diff(b.x), a.z.abs_diff(b.z));
    // The cell `along` steps on the longer axis and `aside` on the other one.
    let wide = dx >= dz;
    let (length, rise) = if wide { (dx, dz) } else { (dz, dx) };
    let cell = |along: u32, aside: u32| {
        let (x, z) = if wide { (along, aside) } else { (aside, along) };
        let on = |from: u32, to: u32, n: u32| if to < from { from - n } else { from + n };
        Cell::new(on(a.x, b.x, x), on(a.z, b.z, z))
    };
    if rise == 0 || rise == length {
        // Along a row or a diagonal: the line is made of steps.
        let on = |n: u32| cell(n, if rise == 0 { 0 } else { n });
        return (0..length).all(|n| step(on(n), on(n + 1)));
    }
    let (run, slope) = (u64::from(length), u64::from(rise));
    (0..length).all(|n| {
        // Between two columns the line passes one square, or two when it crosses a row.
        let low = (u64::from(n) * slope / run) as u32;
        let high = ((u64::from(n) + 1) * slope).div_ceil(run) as u32;
        (low..high).all(|row| {
            step(cell(n, row), cell(n + 1, row + 1))
                && step(cell(n, row + 1), cell(n + 1, row))
                && grid.cost(cell(n, row + 1)) == cost
        })
    })
}
