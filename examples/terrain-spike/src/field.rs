//! The height field both ways draw: 1 m between samples, 16-bit heights, and the lowest and
//! highest height of every block of cells.

use atlas_jobs::JobSystem;

/// Metres of one height step.
// fixed: 65 536 steps cover 512 m, and every height is exact in 32-bit floats
pub const STEP: f64 = 1.0 / 128.0;
/// Cells along the side of the smallest block with a known lowest and highest height.
// fixed: the patch of the smallest level of the grid (`grid::QUADS`)
pub const BLOCK: usize = 8;

/// The lowest and highest height step of one block.
type Span = [u16; 2];

/// A square height field.
#[derive(Clone)]
pub struct Field {
    cells: usize,
    heights: Vec<u16>,
    /// The blocks of `BLOCK << level` cells, row by row, for each level up to one block.
    blocks: Vec<Vec<Span>>,
}

impl Field {
    /// A field of `cells` by `cells` cells (a power of two, at least [`BLOCK`]) from a function
    /// of the sample.
    pub fn from_fn(cells: usize, jobs: &JobSystem, f: impl Fn(usize, usize) -> u16 + Sync) -> Self {
        let stride = cells + 2;
        let rows: Vec<usize> = (0..=cells).collect();
        let rows = jobs.parallel_map(&rows, 8, |_, z| {
            (0..stride)
                .map(|x| f(x.min(cells), *z))
                .collect::<Vec<u16>>()
        });
        let mut blocks = Vec::new();
        let mut side = cells / BLOCK;
        while side > 0 {
            blocks.push(vec![[0, 0]; side * side]);
            side /= 2;
        }
        let mut field = Self {
            cells,
            heights: rows.concat(),
            blocks,
        };
        field.refresh([0, 0], [cells, cells]);
        field
    }

    /// Hills, plains and rough ground from a seed.
    pub fn generate(cells: usize, seed: u32, jobs: &JobSystem) -> Self {
        Self::from_fn(cells, jobs, |x, z| {
            let (x, z) = (x as f64, z as f64);
            let rough = (0.55 + noise(x / 1500.0, z / 1500.0, seed ^ 0x5bd1)).clamp(0.12, 1.0);
            let (mut height, mut amplitude, mut wave) = (240.0, 260.0, 2048.0);
            for octave in 0..10 {
                let part = amplitude * noise(x / wave, z / wave, seed.wrapping_add(octave));
                height += if octave < 2 { part } else { part * rough };
                amplitude *= 0.47;
                wave *= 0.5;
            }
            (height.clamp(40.0, 500.0) / STEP) as u16
        })
    }

    /// Cells along one side; also metres.
    pub fn cells(&self) -> usize {
        self.cells
    }

    /// Samples from one row to the next (even, so a row starts on a 32-bit word).
    pub fn stride(&self) -> usize {
        self.cells + 2
    }

    /// The height step of a sample.
    pub fn sample(&self, x: usize, z: usize) -> u16 {
        self.heights[z * self.stride() + x]
    }

    /// The samples of the rows `from..=to` as the GPU reads them.
    pub fn row_bytes(&self, from: usize, to: usize) -> Vec<u8> {
        let rows = &self.heights[from * self.stride()..(to + 1) * self.stride()];
        rows.iter().flat_map(|h| h.to_le_bytes()).collect()
    }

    /// The height in metres of the two triangles of cell (`cx`, `cz`) at (`x`, `z`) metres. The
    /// diagonal goes from the lowest to the highest corner, as in the grid.
    pub fn height_in(&self, cx: usize, cz: usize, x: f64, z: f64) -> f64 {
        let (u, v) = (x - cx as f64, z - cz as f64);
        let at = |i, j| f64::from(self.sample(cx + i, cz + j));
        let (low, high) = (at(0, 0), at(1, 1));
        let steps = if u >= v {
            let side = at(1, 0);
            low + u * (side - low) + v * (high - side)
        } else {
            let side = at(0, 1);
            low + v * (side - low) + u * (high - side)
        };
        steps * STEP
    }

    /// The height in metres at (`x`, `z`), with a point outside taken to the edge.
    pub fn height(&self, x: f64, z: f64) -> f64 {
        let side = self.cells as f64;
        let (x, z) = (x.clamp(0.0, side), z.clamp(0.0, side));
        let cell = |v: f64| (v as usize).min(self.cells - 1);
        self.height_in(cell(x), cell(z), x, z)
    }

