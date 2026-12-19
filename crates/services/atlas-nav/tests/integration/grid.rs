//! The grid at the boundary: checked construction, world position to cell and back.

#![expect(
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "a test unwraps its own data, fails loudly on a bug and compares exact values"
)]

use atlas_math::Vec3;
use atlas_nav::{Cell, NavGrid};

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
