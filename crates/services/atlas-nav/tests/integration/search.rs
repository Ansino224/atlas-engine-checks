//! A* on the grid: optimal against a Dijkstra oracle, the tie rule, the corner rule, regions,
//! the node budget and its resume, batches at 1 and N threads, and scratch reuse.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test unwraps its own data, fails loudly on a bug and compares exact values"
)]

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use atlas_jobs::JobSystem;
use atlas_math::Vec3;
use atlas_nav::{
    find_path, find_paths_batch, resume_path, Cell, NavGrid, PathResult, Query, QueryLimits,
    Scratch,
};
use proptest::prelude::*;

/// A grid from rows of text: `#` is blocked, `.` costs 1, a digit costs that much.
fn grid_from(rows: &[&str]) -> NavGrid {
    let width = rows[0].len() as u32;
    let height = rows.len() as u32;
    let costs = rows
        .iter()
        .flat_map(|row| row.bytes())
        .map(|b| match b {
            b'#' => 0,
            b'.' => 1,
            digit => digit - b'0',
        })
        .collect();
    NavGrid::from_cells(Vec3::ZERO, 1.0, width, height, costs).unwrap()
}

fn c(x: u32, z: u32) -> Cell {
    Cell::new(x, z)
}

fn open(grid: &NavGrid, x: i64, z: i64) -> bool {
    x >= 0
        && z >= 0
        && grid
            .cost(c(x as u32, z as u32))
            .is_some_and(|cost| cost > 0)
}

/// The oracle's step rule, written apart from the crate: the cost of a legal step, or `None`.
fn step_cost(grid: &NavGrid, a: Cell, b: Cell) -> Option<u64> {
    let (dx, dz) = (
        i64::from(b.x) - i64::from(a.x),
        i64::from(b.z) - i64::from(a.z),
    );
    if dx.abs() > 1 || dz.abs() > 1 || (dx == 0 && dz == 0) {
        return None;
    }
    if !open(grid, i64::from(b.x), i64::from(b.z)) {
        return None;
    }
    let diagonal = dx != 0 && dz != 0;
    if diagonal
        && !(open(grid, i64::from(a.x) + dx, i64::from(a.z))
            && open(grid, i64::from(a.x), i64::from(a.z) + dz))
    {
        return None;
    }
    let base = if diagonal { 14 } else { 10 };
    Some(base * u64::from(grid.cost(b).unwrap()))
}

/// The cost of a path, checking every step is legal and every cell open.
fn path_cost(grid: &NavGrid, path: &[Cell]) -> u64 {
    assert!(!path.is_empty());
    assert!(open(grid, i64::from(path[0].x), i64::from(path[0].z)));
    path.windows(2)
        .map(|w| step_cost(grid, w[0], w[1]).unwrap_or_else(|| panic!("illegal step {w:?}")))
        .sum()
}

/// Dijkstra over the same rule: the cheapest cost, or `None` when unreachable.
fn dijkstra(grid: &NavGrid, from: Cell, to: Cell) -> Option<u64> {
    if !open(grid, i64::from(from.x), i64::from(from.z)) {
        return None;
    }
    let (w, h) = (grid.width(), grid.height());
    let mut best = vec![u64::MAX; (w * h) as usize];
    let mut heap = BinaryHeap::new();
    best[(from.z * w + from.x) as usize] = 0;
    heap.push(Reverse((0_u64, from.z, from.x)));
    while let Some(Reverse((d, z, x))) = heap.pop() {
        if c(x, z) == to {
            return Some(d);
        }
        if d > best[(z * w + x) as usize] {
            continue;
        }
        for nz in z.saturating_sub(1)..=(z + 1).min(h - 1) {
            for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                if let Some(step) = step_cost(grid, c(x, z), c(nx, nz)) {
                    let slot = &mut best[(nz * w + nx) as usize];
                    if d + step < *slot {
                        *slot = d + step;
                        heap.push(Reverse((d + step, nz, nx)));
                    }
                }
            }
        }
    }
    None
}

fn unbounded() -> QueryLimits {
    QueryLimits::default()
}

fn found(result: PathResult) -> Vec<Cell> {
    match result {
        PathResult::Found(path) => path,
        other => panic!("expected a path, got {other:?}"),
    }
}

/// A random grid: about a third of the cells blocked, the rest of costs 1 to 5.
fn random_grid() -> impl Strategy<Value = NavGrid> {
    (1_u32..=12, 1_u32..=12, prop::collection::vec(0_u8..9, 144)).prop_map(|(w, h, raw)| {
        let table = [0, 0, 0, 1, 1, 1, 2, 3, 5];
        let costs = raw[..(w * h) as usize]
            .iter()
            .map(|&r| table[r as usize])
            .collect();
        NavGrid::from_cells(Vec3::ZERO, 1.0, w, h, costs).unwrap()
    })
}

