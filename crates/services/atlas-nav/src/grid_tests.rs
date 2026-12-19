//! What a change of a grid fills again: the tiles it touches, and no other.

#![expect(clippy::unwrap_used, reason = "a test unwraps its own data")]

use atlas_jobs::JobSystem;
use atlas_math::{Aabb, Vec3};

use super::{Cell, NavGrid, Patch, Regions};
use crate::BakeSettings;

/// A baked grid of 100 by 70 cells, all of them open: four tiles by three.
fn open_grid(jobs: &JobSystem) -> NavGrid {
    let bounds = Aabb::new(Vec3::ZERO, Vec3::new(100.0, 1.0, 70.0));
    let whole = patch(0, 0, 100, 70);
    let mut links = vec![0; 7000];
    let all = vec![u8::MAX; 7000];
    whole.join(&mut links, &all, &[0, 2, 4, 5]);
    let settings = BakeSettings::new(bounds, 1.0);
    NavGrid::baked(jobs, settings, whole, &[Some(0.0); 7000], links)
}

fn patch(x: u32, z: u32, width: u32, height: u32) -> Patch {
    Patch {
        from: Cell::new(x, z),
        width,
        height,
    }
}

#[test]
fn a_patch_names_the_tiles_it_touches() {
    let tiles = |p: Patch| p.tiles(100);
    assert_eq!(tiles(patch(0, 0, 32, 32)), [0]);
    assert_eq!(tiles(patch(31, 31, 2, 2)), [0, 1, 4, 5]);
    assert_eq!(tiles(patch(32, 0, 32, 33)), [1, 5]);
    assert_eq!(tiles(patch(99, 69, 1, 1)), [11]);
    let all: Vec<u32> = (0..12).collect();
    assert_eq!(tiles(patch(0, 0, 100, 70)), all);
}

#[test]
fn an_edit_fills_only_its_tiles() {
    for threads in [1, 3] {
        let jobs = JobSystem::new(threads).unwrap();
        let full = open_grid(&jobs);
        for (edit, touched) in [
            (patch(40, 40, 8, 8), vec![5]),
            (patch(30, 30, 4, 4), vec![0, 1, 4, 5]),
            (patch(96, 60, 4, 10), vec![7, 11]),
        ] {
            let mut grid = full.clone();
            // Marks in every tile: regions of blocked cells, and hashes no tile has.
            let blocked = NavGrid::from_cells(Vec3::ZERO, 1.0, 100, 70, vec![0; 7000]).unwrap();
            grid.regions = Regions::build(&blocked);
            grid.hashes = vec![[7, 7]; 12];
            let cells = (edit.width * edit.height) as usize;
            let mut links = vec![0; cells];
            edit.join(&mut links, &vec![u8::MAX; cells], &[0, 2, 4, 5]);
            grid.replace(&jobs, edit, &vec![Some(0.0); cells], &links);
            for tile in 0..12_u32 {
                let first = Cell::new(tile % 4 * 32, tile / 4 * 32);
                let filled = touched.contains(&tile);
                let region = grid.regions.region_of(first);
                assert_eq!(region.is_some(), filled, "tile {tile} of {edit:?}");
                let at = tile as usize;
                assert_eq!(grid.hashes[at] == full.hashes[at], filled, "tile {tile}");
                assert_eq!(grid.hashes[at] == [7, 7], !filled, "tile {tile}");
            }
        }
    }
}
