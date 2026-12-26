//! The grid at the boundary: checked construction, world position to cell and back.

#![expect(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "a test unwraps its own data, fails loudly on a bug and compares exact values"
)]

use atlas_math::Vec3;
use atlas_nav::{Cell, NavGrid, Regions};

fn code(result: atlas_core::Result<NavGrid>) -> String {
    result.unwrap_err().code().to_string()
}

#[test]
fn from_cells_refuses_bad_grids_with_a_coded_error() {
    let o = Vec3::ZERO;
    assert_eq!(
        code(NavGrid::from_cells(o, 1.0, 2, 2, vec![1; 3])),
        "ATL-NAV-0001"
    );
    assert_eq!(
        code(NavGrid::from_cells(o, 1.0, 0, 2, vec![])),
        "ATL-NAV-0001"
    );
    assert_eq!(
        code(NavGrid::from_cells(o, 1.0, 2, 0, vec![])),
        "ATL-NAV-0001"
    );
    assert_eq!(
        code(NavGrid::from_cells(o, 0.0, 1, 1, vec![1])),
        "ATL-NAV-0001"
    );
    assert_eq!(
        code(NavGrid::from_cells(o, -1.0, 1, 1, vec![1])),
        "ATL-NAV-0001"
    );
    assert_eq!(
        code(NavGrid::from_cells(o, f64::NAN, 1, 1, vec![1])),
        "ATL-NAV-0001"
    );
    let far = Vec3::new(f64::INFINITY, 0.0, 0.0);
    assert_eq!(
        code(NavGrid::from_cells(far, 1.0, 1, 1, vec![1])),
        "ATL-NAV-0001"
    );
    assert_eq!(
        code(NavGrid::from_cells(o, 1.0, u32::MAX, 2, vec![])),
        "ATL-NAV-0001"
    );
    assert!(NavGrid::from_cells(o, 1.0, 1, 1, vec![0]).is_ok());
}

#[test]
fn cell_of_and_center_of_round_trip() {
    let grid = NavGrid::from_cells(Vec3::new(-2.0, 3.0, 10.0), 0.5, 4, 3, vec![1; 12]).unwrap();
    assert_eq!(
        grid.cell_of(Vec3::new(-2.0, 0.0, 10.0)),
        Some(Cell::new(0, 0))
    );
    assert_eq!(
        grid.cell_of(Vec3::new(-0.01, 99.0, 11.49)),
        Some(Cell::new(3, 2))
    );
    assert_eq!(grid.cell_of(Vec3::new(0.0, 0.0, 10.0)), None);
    assert_eq!(grid.cell_of(Vec3::new(-2.01, 0.0, 10.0)), None);
    assert_eq!(grid.cell_of(Vec3::new(-1.0, 0.0, 11.5)), None);
    assert_eq!(grid.cell_of(Vec3::new(f64::NAN, 0.0, 10.0)), None);
    for z in 0..3 {
        for x in 0..4 {
            let cell = Cell::new(x, z);
            let center = grid.center_of(cell);
            assert_eq!(center.y, 3.0);
            assert_eq!(grid.cell_of(center), Some(cell));
            assert_eq!(grid.cell_at(grid.index_of(cell).unwrap()), cell);
        }
    }
    assert_eq!(
        grid.center_of(Cell::new(1, 2)),
        Vec3::new(-1.25, 3.0, 11.25)
    );
    assert_eq!(grid.index_of(Cell::new(4, 0)), None);
}

#[test]
fn fingerprint_follows_size_and_costs() {
    let a = NavGrid::from_cells(Vec3::ZERO, 1.0, 2, 2, vec![1, 1, 1, 1]).unwrap();
    let b = NavGrid::from_cells(Vec3::ZERO, 1.0, 2, 2, vec![1, 1, 1, 2]).unwrap();
    let c = NavGrid::from_cells(Vec3::ZERO, 1.0, 4, 1, vec![1, 1, 1, 1]).unwrap();
    let d = NavGrid::from_cells(Vec3::ONE, 2.0, 2, 2, vec![1, 1, 1, 1]).unwrap();
    assert_ne!(a.fingerprint(), b.fingerprint());
    assert_ne!(a.fingerprint(), c.fingerprint());
    assert_eq!(a.fingerprint(), d.fingerprint());
}

/// The grid of `open` cells among `width` by `height` blocked ones.
fn only(width: u32, height: u32, open: &[(u32, u32)]) -> NavGrid {
    let mut costs = vec![0; (width * height) as usize];
    for (x, z) in open {
        costs[(z * width + x) as usize] = 1;
    }
    NavGrid::from_cells(Vec3::ZERO, 1.0, width, height, costs).unwrap()
}