fn random_query(grid: &NavGrid, a: u32, b: u32) -> (Cell, Cell) {
    let cells = grid.width() * grid.height();
    (grid.cell_at(a % cells), grid.cell_at(b % cells))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn astar_length_equals_dijkstra_on_random_grids(
        grid in random_grid(), a in any::<u32>(), b in any::<u32>()
    ) {
        let (from, to) = random_query(&grid, a, b);
        let mut scratch = Scratch::new();
        let result = find_path(&grid, from, to, &unbounded(), &mut scratch).unwrap();
        match dijkstra(&grid, from, to) {
            None => prop_assert_eq!(result, PathResult::Unreachable),
            Some(cost) => {
                let path = found(result);
                prop_assert_eq!(path[0], from);
                prop_assert_eq!(*path.last().unwrap(), to);
                prop_assert_eq!(path_cost(&grid, &path), cost);
            }
        }
    }

    #[test]
    fn path_never_crosses_a_blocked_cell(
        grid in random_grid(), a in any::<u32>(), b in any::<u32>()
    ) {
        let (from, to) = random_query(&grid, a, b);
        let mut scratch = Scratch::new();
        if let PathResult::Found(path) =
            find_path(&grid, from, to, &unbounded(), &mut scratch).unwrap()
        {
            for cell in &path {
                prop_assert!(grid.cost(*cell).unwrap() > 0, "blocked cell {:?} in {:?}", cell, path);
            }
            path_cost(&grid, &path);
        }
    }

    #[test]
    fn budget_returns_partial_and_resumes_to_the_same_path(
        grid in random_grid(), a in any::<u32>(), b in any::<u32>(), budget in 1_u32..6
    ) {
        let (from, to) = random_query(&grid, a, b);
        let whole = find_path(&grid, from, to, &unbounded(), &mut Scratch::new()).unwrap();
        let limits = QueryLimits { max_expanded: budget };
        let mut scratch = Scratch::new();
        let mut result = find_path(&grid, from, to, &limits, &mut scratch).unwrap();
        let mut calls = 1;
        while let PathResult::Partial { best, resume } = result {
            prop_assert!(scratch.last_expanded() <= u64::from(budget));
            prop_assert_eq!(best[0], from);
            path_cost(&grid, &best);
            result = resume_path(&grid, &resume, &limits, &mut scratch).unwrap();
            calls += 1;
            prop_assert!(calls <= 200, "the search does not end");
        }
        prop_assert_eq!(result, whole);
    }
}

#[test]
fn ties_break_by_h_then_cell_index() {
    // Equal f: the lower h is expanded first, so the diagonal step comes first.
    let grid = grid_from(&["....", "...."]);
    let path =
        found(find_path(&grid, c(0, 0), c(3, 1), &unbounded(), &mut Scratch::new()).unwrap());
    assert_eq!(path, vec![c(0, 0), c(1, 1), c(2, 1), c(3, 1)]);
    // Equal f and h around a pillar: the lower cell index (the left side) wins.
    let grid = grid_from(&["...", ".#.", "..."]);
    let path =
        found(find_path(&grid, c(1, 0), c(1, 2), &unbounded(), &mut Scratch::new()).unwrap());
    assert_eq!(path, vec![c(1, 0), c(0, 0), c(0, 1), c(0, 2), c(1, 2)]);
    // Mirrored: the lower cell index again picks the left side.
    let path =
        found(find_path(&grid, c(1, 2), c(1, 0), &unbounded(), &mut Scratch::new()).unwrap());
    assert_eq!(path, vec![c(1, 2), c(0, 2), c(0, 1), c(0, 0), c(1, 0)]);
}

#[test]
fn a_parent_changes_only_on_a_strictly_cheaper_g_and_a_cell_expands_once() {
    // (1, 1) costs 9 and is reached at g = 100 from (0, 1) first and from (1, 0) second: the
    // first parent stays. Its first, dearer entry (the diagonal from the start) is popped after
    // it was expanded, and is skipped, so five cells are expanded in all.
    let grid = grid_from(&["..", ".9", "#9", "#."]);
    let mut scratch = Scratch::new();
    let path = found(find_path(&grid, c(0, 0), c(1, 3), &unbounded(), &mut scratch).unwrap());
    assert_eq!(path, vec![c(0, 0), c(0, 1), c(1, 1), c(1, 2), c(1, 3)]);
    assert_eq!(scratch.last_expanded(), 5);
}

