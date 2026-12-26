//! Way (a): a CDLOD grid (after Strugar, 2010). One patch of cells is drawn at every place and
//! size; far ground uses larger cells, and a patch takes the shape of the next size before it
//! meets it.

use atlas_math::Vec3;

use crate::field::{Field, BLOCK};
use crate::view::{Bounds, View};

/// Cells along the side of a patch.
// fixed: a patch of level `n` is block `n` of the field
pub const QUADS: usize = BLOCK;
/// The part of a level's range after which its patches begin to take the next shape.
// fixed: a spike; with `least_range` it leaves the coarser side of an edge still
pub const START: f64 = 0.75;

/// One patch: its block and level.
#[derive(Clone, Copy)]
pub struct Patch {
    /// Block along x.
    pub x: usize,
    /// Block along z.
    pub z: usize,
    /// Level: cells of `1 << level` metres.
    pub level: usize,
}

impl Patch {
    /// The patch as the shader reads it.
    pub fn pack(self) -> u32 {
        (self.x | self.z << 12 | self.level << 24) as u32
    }
}

/// The patches for an eye at `lod`, those in `view` only if there is one. Level `n` is used up to
/// `range << n` metres.
pub fn patches(field: &Field, view: Option<&View>, lod: Vec3, range: f64) -> Vec<Patch> {
    let mut found = Vec::new();
    let mut open = vec![Patch {
        x: 0,
        z: 0,
        level: field.levels() - 1,
    }];
    while let Some(patch) = open.pop() {
        let bounds = Bounds::of_block(field, patch.level, patch.x, patch.z);
        if view.is_some_and(|v| !v.sees(&bounds)) {
            continue;
        }
        let finer = patch.level.checked_sub(1);
        let finer = finer.filter(|f| bounds.distance(lod) < range * f64::from(1_u32 << f));
        match finer {
            Some(level) => open.extend([[0, 0], [1, 0], [0, 1], [1, 1]].map(|[i, j]| Patch {
                x: patch.x * 2 + i,
                z: patch.z * 2 + j,
                level,
            })),
            None => found.push(patch),
        }
    }
    found
}

/// The triangles of a square of `cells` by `cells` cells whose vertices lie row by row, with the
/// diagonal of [`Field::height_in`].
pub fn grid_indices(cells: usize) -> Vec<u32> {
    let row = cells as u32 + 1;
    let corners = (0..row - 1).flat_map(|z| (0..row - 1).map(move |x| z * row + x));
    corners
        .flat_map(|i| [i, i + row + 1, i + 1, i, i + row, i + row + 1])
        .collect()
}

/// The smallest range without open edges on this ground: past the range of a level, the parent
/// of a patch must end before the next level begins to change.
pub fn least_range(field: &Field) -> f64 {
    let mut least = 0.0_f64;
    for level in 1..field.levels() {
        let side = field.cells() / (BLOCK << level);
        for (x, z) in (0..side * side).map(|i| (i % side, i / side)) {
            let bounds = Bounds::of_block(field, level, x, z);
            let across = (bounds.high - bounds.low).length();
            least = least.max(across / (2.0 * START - 1.0) / f64::from(1_u32 << (level - 1)));
        }
    }
    least
}

/// The first edge between two patches where the finer side has not taken the shape of the
/// coarser one, or the coarser one has begun to change.
#[cfg(test)]
pub fn open_edge(field: &Field, lod: Vec3, range: f64) -> Option<String> {
    let patches = patches(field, None, lod, range);
    let side = field.cells() / BLOCK;
    let mut levels = vec![usize::MAX; side * side];
    for p in &patches {
        let size = 1 << p.level;
        for (i, j) in (0..size * size).map(|i| (i % size, i / size)) {
            levels[(p.z * size + j) * side + p.x * size + i] = p.level;
        }
    }
    if levels.contains(&usize::MAX) {
        return Some("a hole in the plan".to_owned());
    }
    // How far a vertex of a level has moved to the next shape, as in `terrain.wgsl`.
    let changed = |level: usize, x: usize, z: usize| {
        let far = (Vec3::new(x as f64, field.height(x as f64, z as f64), z as f64) - lod).length();
        let range = range * f64::from(1_u32 << level);
        ((far / range - START) / (1.0 - START)).clamp(0.0, 1.0)
    };
    for p in &patches {
        let size = BLOCK << p.level;
        let (x, z) = (p.x * size, p.z * size);
        let outside = [
            (x > 0).then(|| [x - 1, z]),
            (x + size < field.cells()).then_some([x + size, z]),
            (z > 0).then(|| [x, z - 1]),
            (z + size < field.cells()).then_some([x, z + size]),
        ];
        for (edge, cell) in outside.into_iter().enumerate() {
            let Some(cell) = cell else { continue };
            let other = levels[cell[1] / BLOCK * side + cell[0] / BLOCK];
            if other <= p.level {
                continue;
            }
            for i in 0..=QUADS {
                let along = i << p.level;
                let (vx, vz) = match edge {
                    0 => (x, z + along),
                    1 => (x + size, z + along),
                    2 => (x + along, z),
                    _ => (x + along, z + size),
                };
                let on_coarse = i % 2 == 0 && changed(other, vx, vz) > 0.0;
                if other != p.level + 1 || changed(p.level, vx, vz) < 1.0 || on_coarse {
                    return Some(format!("levels {} and {other} at {vx} {vz}", p.level));
                }
            }
        }
    }
    None
}
