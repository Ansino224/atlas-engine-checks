//! CPU glyph bitmaps: an exact-area coverage rasteriser over glyph outlines and a bounded cache.
//!
//! Curves are flattened with a fixed tolerance, points are rounded to 1/256 pixel and every
//! edge is accumulated in integers (area and cover per cell, split at cell borders), so the
//! bitmap of a glyph is bit-identical on every machine. There is no hinting. Overlapping
//! contours are filled by the absolute winding sum clamped to full coverage.

#![expect(
    clippy::many_single_char_names,
    reason = "geometry: x, y, dx, dy and the cell coordinates are the names the maths uses"
)]

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::face::{FontFace, FontId, PathSink};

/// Pixels are tracked in 1/256 units.
const FIX: i64 = 256; // fixed: sub-pixel resolution of the accumulation
/// Largest distance, in pixels, between a curve and the segments that replace it.
const FLATNESS: f32 = 0.01; // fixed: the inscribed polygon loses under 0.5 percent of a curve's area at text sizes
/// Most segments one curve is split into.
const MAX_SEGMENTS: u32 = 64; // fixed: bound on the work for a degenerate curve
/// Number of horizontal sub-pixel positions.
pub const SUBPIXEL_BUCKETS: u8 = 4; // fixed: the design of the glyph cache (quarter pixel)
/// Size in 1/64 pixel of a cache key.
const SIZE_STEP: f32 = 64.0; // fixed: size keys are rounded to 1/64 px (design section 4.3)

/// The coverage of a glyph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlyphBitmap {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Offset of the left edge from the glyph origin, pixels.
    pub left: i32,
    /// Offset of the top edge from the baseline, pixels, y down (negative above the baseline).
    pub top: i32,
    /// Coverage, `width * height` bytes, rows top to bottom.
    pub alpha: Vec<u8>,
}

/// Turns a glyph into a bitmap. The software painter uses these bitmaps; a GPU atlas would
/// use the same ones.
pub trait GlyphRasteriser {
    /// The bitmap of `glyph` at `size_px` per em, shifted right by `bucket / 4` pixel; `None`
    /// when the glyph has no outline (a space) or is missing.
    fn raster(
        &self,
        face: &dyn FontFace,
        glyph: u32,
        size_px: f32,
        bucket: u8,
    ) -> Option<GlyphBitmap>;
}

/// The own coverage rasteriser.
#[derive(Clone, Copy, Debug, Default)]
pub struct OutlineRasteriser;

type Pt = (i64, i64);

struct Flattener {
    scale: f32,
    dx: f32,
    segs: Vec<(Pt, Pt)>,
    start: Pt,
    last: Pt,
    last_f: (f32, f32),
}

impl Flattener {
    fn fix(&self, x: f32, y: f32) -> Pt {
        (
            ((x * self.scale + self.dx) * FIX as f32).round() as i64,
            ((-y * self.scale) * FIX as f32).round() as i64,
        )
    }

    fn push(&mut self, x: f32, y: f32) {
        let p = self.fix(x, y);
        if p != self.last {
            self.segs.push((self.last, p));
            self.last = p;
        }
        self.last_f = (x, y);
    }
}

/// Segments needed so a curve with second difference `dev2` squared (font units) stays within
/// `FLATNESS` pixels: the smallest `n` with `n^4 * FLATNESS^2 >= factor^2 * scale^2 * dev2`
/// (integer steps and products only, no square root, so the count is the same everywhere).
fn count(dev2: f32, factor: f32, scale: f32) -> u32 {
    let need = factor * factor * scale * scale * dev2;
    let mut n = 1u32;
    while n < MAX_SEGMENTS {
        let n2 = (n * n) as f32;
        if n2 * n2 * FLATNESS * FLATNESS >= need {
            break;
        }
        n += 1;
    }
    n
}

