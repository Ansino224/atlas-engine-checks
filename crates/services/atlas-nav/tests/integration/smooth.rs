//! String pulling on the grid and the open cell nearest a place (NAV-3): a smoothed path
//! crosses only open cells, keeps the ends and the costs, and an agent against a wall has a
//! cell to start from.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_jobs::JobSystem;
use atlas_math::{Aabb, Vec3};
use atlas_nav::{
    bake, find_path, smooth_path, BakeSettings, Cell, NavGrid, PathResult, QueryLimits, Scratch,
};
use proptest::prelude::*;

use crate::fake_source::Fake;

/// A grid from rows of text: `#` is blocked, a digit costs that much.
fn grid_from(rows: &[&str]) -> NavGrid {
    let costs = rows.iter().flat_map(|row| row.bytes());
    let costs = costs.map(|b| if b == b'#' { 0 } else { b - b'0' });
    let (width, height) = (rows[0].len() as u32, rows.len() as u32);
    NavGrid::from_cells(Vec3::ZERO, 1.0, width, height, costs.collect()).unwrap()
}

fn path(grid: &NavGrid, from: Cell, to: Cell) -> Option<Vec<Cell>> {
    match find_path(grid, from, to, &QueryLimits::default(), &mut Scratch::new()).unwrap() {
        PathResult::Found(cells) => Some(cells),
        _ => None,
    }
}

fn smoothed(rows: &[&str], from: (u32, u32), to: (u32, u32)) -> Vec<(u32, u32)> {
    let grid = grid_from(rows);
    let (from, to) = (Cell::new(from.0, from.1), Cell::new(to.0, to.1));
    let cells = smooth_path(&grid, &path(&grid, from, to).unwrap());
    cells.into_iter().map(|c| (c.x, c.z)).collect()
}

/// Whether the segment between two cell centres touches the closed square of `cell`, by the
/// separating axes in whole numbers (twice the coordinates).
fn touches(a: Cell, b: Cell, cell: Cell) -> bool {
    let twice = |v: u32| 2 * i64::from(v);
    let (ax, az) = (twice(a.x) - twice(cell.x), twice(a.z) - twice(cell.z));
    let (bx, bz) = (twice(b.x) - twice(cell.x), twice(b.z) - twice(cell.z));
    if ax.min(bx) > 1 || ax.max(bx) < -1 || az.min(bz) > 1 || az.max(bz) < -1 {
        return false;
    }
    let (dx, dz) = (bx - ax, bz - az);
    (dx * az - dz * ax).abs() <= dx.abs() + dz.abs()
}

#[test]
fn open_ground_is_one_straight_line() {
    let rows = ["1111111"; 4];
    assert_eq!(smoothed(&rows, (0, 0), (6, 3)), [(0, 0), (6, 3)]);
    assert_eq!(smoothed(&rows, (6, 1), (0, 1)), [(6, 1), (0, 1)]);
    assert_eq!(smoothed(&rows, (2, 2), (2, 2)), [(2, 2)]);
    assert_eq!(smooth_path(&grid_from(&rows), &[]), []);
}

#[test]
fn a_wall_leaves_a_corner_at_its_end() {
    let rows = ["1111111", "111#111", "111#111", "111#111"];
    let cells = smoothed(&rows, (0, 3), (6, 3));
    assert_eq!((cells[0], cells[cells.len() - 1]), ((0, 3), (6, 3)));
    // It goes over the end of the wall, and nowhere else does it turn more than it must.
    assert!(
        cells.contains(&(3, 0)) || cells.contains(&(2, 0)),
        "{cells:?}"
    );
    assert!(cells.len() <= 4, "{cells:?}");
}

#[test]
fn a_line_between_rows_needs_both_open() {
    // The line from (0, 0) to (4, 1) runs between the two rows: the block in either is too near.
    let cells = smoothed(&["11111", "11#11"], (0, 0), (4, 1));
    assert!(cells.len() > 2, "{cells:?}");
    let cells = smoothed(&["11111", "11111"], (0, 0), (4, 1));
    assert_eq!(cells, [(0, 0), (4, 1)]);
}

#[test]
fn smoothing_does_not_cut_through_dear_cells() {
    // The cheapest path goes round the middle; the straight line across it would not.
    let rows = ["11111", "19991", "19991", "19991", "11111"];
    let cells = smoothed(&rows, (0, 2), (4, 2));
    assert!(cells.len() > 2, "{cells:?}");
    for corner in &cells {
        let inner = (1..4).contains(&corner.0) && (1..4).contains(&corner.1);
        assert!(!inner, "{cells:?}");
    }
    // Nor along a row, where the line is made of steps.
    assert_eq!(
        smoothed(&["111", "191"], (0, 1), (2, 1)),
        [(0, 1), (1, 0), (2, 1)]
    );
}

#[test]
fn a_long_straight_path_has_few_corners() {
    let grid = NavGrid::from_cells(Vec3::ZERO, 1.0, 1000, 3, vec![1; 3000]).unwrap();
    let cells = path(&grid, Cell::new(0, 0), Cell::new(999, 2)).unwrap();
    assert!(smooth_path(&grid, &cells).len() < 20);
}