#[test]
fn a_diagonal_step_costs_14_and_a_straight_one_10_times_the_cell_entered() {
    // The diagonal into the cost-9 goal costs 126; around through a cost-4 cell costs 130.
    let grid = grid_from(&["14", "49"]);
    let path =
        found(find_path(&grid, c(0, 0), c(1, 1), &unbounded(), &mut Scratch::new()).unwrap());
    assert_eq!(path, vec![c(0, 0), c(1, 1)]);
    // Through a cost-3 side cell it costs 120, cheaper than the diagonal.
    let grid = grid_from(&["13", "49"]);
    let path =
        found(find_path(&grid, c(0, 0), c(1, 1), &unbounded(), &mut Scratch::new()).unwrap());
    assert_eq!(path, vec![c(0, 0), c(1, 0), c(1, 1)]);
}

#[test]
fn diagonal_never_cuts_a_blocked_corner() {
    let grid = grid_from(&[".#", ".."]);
    let path =
        found(find_path(&grid, c(0, 0), c(1, 1), &unbounded(), &mut Scratch::new()).unwrap());
    assert_eq!(path, vec![c(0, 0), c(0, 1), c(1, 1)]);
    let grid = grid_from(&["..", "#."]);
    let path =
        found(find_path(&grid, c(0, 0), c(1, 1), &unbounded(), &mut Scratch::new()).unwrap());
    assert_eq!(path, vec![c(0, 0), c(1, 0), c(1, 1)]);
    // Two blocked corners: the cells touch only diagonally, so no path.
    let grid = grid_from(&[".#", "#."]);
    let result = find_path(&grid, c(0, 0), c(1, 1), &unbounded(), &mut Scratch::new()).unwrap();
    assert_eq!(result, PathResult::Unreachable);
    assert!(!grid.regions().same_region(c(0, 0), c(1, 1)));
    // An open diagonal is taken.
    let grid = grid_from(&["..", ".."]);
    let path =
        found(find_path(&grid, c(0, 0), c(1, 1), &unbounded(), &mut Scratch::new()).unwrap());
    assert_eq!(path, vec![c(0, 0), c(1, 1)]);
}

#[test]
fn unreachable_is_answered_by_regions_without_search() {
    let grid = grid_from(&["..#..", "..#..", "..#.."]);
    let regions = grid.regions();
    assert_eq!(regions.count(), 2);
    assert!(regions.same_region(c(0, 0), c(1, 2)));
    assert!(!regions.same_region(c(0, 0), c(4, 0)));
    assert_eq!(regions.region_of(c(2, 1)), None);
    assert_eq!(regions.region_of(c(9, 9)), None);
    let mut scratch = Scratch::new();
    find_path(&grid, c(0, 0), c(1, 2), &unbounded(), &mut scratch).unwrap();
    assert!(scratch.last_expanded() > 0);
    let result = find_path(&grid, c(0, 0), c(4, 2), &unbounded(), &mut scratch).unwrap();
    assert_eq!(result, PathResult::Unreachable);
    assert_eq!(scratch.last_expanded(), 0);
    // A blocked start or goal is unreachable without a search too.
    let result = find_path(&grid, c(2, 0), c(0, 0), &unbounded(), &mut scratch).unwrap();
    assert_eq!(result, PathResult::Unreachable);
    assert_eq!(scratch.last_expanded(), 0);
    // Region labels follow the cell order: the first open cell is region 0.
    assert_eq!(regions.region_of(c(0, 0)), Some(0));
    assert_eq!(regions.region_of(c(3, 0)), Some(1));
}

#[test]
fn budget_partial_names_the_cell_nearest_the_goal_and_a_stale_token_is_refused() {
    let grid = grid_from(&["......"]);
    let limits = QueryLimits { max_expanded: 2 };
    let mut scratch = Scratch::new();
    let PathResult::Partial { best, resume } =
        find_path(&grid, c(0, 0), c(5, 0), &limits, &mut scratch).unwrap()
    else {
        panic!("expected a partial result");
    };
    assert_eq!(best, vec![c(0, 0), c(1, 0)]);
    assert_eq!(scratch.last_expanded(), 2);
    let PathResult::Partial { best, .. } =
        resume_path(&grid, &resume, &limits, &mut scratch).unwrap()
    else {
        panic!("expected a partial result");
    };
    assert_eq!(best, vec![c(0, 0), c(1, 0), c(2, 0), c(3, 0)]);
    // Another search in the same scratch makes the old token stale.
    find_path(&grid, c(5, 0), c(0, 0), &limits, &mut scratch).unwrap();
    let error = resume_path(&grid, &resume, &limits, &mut scratch).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-NAV-0003");
    // A token used on another grid is refused too.
    let other = grid_from(&["....2."]);
    let mut scratch = Scratch::new();
    let PathResult::Partial { resume, .. } =
        find_path(&grid, c(0, 0), c(5, 0), &limits, &mut scratch).unwrap()
    else {
        panic!("expected a partial result");
    };
    let error = resume_path(&other, &resume, &limits, &mut scratch).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-NAV-0003");
}