impl PathSink for Flattener {
    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        self.start = self.fix(x, y);
        self.last = self.start;
        self.last_f = (x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.push(x, y);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (x0, y0) = self.last_f;
        let (ax, ay) = (x0 - 2.0 * cx + x, y0 - 2.0 * cy + y);
        let dev = ax * ax + ay * ay;
        let n = count(dev, 0.25, self.scale);
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            self.push(
                u * u * x0 + 2.0 * u * t * cx + t * t * x,
                u * u * y0 + 2.0 * u * t * cy + t * t * y,
            );
        }
    }
    fn curve_to(&mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) {
        let (x0, y0) = self.last_f;
        let (a1x, a1y) = (x0 - 2.0 * c1x + c2x, y0 - 2.0 * c1y + c2y);
        let (a2x, a2y) = (c1x - 2.0 * c2x + x, c1y - 2.0 * c2y + y);
        let d1 = a1x * a1x + a1y * a1y;
        let d2 = a2x * a2x + a2y * a2y;
        let n = count(d1.max(d2), 0.75, self.scale);
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.push(
                a * x0 + b * c1x + c * c2x + d * x,
                a * y0 + b * c1y + c * c2y + d * y,
            );
        }
    }
    fn close(&mut self) {
        if self.last != self.start {
            self.segs.push((self.last, self.start));
            self.last = self.start;
        }
    }
}

/// Floor division for positive divisors.
fn fdiv(a: i64, b: i64) -> i64 {
    a.div_euclid(b)
}

struct Grid {
    w: usize,
    h: usize,
    stride: usize,
    acc: Vec<i32>,
}

impl Grid {
    /// Adds one piece of an edge that lies inside the cell column `cx` and the row `cy`;
    /// `dy` is the signed height covered and `xmid` the mean x inside the cell, both 1/256.
    fn cell(&mut self, cx: i64, cy: i64, dy: i64, xmid: i64) {
        let (cx, cy) = (cx as usize, cy as usize);
        if cy >= self.h || cx >= self.w {
            return;
        }
        let i = cy * self.stride + cx;
        let right = dy * xmid; // share that goes to the next cell, 1/65536
        self.acc[i] += (dy * FIX - right) as i32;
        self.acc[i + 1] += right as i32;
    }

    /// One edge, already clipped to one row.
    fn row_piece(&mut self, cy: i64, (xa, ya): Pt, (xb, yb): Pt, dir: i64) {
        // Split at every vertical cell border so each piece stays in one column.
        let (xl, xr) = (xa.min(xb), xa.max(xb));
        let first = fdiv(xl, FIX);
        let last = if xr == xl { first } else { fdiv(xr - 1, FIX) };
        if first == last {
            let cx = first;
            self.cell(cx, cy, dir * (yb - ya), xa.midpoint(xb) - cx * FIX);
            return;
        }
        let (mut px, mut py) = (xa, ya);
        let step = if xb > xa { 1 } else { -1 };
        let mut cx = if step > 0 { first } else { last };
        loop {
            let border = if step > 0 { (cx + 1) * FIX } else { cx * FIX };
            let reached = if step > 0 { border >= xb } else { border <= xb };
            let (nx, ny) = if reached {
                (xb, yb)
            } else {
                (border, ya + (yb - ya) * (border - xa) / (xb - xa))
            };
            self.cell(cx, cy, dir * (ny - py), px.midpoint(nx) - cx * FIX);
            if reached {
                break;
            }
            px = nx;
            py = ny;
            cx += step;
        }
    }

    fn edge(&mut self, a: Pt, b: Pt) {
        if a.1 == b.1 {
            return;
        }
        let (dir, p0, p1) = if a.1 < b.1 { (1, a, b) } else { (-1, b, a) };
        let (row0, row1) = (fdiv(p0.1, FIX), fdiv(p1.1 - 1, FIX));
        for cy in row0..=row1 {
            let (ya, yb) = (p0.1.max(cy * FIX), p1.1.min((cy + 1) * FIX));
            let x_at = |y: i64| p0.0 + (p1.0 - p0.0) * (y - p0.1) / (p1.1 - p0.1);
            self.row_piece(cy, (x_at(ya), ya), (x_at(yb), yb), dir);
        }
    }
}