#[test]
fn smoothing_never_crosses_a_step_the_bake_closed() {
    // A fence thinner than a cell between two open rows, open at one end.
    let fake = Fake::floor().block([-4.0, 0.0, 0.98], [2.0, 2.0, 1.02]);
    let bounds = Aabb::new(Vec3::new(-4.0, -1.0, -4.0), Vec3::new(4.0, 4.0, 4.0));
    let grid = bake(
        &JobSystem::new(2).unwrap(),
        &fake,
        &BakeSettings::new(bounds, 1.0),
    )
    .unwrap();
    let cell = |x: f64, z: f64| grid.cell_of(Vec3::new(x, 0.0, z)).unwrap();
    let cells = smooth_path(
        &grid,
        &path(&grid, cell(-2.5, -1.5), cell(-2.5, 2.5)).unwrap(),
    );
    // Every leg that changes side does it past the end of the fence.
    let mut crossings = 0;
    for leg in cells.windows(2) {
        let (a, b) = (grid.center_of(leg[0]), grid.center_of(leg[1]));
        if (a.z - 1.0) * (b.z - 1.0) < 0.0 {
            let x = a.x + (b.x - a.x) * (1.0 - a.z) / (b.z - a.z);
            assert!(x > 2.3, "{cells:?}");
            crossings += 1;
        }
    }
    assert!(crossings == 1, "{cells:?}");
}

#[test]
fn smoothing_keeps_off_a_post_that_closes_one_diagonal() {
    // With cells of 2 m a thin post can stand in the way of the falling diagonal of a square
    // and of nothing else there. The straight line from (1, 1) to (5, 3) passes beside it.
    let post = Vec3::new(2.5, 0.0, 1.5);
    let fake = Fake::floor().block([2.48, 0.0, 1.48], [2.52, 2.0, 1.52]);
    let bounds = Aabb::new(Vec3::new(0.0, -1.0, 0.0), Vec3::new(8.0, 4.0, 8.0));
    let jobs = JobSystem::new(1).unwrap();
    let grid = bake(&jobs, &fake, &BakeSettings::new(bounds, 2.0)).unwrap();
    let (from, to) = (Cell::new(0, 0), Cell::new(2, 1));
    let cells = smooth_path(&grid, &path(&grid, from, to).unwrap());
    for leg in cells.windows(2) {
        let (a, b) = (grid.center_of(leg[0]), grid.center_of(leg[1]));
        let (way, off) = (b - a, post - a);
        let away = (way.x * off.z - way.z * off.x).abs() / way.length();
        assert!(away > 0.3, "{away} from the post: {cells:?}");
    }
}

#[test]
fn the_nearest_open_cell_is_found_within_the_reach() {
    let grid = grid_from(&["11111", "1###1", "1###1", "1###1", "11111"]);
    let near = |x: f64, z: f64, reach| {
        let cell = grid.nearest_open(Vec3::new(x, 7.0, z), reach);
        cell.map(|c| (c.x, c.z))
    };
    assert_eq!(near(0.5, 0.5, 0), Some((0, 0)), "open itself");
    assert_eq!(near(1.2, 2.5, 1), Some((0, 2)));
    assert_eq!(near(1.2, 2.5, 0), None, "out of reach");
    assert_eq!(near(2.5, 2.5, 1), None);
    assert_eq!(near(2.5, 2.5, 2), Some((2, 0)), "of equals the lower index");
    assert_eq!(near(-0.4, 2.5, 1), Some((0, 2)), "just outside the grid");
    assert_eq!(near(-3.0, 2.5, 2), None);
    assert_eq!(near(f64::NAN, 2.5, 2), None);
    assert_eq!(near(1.0e300, 2.5, 2), None);
}

fn grids() -> impl Strategy<Value = (NavGrid, Cell, Cell)> {
    (2_u32..14, 2_u32..14).prop_flat_map(|(width, height)| {
        let cells = (width * height) as usize;
        let cost = prop_oneof![1 => Just(0_u8), 4 => Just(1_u8), 1 => 2_u8..4];
        let costs = proptest::collection::vec(cost, cells);
        (costs, 0..width, 0..height, 0..width, 0..height).prop_map(
            move |(costs, x0, z0, x1, z1)| {
                let grid = NavGrid::from_cells(Vec3::ZERO, 0.5, width, height, costs).unwrap();
                (grid, Cell::new(x0, z0), Cell::new(x1, z1))
            },
        )
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn smoothed_path_never_crosses_a_blocked_cell((grid, from, to) in grids()) {
        let Some(cells) = path(&grid, from, to) else { return Ok(()) };
        let smooth = smooth_path(&grid, &cells);
        prop_assert_eq!((smooth[0], smooth[smooth.len() - 1]), (from, to));
        // The corners are cells of the path, in its order.
        let mut rest = cells.iter();
        prop_assert!(smooth.iter().all(|c| rest.any(|p| p == c)));
        for leg in smooth.windows(2) {
            for index in 0..grid.width() * grid.height() {
                let cell = grid.cell_at(index);
                if grid.cost(cell) == Some(0) {
                    prop_assert!(!touches(leg[0], leg[1], cell), "{:?} in {:?}", cell, smooth);
                }
            }
        }
    }
}
