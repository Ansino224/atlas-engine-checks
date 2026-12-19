//! Plain A* on a 1024 by 1024 grid (the design's grid size; its 10 000 requests a second target
//! is for HPA*, so these are the baseline numbers): one long query across an open grid, one
//! across a grid of walls with gaps, 100 random queries one by one with a warm scratch, and the
//! same 100 as a batch on 1 and 6 threads; and one tile baked again in such a grid from a source
//! that costs nothing, which leaves the regions and the hashes (the goal of NAV-11 is 1 ms).

use atlas_jobs::JobSystem;
use atlas_math::{Aabb, Real, Vec3};
use atlas_nav::{
    bake, find_path, find_paths_batch, rebake, BakeSettings, Cell, NavCapsule, NavGrid, NavHit,
    NavSource, Query, QueryLimits, Scratch,
};

const SIDE: u32 = 1024; // fixed: the grid size of the design's target
const QUERIES: u32 = 100; // fixed: enough queries for a stable mean

fn main() {
    divan::main();
}

fn open_grid() -> Option<NavGrid> {
    let cells = (SIDE * SIDE) as usize;
    NavGrid::from_cells(Vec3::ZERO, 1.0, SIDE, SIDE, vec![1; cells]).ok()
}

/// Walls every 16 columns with a gap every 64 rows (shifted per wall), costs 1 to 3.
fn walled_grid() -> Option<NavGrid> {
    let costs = (0..SIDE * SIDE)
        .map(|i| {
            let (x, z) = (i % SIDE, i / SIDE);
            if x % 16 == 8 && (z + x * 5) % 64 > 2 {
                0
            } else {
                1 + ((x * 31 + z * 17) % 3) as u8
            }
        })
        .collect();
    NavGrid::from_cells(Vec3::ZERO, 1.0, SIDE, SIDE, costs).ok()
}

fn random_queries(grid: &NavGrid) -> Vec<Query> {
    let cells = SIDE * SIDE;
    (0..QUERIES)
        .map(|i| Query {
            from: grid.cell_at(i.wrapping_mul(2_654_435_761) % cells),
            to: grid.cell_at((i.wrapping_mul(40_503) + 7_919) % cells),
        })
        .collect()
}

fn across(bencher: divan::Bencher<'_, '_>, grid: Option<NavGrid>) {
    let Some(grid) = grid else { return };
    let mut scratch = Scratch::new();
    let (from, to) = (Cell::new(0, 0), Cell::new(SIDE - 1, SIDE - 3));
    let limits = QueryLimits::default();
    bencher.bench_local(|| find_path(&grid, from, to, &limits, &mut scratch).ok());
}

#[divan::bench(sample_count = 10)]
fn across_open(bencher: divan::Bencher<'_, '_>) {
    across(bencher, open_grid());
}

#[divan::bench(sample_count = 10)]
fn across_walls(bencher: divan::Bencher<'_, '_>) {
    across(bencher, walled_grid());
}

#[divan::bench(sample_count = 5)]
fn random_100_one_by_one(bencher: divan::Bencher<'_, '_>) {
    let Some(grid) = walled_grid() else { return };
    let queries = random_queries(&grid);
    let limits = QueryLimits::default();
    let mut scratch = Scratch::new();
    bencher.bench_local(|| {
        for query in &queries {
            let _ = find_path(&grid, query.from, query.to, &limits, &mut scratch);
        }
    });
}

#[divan::bench(sample_count = 5, args = [1, 6])]
fn random_100_batch(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let (Some(grid), Ok(jobs)) = (walled_grid(), JobSystem::new(threads)) else {
        return;
    };
    let queries = random_queries(&grid);
    let limits = QueryLimits::default();
    bencher.bench_local(|| find_paths_batch(&jobs, &grid, &queries, &limits).ok());
}

/// Level ground everywhere, known without a query.
struct Flat;

impl NavSource for Flat {
    fn ray_down(&self, _: Vec3, _: Real, _: u32) -> atlas_core::Result<Option<NavHit>> {
        Ok(None)
    }

    fn capsule_overlaps(&self, _: NavCapsule, _: Vec3, _: u32) -> atlas_core::Result<bool> {
        Ok(false)
    }

    fn capsule_down(
        &self,
        _: NavCapsule,
        _: Vec3,
        _: Real,
        _: u32,
    ) -> atlas_core::Result<Option<NavHit>> {
        Ok(None)
    }

    fn level_ground(&self, _: Aabb, _: NavCapsule, _: u32) -> atlas_core::Result<Option<Real>> {
        Ok(Some(0.0))
    }
}

#[divan::bench(sample_count = 100, args = [1, 6])]
fn regions_and_hash_of_one_tile(bencher: divan::Bencher<'_, '_>, threads: usize) {
    let Ok(jobs) = JobSystem::new(threads) else {
        return;
    };
    let side = Real::from(1024_u16) * 0.5;
    let bounds = Aabb::new(Vec3::new(0.0, -1.0, 0.0), Vec3::new(side, 1.0, side));
    let Ok(mut grid) = bake(&jobs, &Flat, &BakeSettings::new(bounds, 0.5)) else {
        return;
    };
    let area = Aabb::new(Vec3::new(17.2, 0.0, 17.2), Vec3::new(30.8, 1.0, 30.8));
    bencher.bench_local(|| rebake(&jobs, &mut grid, &Flat, area).ok());
}