    /// How many sizes of block there are.
    pub fn levels(&self) -> usize {
        self.blocks.len()
    }

    /// The lowest and highest height in metres of block (`bx`, `bz`) of `BLOCK << level` cells.
    pub fn span(&self, level: usize, bx: usize, bz: usize) -> [f64; 2] {
        let side = self.cells / (BLOCK << level);
        self.blocks[level][bz * side + bx].map(|h| f64::from(h) * STEP)
    }

    /// Presses a round hole into the ground and returns the first and last sample it changed.
    pub fn crater(&mut self, centre: [usize; 2], radius: usize, depth: f64) -> [[usize; 2]; 2] {
        let first = centre.map(|c| c.saturating_sub(radius));
        let last = centre.map(|c| (c + radius).min(self.cells));
        let stride = self.stride();
        for z in first[1]..=last[1] {
            for x in first[0]..=last[0] {
                let away = x.abs_diff(centre[0]).pow(2) + z.abs_diff(centre[1]).pow(2);
                let part = 1.0 - away as f64 / (radius * radius) as f64;
                if part > 0.0 {
                    let down = (depth * part / STEP) as u16;
                    let height = &mut self.heights[z * stride + x];
                    *height = height.saturating_sub(down);
                }
            }
        }
        self.refresh(first, last);
        [first, last]
    }

    /// Bytes of the heights, and of the blocks.
    pub fn bytes(&self) -> [usize; 2] {
        let blocks: usize = self.blocks.iter().map(Vec::len).sum();
        [
            self.heights.len() * size_of::<u16>(),
            blocks * size_of::<Span>(),
        ]
    }

    /// Reads the blocks that hold the samples `first..=last` again.
    pub fn refresh(&mut self, first: [usize; 2], last: [usize; 2]) {
        for level in 0..self.blocks.len() {
            let size = BLOCK << level;
            let side = self.cells / size;
            // A sample on the edge of a block belongs to the block before it too.
            let from = first.map(|v| v.saturating_sub(1) / size);
            let to = last.map(|v| (v / size).min(side - 1));
            for bz in from[1]..=to[1] {
                for bx in from[0]..=to[0] {
                    let span = if level == 0 {
                        self.lowest_and_highest(bx, bz)
                    } else {
                        let (fine, row) = (&self.blocks[level - 1], side * 2);
                        let part = |i, j| fine[(bz * 2 + j) * row + bx * 2 + i];
                        [part(0, 0), part(1, 0), part(0, 1), part(1, 1)]
                            .into_iter()
                            .fold([u16::MAX, 0], |a, b| [a[0].min(b[0]), a[1].max(b[1])])
                    };
                    self.blocks[level][bz * side + bx] = span;
                }
            }
        }
    }

    fn lowest_and_highest(&self, bx: usize, bz: usize) -> Span {
        let mut span = [u16::MAX, 0];
        for z in bz * BLOCK..=(bz + 1) * BLOCK {
            let row = z * self.stride() + bx * BLOCK;
            for h in &self.heights[row..=row + BLOCK] {
                span = [span[0].min(*h), span[1].max(*h)];
            }
        }
        span
    }
}

/// Gradient noise in about -0.7 to 0.7, from whole-number hashes and basic arithmetic only.
fn noise(x: f64, z: f64, seed: u32) -> f64 {
    let (cx, cz) = (x.floor(), z.floor());
    let (u, v) = (x - cx, z - cz);
    let corner = |i: f64, j: f64| {
        let mut h = seed.wrapping_mul(0x9e37_79b9)
            ^ ((cx + i) as i32).cast_unsigned().wrapping_mul(0x85eb_ca6b)
            ^ ((cz + j) as i32).cast_unsigned().wrapping_mul(0xc2b2_ae35);
        h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
        h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
        h ^= h >> 15;
        let gx = f64::from(h & 0xffff) / 32_767.5 - 1.0;
        let gz = f64::from(h >> 16) / 32_767.5 - 1.0;
        gx * (u - i) + gz * (v - j)
    };
    let fade = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let mix = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let low = mix(corner(0.0, 0.0), corner(1.0, 0.0), fade(u));
    let high = mix(corner(0.0, 1.0), corner(1.0, 1.0), fade(u));
    mix(low, high, fade(v))
}
