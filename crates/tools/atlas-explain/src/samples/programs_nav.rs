//! Sample programs, group nav: domain NAV (the grid and path search of `atlas-nav`).
//! The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use atlas_nav::{find_path, resume_path, Cell, NavGrid, PathResult, QueryLimits, Scratch};

pub(super) fn nav_0001() -> AtlasError {
    let origin = atlas_math::Vec3::ZERO;
    NavGrid::from_cells(origin, 1.0, 4, 4, vec![1; 15])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn nav_0002() -> AtlasError {
    let run = || -> Result<()> {
        let grid = NavGrid::from_cells(atlas_math::Vec3::ZERO, 1.0, 4, 4, vec![1; 16])?;
        let mut scratch = Scratch::new();
        let limits = QueryLimits::default();
        find_path(
            &grid,
            Cell::new(0, 0),
            Cell::new(4, 1),
            &limits,
            &mut scratch,
        )?;
        Ok(())
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn nav_0003() -> AtlasError {
    let run = || -> Result<()> {
        let grid = NavGrid::from_cells(atlas_math::Vec3::ZERO, 1.0, 8, 1, vec![1; 8])?;
        let mut scratch = Scratch::new();
        let limits = QueryLimits { max_expanded: 2 };
        let first = find_path(
            &grid,
            Cell::new(0, 0),
            Cell::new(7, 0),
            &limits,
            &mut scratch,
        )?;
        // A second search in the same scratch replaces the first one.
        find_path(
            &grid,
            Cell::new(7, 0),
            Cell::new(0, 0),
            &limits,
            &mut scratch,
        )?;
        if let PathResult::Partial { resume, .. } = first {
            resume_path(&grid, &resume, &limits, &mut scratch)?;
        }
        Ok(())
    };
    run().err().unwrap_or_else(unexpected)
}