#[test]
fn diagonal_neighbours_over_a_tile_corner_follow_the_corner_rule() {
    // The four cells round the corner of four tiles of 32 cells.
    let (a, b, c, d) = ((31, 31), (32, 31), (31, 32), (32, 32));
    for (one, other) in [(a, d), (b, c)] {
        let grid = only(64, 64, &[one, other]);
        assert_eq!(grid.regions().count(), 2, "{one:?} {other:?}");
        let [from, to] = [one, other].map(|(x, z)| Cell::new(x, z));
        assert!(!grid.regions().same_region(from, to) && !grid.is_step_open(from, to));
    }
    for (one, other, side) in [(a, d, b), (a, d, c), (b, c, a), (b, c, d)] {
        let grid = only(64, 64, &[one, other, side]);
        assert_eq!(grid.regions().count(), 1, "{one:?} {other:?} by {side:?}");
    }
    let all = only(64, 64, &[a, b, c, d]);
    assert_eq!(all.regions().count(), 1);
    assert!(all.is_step_open(Cell::new(31, 31), Cell::new(32, 32)));
}

#[test]
fn a_region_has_the_number_of_its_first_cell_in_tile_order() {
    // The first open cell row after row is (40, 0), but (5, 20) is in the tile before it. The
    // last two are one region, joined only in the third tile row.
    let mut open = vec![(40, 0), (5, 20), (63, 40)];
    open.extend((32..64).map(|z| (2, z)));
    open.extend((2..61).map(|x| (x, 64)));
    open.extend((45..64).map(|z| (60, z)));
    let grid = only(70, 70, &open);
    let region = |x, z| grid.regions().region_of(Cell::new(x, z));
    assert_eq!(region(5, 20), Some(0));
    assert_eq!(region(40, 0), Some(1));
    assert_eq!(region(2, 40), Some(2));
    assert_eq!(region(60, 50), Some(2));
    assert_eq!(region(63, 40), Some(3));
    assert_eq!(region(0, 0), None);
    assert_eq!(grid.regions().count(), 4);
}

/// The cells reached from each other by side steps, row after row, written apart from the
/// regions: the index of the first cell of each.
fn flood(grid: &NavGrid) -> Vec<Option<u32>> {
    let mut first = vec![None; grid.cell_count()];
    for seed in 0..grid.cell_count() as u32 {
        let mut next = vec![grid.cell_at(seed)];
        while let Some(cell) = next.pop() {
            let at = grid.index_of(cell).unwrap() as usize;
            if grid.costs()[at] == 0 || first[at].is_some() {
                continue;
            }
            first[at] = Some(seed);
            let (x, z) = (cell.x, cell.z);
            let around = [
                (x.wrapping_sub(1), z),
                (x + 1, z),
                (x, z.wrapping_sub(1)),
                (x, z + 1),
            ];
            next.extend(
                around
                    .map(|(x, z)| Cell::new(x, z))
                    .iter()
                    .filter(|c| grid.index_of(**c).is_some()),
            );
        }
    }
    first
}

#[test]
fn a_grid_whose_size_is_not_a_multiple_of_32() {
    let mut dice = 1_u64;
    for (width, height) in [(1, 1), (33, 1), (1, 70), (31, 33), (64, 32), (100, 70)] {
        for blocked in [0, 25, 40, 50, 100] {
            let costs: Vec<u8> = (0..width * height)
                .map(|_| {
                    dice = dice
                        .wrapping_mul(6_364_136_223_846_793_005)
                        .wrapping_add(1_442_695_040_888_963_407);
                    u8::from((dice >> 40) % 100 >= blocked)
                })
                .collect();
            let grid = NavGrid::from_cells(Vec3::ZERO, 1.0, width, height, costs).unwrap();
            let regions = grid.regions();
            assert_eq!(*regions, Regions::build(&grid));
            // One number a flood, and one flood a number.
            let floods = flood(&grid);
            let mut first_of = vec![None; regions.count() as usize];
            for (i, first) in floods.iter().enumerate() {
                let region = regions.region_of(grid.cell_at(i as u32));
                assert_eq!(region.is_some(), first.is_some());
                if let Some(region) = region {
                    let known = *first_of[region as usize].get_or_insert(*first);
                    assert_eq!(known, *first, "{width} by {height}, cell {i}");
                }
            }
            let mut firsts: Vec<u32> = floods.iter().flatten().copied().collect();
            firsts.sort_unstable();
            firsts.dedup();
            assert_eq!(firsts.len(), regions.count() as usize);
            assert_eq!(regions.region_of(Cell::new(width, 0)), None);
            assert_eq!(regions.region_of(Cell::new(0, height)), None);
        }
    }
}

#[test]
fn every_tile_is_in_the_fingerprint() {
    let costs = vec![1; 100 * 70];
    let grid = NavGrid::from_cells(Vec3::ZERO, 1.0, 100, 70, costs.clone()).unwrap();
    let mut seen = vec![grid.fingerprint()];
    for (x, z) in [(0, 0), (99, 0), (40, 40), (0, 69), (99, 69)] {
        let mut costs = costs.clone();
        costs[z * 100 + x] = 2;
        let other = NavGrid::from_cells(Vec3::ZERO, 1.0, 100, 70, costs).unwrap();
        seen.push(other.fingerprint());
    }
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), 6);
}
