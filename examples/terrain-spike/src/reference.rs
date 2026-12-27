//! The reference: rays cast at the 1 m ground on the CPU, with no graphics card involved.

use atlas_jobs::JobSystem;
use atlas_math::Vec3;

use crate::field::{Field, BLOCK};
use crate::view::View;

/// Metres from `from` along `dir` (length 1) to the ground, or `None` for the sky.
pub fn cast(field: &Field, from: Vec3, dir: Vec3) -> Option<f64> {
    // No ground is below height 0, and nothing is farther than 100 km.
    let end = if dir.y < 0.0 { from.y / -dir.y } else { 1.0e5 };
    let ray = Ray {
        field,
        from,
        dir,
        end,
    };
    ray.block(field.levels() - 1, 0, 0)
}

/// The distance to the ground in each pixel of a view, row by row; infinite for the sky.
pub fn picture(field: &Field, view: &View, jobs: &JobSystem) -> Vec<f32> {
    let rows: Vec<u32> = (0..view.size.1).collect();
    let rows = jobs.parallel_map(&rows, 4, |_, y| {
        let row = (0..view.size.0).map(|x| {
            let dir = view.direction(f64::from(x) + 0.5, f64::from(*y) + 0.5);
            cast(field, view.eye, dir).map_or(f32::INFINITY, |t| t as f32)
        });
        row.collect::<Vec<f32>>()
    });
    rows.concat()
}

struct Ray<'a> {
    field: &'a Field,
    from: Vec3,
    dir: Vec3,
    end: f64,
}

impl Ray<'_> {
    /// Where the ray enters and leaves a square of the ground plan.
    fn over(&self, x: f64, z: f64, size: f64) -> Option<[f64; 2]> {
        let mut span = [0.0, self.end];
        for (low, from, dir) in [(x, self.from.x, self.dir.x), (z, self.from.z, self.dir.z)] {
            if dir.abs() < 1.0e-12 {
                if from < low || from > low + size {
                    return None;
                }
                continue;
            }
            let (a, b) = ((low - from) / dir, (low + size - from) / dir);
            span = [span[0].max(a.min(b)), span[1].min(a.max(b))];
        }
        (span[0] <= span[1]).then_some(span)
    }

    fn block(&self, level: usize, bx: usize, bz: usize) -> Option<f64> {
        let size = (BLOCK << level) as f64;
        let [start, end] = self.over(bx as f64 * size, bz as f64 * size, size)?;
        let y = |t: f64| self.from.y + self.dir.y * t;
        if y(start).min(y(end)) > self.field.span(level, bx, bz)[1] {
            return None;
        }
        if level == 0 {
            return self.cells([bx * BLOCK, bz * BLOCK], start, end);
        }
        // The nearest quarter first; the two beside it never lie in front of each other.
        let near = [usize::from(self.dir.x < 0.0), usize::from(self.dir.z < 0.0)];
        [[0, 0], [1, 0], [0, 1], [1, 1]].iter().find_map(|[i, j]| {
            self.block(level - 1, bx * 2 + (near[0] ^ i), bz * 2 + (near[1] ^ j))
        })
    }

    fn cells(&self, corner: [usize; 2], start: f64, end: f64) -> Option<f64> {
        let first = self.from + self.dir * start;
        let inside = |v: f64, low: usize| (v as usize).clamp(low, low + BLOCK - 1);
        let mut cell = [inside(first.x, corner[0]), inside(first.z, corner[1])];
        let mut at = start;
        loop {
            let leave = |c: usize, from: f64, dir: f64| {
                if dir.abs() < 1.0e-12 {
                    f64::INFINITY
                } else {
                    (c as f64 + f64::from(u8::from(dir > 0.0)) - from) / dir
                }
            };
            let out = [
                leave(cell[0], self.from.x, self.dir.x),
                leave(cell[1], self.from.z, self.dir.z),
            ];
            let next = out[0].min(out[1]).min(end).max(at);
            if let Some(t) = self.cell(cell, at, next) {
                return Some(t);
            }
            if next >= end {
                return None;
            }
            let axis = usize::from(out[1] < out[0]);
            let forward = [self.dir.x, self.dir.z][axis] > 0.0;
            let last = corner[axis] + if forward { BLOCK - 1 } else { 0 };
            if cell[axis] == last {
                return None;
            }
            cell[axis] = if forward {
                cell[axis] + 1
            } else {
                cell[axis] - 1
            };
            at = next;
        }
    }

    /// The two triangles of a cell: the height above them is a line on each side of the diagonal.
    fn cell(&self, [cx, cz]: [usize; 2], start: f64, end: f64) -> Option<f64> {
        let above = |t: f64| {
            let p = self.from + self.dir * t;
            p.y - self.field.height_in(cx, cz, p.x, p.z)
        };
        let across = self.dir.x - self.dir.z;
        let diagonal = (self.from.z - cz as f64 - self.from.x + cx as f64) / across;
        let middle = if diagonal > start && diagonal < end {
            diagonal
        } else {
            end
        };
        let mut a = (start, above(start));
        if a.1 <= 0.0 {
            return Some(start);
        }
        for t in [middle, end] {
            let b = (t, above(t));
            if b.1 <= 0.0 {
                return Some(a.0 + (b.0 - a.0) * a.1 / (a.1 - b.1));
            }
            a = b;
        }
        None
    }
}