#[test]
fn cells_outside_the_grid_are_refused_with_a_coded_error() {
    let grid = grid_from(&["...", "..."]);
    let mut scratch = Scratch::new();
    let error = find_path(&grid, c(3, 0), c(0, 0), &unbounded(), &mut scratch).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-NAV-0002");
    let error = find_path(&grid, c(0, 0), c(0, 2), &unbounded(), &mut scratch).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-NAV-0002");
    let jobs = JobSystem::new(2).unwrap();
    let queries = [
        Query {
            from: c(0, 0),
            to: c(1, 1),
        },
        Query {
            from: c(0, 0),
            to: c(7, 1),
        },
    ];
    let error = find_paths_batch(&jobs, &grid, &queries, &unbounded()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-NAV-0002");
}

#[test]
fn start_equals_goal_is_a_path_of_one_cell() {
    let grid = grid_from(&["..", ".."]);
    let path =
        found(find_path(&grid, c(1, 1), c(1, 1), &unbounded(), &mut Scratch::new()).unwrap());
    assert_eq!(path, vec![c(1, 1)]);
}

#[test]
fn cell_costs_steer_the_path_around_expensive_cells() {
    let grid = grid_from(&["...", ".9.", "..."]);
    let path =
        found(find_path(&grid, c(1, 0), c(1, 2), &unbounded(), &mut Scratch::new()).unwrap());
    assert_eq!(path_cost(&grid, &path), 28);
    assert!(!path.contains(&c(1, 1)));
}

/// A larger grid with walls and gaps for the batch and scratch tests.
fn maze(width: u32, height: u32) -> NavGrid {
    let costs = (0..width * height)
        .map(|i| {
            let (x, z) = (i % width, i / width);
            let wall = x % 8 == 4 && (z * 7 + x) % 13 != 0;
            if wall {
                0
            } else {
                1 + ((x * 31 + z * 17) % 3) as u8
            }
        })
        .collect();
    NavGrid::from_cells(Vec3::ZERO, 1.0, width, height, costs).unwrap()
}

fn queries(grid: &NavGrid, count: u32) -> Vec<Query> {
    let cells = grid.width() * grid.height();
    (0..count)
        .map(|i| Query {
            from: grid.cell_at((i * 7919 + 13) % cells),
            to: grid.cell_at((i * 104_729 + 911) % cells),
        })
        .collect()
}

#[test]
fn batch_results_same_at_1_and_n_threads() {
    let grid = maze(64, 48);
    let queries = queries(&grid, 97);
    let one = find_paths_batch(&JobSystem::new(1).unwrap(), &grid, &queries, &unbounded()).unwrap();
    let many =
        find_paths_batch(&JobSystem::new(6).unwrap(), &grid, &queries, &unbounded()).unwrap();
    assert_eq!(one, many);
    // In query order, and equal to the queries one by one.
    let mut scratch = Scratch::new();
    for (query, result) in queries.iter().zip(&one) {
        let single = find_path(&grid, query.from, query.to, &unbounded(), &mut scratch).unwrap();
        assert_eq!(&single, result);
    }
    assert!(one
        .iter()
        .any(|r| matches!(r, PathResult::Found(p) if p.len() > 20)));
    // With a budget, the partial results are the same too.
    let limits = QueryLimits { max_expanded: 30 };
    let one = find_paths_batch(&JobSystem::new(1).unwrap(), &grid, &queries, &limits).unwrap();
    let many = find_paths_batch(&JobSystem::new(6).unwrap(), &grid, &queries, &limits).unwrap();
    let strip = |results: Vec<PathResult>| {
        results
            .into_iter()
            .map(|r| match r {
                PathResult::Partial { best, .. } => Some(best),
                PathResult::Found(path) => Some(path),
                PathResult::Unreachable => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(strip(one), strip(many));
}

#[test]
fn search_keeps_scratch_capacity() {
    let grid = maze(64, 48);
    let queries = queries(&grid, 40);
    let mut scratch = Scratch::new();
    for query in &queries {
        find_path(&grid, query.from, query.to, &unbounded(), &mut scratch).unwrap();
    }
    let warm = scratch.capacities();
    assert!(warm.iter().all(|&capacity| capacity > 0), "{warm:?}");
    for query in queries.iter().rev() {
        find_path(&grid, query.from, query.to, &unbounded(), &mut scratch).unwrap();
        assert_eq!(scratch.capacities(), warm);
    }
}