impl GlyphRasteriser for OutlineRasteriser {
    fn raster(
        &self,
        face: &dyn FontFace,
        glyph: u32,
        size_px: f32,
        bucket: u8,
    ) -> Option<GlyphBitmap> {
        if !(size_px.is_finite() && size_px > 0.0) {
            return None;
        }
        let scale = face.metrics().scale(size_px);
        let mut f = Flattener {
            scale,
            dx: f32::from(bucket.min(SUBPIXEL_BUCKETS - 1)) / f32::from(SUBPIXEL_BUCKETS),
            segs: Vec::new(),
            start: (0, 0),
            last: (0, 0),
            last_f: (0.0, 0.0),
        };
        if !face.outline(glyph, &mut f) {
            return None;
        }
        f.close();
        if f.segs.is_empty() {
            return None;
        }
        let pts = f.segs.iter().flat_map(|s| [s.0, s.1]);
        let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
        for p in pts {
            x0 = x0.min(p.0);
            y0 = y0.min(p.1);
            x1 = x1.max(p.0);
            y1 = y1.max(p.1);
        }
        let (left, top) = (fdiv(x0, FIX), fdiv(y0, FIX));
        let (w, h) = (
            (x1 - left * FIX + FIX - 1) / FIX,
            (y1 - top * FIX + FIX - 1) / FIX,
        );
        let (w, h) = (w.max(1) as usize, h.max(1) as usize);
        let mut grid = Grid {
            w,
            h,
            stride: w + 1,
            acc: vec![0; (w + 1) * h],
        };
        for (a, b) in &f.segs {
            grid.edge(
                (a.0 - left * FIX, a.1 - top * FIX),
                (b.0 - left * FIX, b.1 - top * FIX),
            );
        }
        let mut alpha = Vec::with_capacity(w * h);
        for row in grid.acc.chunks(grid.stride) {
            let mut sum = 0i64;
            for v in &row[..w] {
                sum += i64::from(*v);
                let cov = sum.abs().min(FIX * FIX);
                alpha.push(((cov * 255 + FIX * FIX / 2) / (FIX * FIX)) as u8);
            }
        }
        Some(GlyphBitmap {
            width: w as u32,
            height: h as u32,
            left: left as i32,
            top: top as i32,
            alpha,
        })
    }
}

/// What identifies a cached bitmap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GlyphKey {
    /// The font.
    pub font: FontId,
    /// The glyph id.
    pub glyph: u32,
    /// The size in 1/64 pixel.
    pub size_q: u32,
    /// The horizontal sub-pixel bucket, 0 to 3.
    pub bucket: u8,
}

impl GlyphKey {
    /// The key of a glyph at a size in pixels and an x position (its fraction picks the bucket).
    pub fn new(font: FontId, glyph: u32, size_px: f32, x: f32) -> Self {
        let frac = x - x.floor();
        let bucket = ((frac * f32::from(SUBPIXEL_BUCKETS)) as u8).min(SUBPIXEL_BUCKETS - 1);
        Self {
            font,
            glyph,
            size_q: (size_px * SIZE_STEP).round() as u32,
            bucket,
        }
    }

    /// The size in pixels the key stands for.
    pub fn size_px(&self) -> f32 {
        self.size_q as f32 / SIZE_STEP
    }
}

/// A bounded cache of glyph bitmaps. It never holds more than `capacity` bytes of coverage;
/// when full, the least recently used bitmaps go first.
#[derive(Debug)]
pub struct GlyphCache {
    map: BTreeMap<GlyphKey, (Arc<GlyphBitmap>, u64)>,
    bytes: usize,
    capacity: usize,
    clock: u64,
    /// Lookups answered from the cache.
    pub hits: u64,
    /// Lookups that rasterised.
    pub misses: u64,
    /// Bitmaps dropped to stay inside the bound.
    pub evictions: u64,
}

impl GlyphCache {
    /// A cache that holds at most `capacity` bytes of coverage.
    pub fn new(capacity: usize) -> Self {
        Self {
            map: BTreeMap::new(),
            bytes: 0,
            capacity,
            clock: 0,
            hits: 0,
            misses: 0,
            evictions: 0,
        }
    }

    /// Bytes of coverage held now.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// Number of bitmaps held.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// True when nothing is cached.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// The bitmap for `key`, rasterised through `r` on a miss; `None` for a glyph with no outline.
    pub fn get(
        &mut self,
        r: &dyn GlyphRasteriser,
        face: &dyn FontFace,
        key: GlyphKey,
    ) -> Option<Arc<GlyphBitmap>> {
        self.clock += 1;
        if let Some(e) = self.map.get_mut(&key) {
            e.1 = self.clock;
            self.hits += 1;
            return Some(e.0.clone());
        }
        self.misses += 1;
        let bmp = Arc::new(r.raster(face, key.glyph, key.size_px(), key.bucket)?);
        self.bytes += bmp.alpha.len();
        self.map.insert(key, (bmp.clone(), self.clock));
        while self.bytes > self.capacity && self.map.len() > 1 {
            let oldest = self.map.iter().min_by_key(|(_, v)| v.1).map(|(k, _)| *k);
            let Some(k) = oldest else { break };
            if k == key {
                break;
            }
            if let Some(v) = self.map.remove(&k) {
                self.bytes -= v.0.alpha.len();
                self.evictions += 1;
            }
        }
        Some(bmp)
    }
}
