//! The software painter: the reference renderer of the golden images.
//!
//! RGBA8 premultiplied, integer arithmetic only (see [`super::raster`] for the colour
//! pipeline), so a list gives the same bits on every machine. Every pixel is a function of the
//! list and its own position, which is what makes a partial paint inside a damage rectangle
//! equal to the same pixels of a full paint, and a batched execution equal to the plain one.

use std::time::Instant;

use atlas_ui_style::Rgba;

use crate::layout::PhysRect;
use crate::paint::bands::{images_of, BandFrame, BandRunner, GlyphTable, BAND_PIXELS};
use crate::paint::batch::{plan_batches, BatchPlan, ClipEntry, PlanItem};
use crate::paint::geom::{bottom, grow, intersect, is_empty, right};
use crate::paint::list::{DrawCmd, DrawList, Fill, Filter, Fit, GlyphRunId, ImageHandle};
use crate::paint::profile::{PaintProfile, Phase};
use crate::paint::raster::{
    div255, gradient_at, line_coverage, over, premul, scale4, shadow_alpha, RRect,
};
use crate::paint::sample::{bilinear, fit_dest, nearest, tint_px};
use crate::paint::span::{
    blit_rows, border_strips, fill_rounded, fill_rows, round_border_parts, Target,
};
use crate::paint::surface::{GlyphSource, ImageSource, PaintStats, Surface, UiPainter};

/// The deterministic software painter.
pub struct SoftPainter {
    batching: bool,
    reference: bool,
    profiling: bool,
    profile: PaintProfile,
    glyphs: Option<Box<dyn GlyphSource>>,
    images: Option<Box<dyn ImageSource>>,
    runner: Option<Box<dyn BandRunner>>,
    band_pixels: i64,
    /// Filled again every paint; kept for its memory.
    glyph_table: GlyphTable,
}

impl Default for SoftPainter {
    fn default() -> Self {
        Self {
            batching: false,
            reference: false,
            profiling: false,
            profile: PaintProfile::default(),
            glyphs: None,
            images: None,
            runner: None,
            band_pixels: BAND_PIXELS,
            glyph_table: GlyphTable::default(),
        }
    }
}

impl SoftPainter {
    /// A painter with no glyph or image source (glyph runs and images draw nothing).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets where glyph bitmaps come from.
    #[must_use]
    pub fn with_glyphs(mut self, source: Box<dyn GlyphSource>) -> Self {
        self.glyphs = Some(source);
        self
    }

    /// Drops the glyph pictures kept only to be fast ([`GlyphSource::trim`]).
    pub fn trim(&mut self) {
        if let Some(glyphs) = &mut self.glyphs {
            glyphs.trim();
        }
    }

    /// Sets where image texels come from.
    #[must_use]
    pub fn with_images(mut self, source: Box<dyn ImageSource>) -> Self {
        self.images = Some(source);
        self
    }

    /// Sets what paints the row bands of a large damage (see [`super::bands`]); without one the
    /// calling thread paints everything.
    #[must_use]
    pub fn with_bands(mut self, runner: Box<dyn BandRunner>) -> Self {
        self.runner = Some(runner);
        self
    }

    /// The pixels worth a band, so a small test surface can be split.
    #[cfg(test)]
    pub(crate) fn set_band_pixels(&mut self, pixels: i64) {
        self.band_pixels = pixels;
    }

    /// Executes through the batch plan instead of the list order (same pixels, see the tests).
    pub fn set_batching(&mut self, on: bool) {
        self.batching = on;
    }

    /// Paints every command through the general per-pixel path, with no fast path and no
    /// culling: the oracle the fast paths are tested against.
    #[cfg(test)]
    pub(crate) fn set_reference(&mut self, on: bool) {
        self.reference = on;
    }

    /// Measures where the time of each paint goes (see [`SoftPainter::profile`]). Off by
    /// default: no clock is read.
    pub fn set_profiling(&mut self, on: bool) {
        self.profiling = on;
    }

    /// The breakdown of the last paint; all zero unless profiling is on. The rows of a paint split
    /// into bands add up the time of every thread.
    #[must_use]
    pub fn profile(&self) -> &PaintProfile {
        &self.profile
    }
}

impl UiPainter for SoftPainter {
    fn paint(&mut self, list: &DrawList, surface: &mut Surface, damage: &[PhysRect]) -> PaintStats {
        let started = self.profiling.then(Instant::now);
        let bounds = surface.bounds();
        let damage: Vec<PhysRect> = damage
            .iter()
            .filter_map(|d| intersect(*d, bounds))
            .collect();
        let plan = self.batching.then(|| plan_batches(list));
        let mut stats = PaintStats {
            commands: list.cmds.len(),
            batches: plan.as_ref().map_or(0, BatchPlan::batch_count),
            damage_rects: damage.len(),
            pixels_written: 0,
        };
        self.glyph_table
            .resolve(list, &damage, surface.scale, self.glyphs.as_deref_mut());
        let mut profile = PaintProfile::default();
        if let Some(t) = started {
            profile.add(Phase::GlyphSource, t.elapsed(), 0);
            profile.calls[Phase::GlyphSource as usize] = self.glyph_table.len() as u64;
        }
        let frame = BandFrame {
            list,
            plan,
            images: images_of(list, &damage, self.images.as_deref()),
            glyphs: &self.glyph_table,
            damage,
            reference: self.reference,
            profiling: self.profiling,
        };
        let threads = self.runner.as_ref().map_or(1, |r| r.threads());
        let mut bands = frame.split(surface, threads, self.band_pixels);
        if let (Some(runner), true) = (&self.runner, bands.len() > 1) {
            runner.run(&mut bands);
        }
        for band in &mut bands {
            if !band.is_painted() {
                band.paint();
            }
            stats.pixels_written += band.written;
            profile.merge(&band.profile);
        }
        if self.profiling {
            self.profile = profile;
        }
        stats
    }
}

/// Some rows of a surface.
pub(super) struct Rows<'a> {
    pub data: &'a mut [u8],
    pub stride: usize,
    /// The surface row `data` starts at.
    pub top: i32,
}

/// Clears `area`, which is inside `rows`, and replays the list in it; returns the pixel writes.
pub(super) fn replay(
    frame: &BandFrame<'_>,
    rows: &mut Rows<'_>,
    area: PhysRect,
    mut prof: Option<&mut PaintProfile>,
) -> u64 {
    let clearing = prof.is_some().then(Instant::now);
    clear(rows, area);
    if let (Some(t), Some(p)) = (clearing, prof.as_deref_mut()) {
        p.add(Phase::Clear, t.elapsed(), 0);
    }
    let mut run = Run {
        frame,
        rows: Rows {
            data: &mut *rows.data,
            stride: rows.stride,
            top: rows.top,
        },
        layers: Vec::new(),
        stack: Vec::new(),
        clip: area,
        rounded: Vec::new(),
        scissor: area,
        written: 0,
        prof,
    };
    match &frame.plan {
        Some(p) => run.exec_plan(frame.list, p),
        None => run.exec_list(frame.list),
    }
    run.finish();
    run.written
}

fn clear(rows: &mut Rows<'_>, area: PhysRect) {
    let (x0, x1) = (area.x as usize * 4, (area.x + area.w) as usize * 4);
    for y in area.y..area.y + area.h {
        let row = (y - rows.top) as usize * rows.stride;
        rows.data[row + x0..row + x1].fill(0);
    }
}

struct Layer {
    rect: PhysRect,
    data: Vec<u8>,
    alpha: u8,
}

struct Run<'a> {
    frame: &'a BandFrame<'a>,
    rows: Rows<'a>,
    layers: Vec<Layer>,
    stack: Vec<ClipEntry>,
    clip: PhysRect,
    rounded: Vec<RRect>,
    scissor: PhysRect,
    written: u64,
    prof: Option<&'a mut PaintProfile>,
}

/// The profile row of a drawing command.
fn phase_of(cmd: &DrawCmd) -> Phase {
    match cmd {
        DrawCmd::Rect {
            radii,
            fill: Fill::Solid(c),
            ..
        } if radii.iter().all(|r| *r == 0) => {
            if c.a == 255 {
                Phase::OpaqueFill
            } else {
                Phase::BlendedFill
            }
        }
        DrawCmd::Shadow { .. } => Phase::Shadow,
        DrawCmd::Image { .. } => Phase::Image,
        DrawCmd::GlyphRun { .. } => Phase::GlyphBlit,
        DrawCmd::Line { .. } | DrawCmd::Polyline { .. } => Phase::Line,
        _ => Phase::Shape,
    }
}

fn entry_rect(e: &ClipEntry) -> PhysRect {
    PhysRect {
        x: e.rect[0],
        y: e.rect[1],
        w: e.rect[2],
        h: e.rect[3],
    }
}

const NOTHING: PhysRect = PhysRect {
    x: 0,
    y: 0,
    w: 0,
    h: 0,
}; // fixed: the empty rectangle

impl Run<'_> {
    fn exec_list(&mut self, list: &DrawList) {
        for cmd in &list.cmds {
            match *cmd {
                DrawCmd::PushClip { rect, radii } => {
                    self.stack.push(ClipEntry {
                        rect: [rect.x, rect.y, rect.w, rect.h],
                        radii,
                    });
                    self.recompute_clip();
                }
                DrawCmd::PopClip => {
                    if self.stack.pop().is_some() {
                        self.recompute_clip();
                    }
                }
                DrawCmd::PushOpacity { alpha } => self.timed_layer(Some(alpha)),
                DrawCmd::PopOpacity => self.timed_layer(None),
                _ => self.draw(*cmd, &list.points),
            }
        }
    }

    fn exec_plan(&mut self, list: &DrawList, plan: &BatchPlan) {
        for item in &plan.items {
            match item {
                PlanItem::Batch(b) => {
                    self.set_clip(&plan.clips[b.clip as usize]);
                    let ids = &plan.order[b.first as usize..(b.first + b.len) as usize];
                    for i in ids {
                        self.draw(list.cmds[*i as usize], &list.points);
                    }
                }
                PlanItem::PushOpacity { alpha, clip } => {
                    self.set_clip(&plan.clips[*clip as usize]);
                    self.timed_layer(Some(*alpha));
                }
                PlanItem::PopOpacity => self.timed_layer(None),
            }
        }
    }

    /// Closes the groups a list left open.
    fn finish(&mut self) {
        while !self.layers.is_empty() {
            self.timed_layer(None);
        }
    }

    fn set_clip(&mut self, entries: &[ClipEntry]) {
        self.stack.clear();
        self.stack.extend_from_slice(entries);
        self.recompute_clip();
    }

    fn recompute_clip(&mut self) {
        let mut c = Some(self.scissor);
        for e in &self.stack {
            c = c.and_then(|c| intersect(c, entry_rect(e)));
        }
        self.clip = c.unwrap_or(NOTHING);
        self.rounded = self
            .stack
            .iter()
            .filter(|e| e.radii.iter().any(|r| *r > 0))
            .map(|e| RRect::new(entry_rect(e), e.radii))
            .collect();
    }

    /// Where drawing can reach now: the clip, inside the open group.
    fn area(&self) -> Option<PhysRect> {
        let mut a = self.clip;
        if let Some(l) = self.layers.last() {
            a = intersect(a, l.rect)?;
        }
        (!is_empty(a)).then_some(a)
    }

    /// Opens (`Some(alpha)`) or closes an opacity group, under the profile when it is on.
    fn timed_layer(&mut self, open: Option<u8>) {
        let started = self.prof.is_some().then(Instant::now);
        let before = self.written;
        match open {
            Some(alpha) => self.push_layer(alpha),
            None => self.pop_layer(),
        }
        if let (Some(t), Some(p)) = (started, self.prof.as_deref_mut()) {
            p.add(Phase::Layer, t.elapsed(), self.written - before);
        }
    }

    fn push_layer(&mut self, alpha: u8) {
        let rect = self.area().unwrap_or(NOTHING);
        let data = vec![0; rect.w.max(0) as usize * rect.h.max(0) as usize * 4];
        self.layers.push(Layer { rect, data, alpha });
    }

    fn pop_layer(&mut self) {
        let Some(layer) = self.layers.pop() else {
            return;
        };
        if is_empty(layer.rect) {
            return;
        }
        let (buf, stride, ox, oy) = self.target();
        let w = layer.rect.w as usize;
        let mut count = 0;
        for y in 0..layer.rect.h {
            for x in 0..layer.rect.w {
                let i = (y as usize * w + x as usize) * 4;
                let p = [
                    layer.data[i],
                    layer.data[i + 1],
                    layer.data[i + 2],
                    layer.data[i + 3],
                ];
                let s = scale4(p, u32::from(layer.alpha));
                if s[3] == 0 {
                    continue;
                }
                let at = (layer.rect.y + y - oy) as usize * stride
                    + (layer.rect.x + x - ox) as usize * 4;
                over(&mut buf[at..at + 4], s);
                count += 1;
            }
        }
        self.written += count;
    }

    fn target(&mut self) -> (&mut [u8], usize, i32, i32) {
        match self.layers.last_mut() {
            Some(l) => (
                &mut l.data,
                l.rect.w.max(0) as usize * 4,
                l.rect.x,
                l.rect.y,
            ),
            None => (&mut *self.rows.data, self.rows.stride, 0, self.rows.top),
        }
    }

    /// Blends `f(x, y)` (a premultiplied source with the shape coverage in it) over every
    /// pixel of `area` that the clip reaches, skipping `hole` where `f` is known to be empty.
    fn fill_region(
        &mut self,
        area: PhysRect,
        hole: Option<PhysRect>,
        mut f: impl FnMut(i32, i32) -> [u8; 4],
    ) {
        let Some(reach) = self.area() else {
            return;
        };
        let Some(area) = intersect(area, reach) else {
            return;
        };
        let rounded = std::mem::take(&mut self.rounded);
        let (buf, stride, ox, oy) = self.target();
        let mut count = 0u64;
        for y in area.y..area.y + area.h {
            let hole_row = hole.filter(|h| y >= h.y && i64::from(y) < bottom(*h));
            let mut x = area.x;
            let end = area.x + area.w;
            while x < end {
                if let Some(h) = hole_row {
                    if x >= h.x && i64::from(x) < right(h) {
                        x = i32::try_from(right(h)).unwrap_or(end);
                        continue;
                    }
                }
                let mut s = f(x, y);
                if s[3] != 0 {
                    if !rounded.is_empty() {
                        let k = rounded
                            .iter()
                            .fold(255, |k, rr| div255(k * rr.coverage(x, y)));
                        s = scale4(s, k);
                    }
                    if s[3] != 0 {
                        let at = (y - oy) as usize * stride + (x - ox) as usize * 4;
                        over(&mut buf[at..at + 4], s);
                        count += 1;
                    }
                }
                x += 1;
            }
        }
        self.written += count;
        self.rounded = rounded;
    }

    fn draw(&mut self, cmd: DrawCmd, points: &[[i32; 2]]) {
        let Some(bounds) = cmd.bounds(points) else {
            return;
        };
        if self.area().and_then(|a| intersect(a, bounds)).is_none() {
            // Culled: no command draws outside its bounds, so nothing of it reaches the
            // damage or the clip. Its cost stays in the replay row of the profile.
            if let Some(p) = self.prof.as_deref_mut() {
                p.calls[Phase::Replay as usize] += 1;
            }
            if self.frame.reference {
                let prof = self.prof.take();
                self.draw_cmd(cmd, bounds, points);
                self.prof = prof;
            }
            return;
        }
        if self.prof.is_none() {
            return self.draw_cmd(cmd, bounds, points);
        }
        let (started, before) = (Instant::now(), self.written);
        self.draw_cmd(cmd, bounds, points);
        if let Some(p) = self.prof.as_deref_mut() {
            p.add(phase_of(&cmd), started.elapsed(), self.written - before);
        }
    }

    fn draw_cmd(&mut self, cmd: DrawCmd, bounds: PhysRect, points: &[[i32; 2]]) {
        match cmd {
            DrawCmd::Rect { rect, radii, fill } => self.draw_rect(rect, radii, fill),
            DrawCmd::Border {
                rect,
                widths,
                radii,
                color,
            } => self.draw_border(rect, widths, radii, color),
            DrawCmd::Shadow {
                rect,
                radii,
                blur,
                spread,
                offset,
                color,
            } => {
                let caster = RRect::new(rect, radii);
                let mut shape = grow(rect, i32::from(spread));
                shape.x = shape.x.saturating_add(i32::from(offset[0]));
                shape.y = shape.y.saturating_add(i32::from(offset[1]));
                let widen = |r: u16| {
                    u16::try_from((i32::from(r) + i32::from(spread)).max(0)).unwrap_or(u16::MAX)
                };
                let shape = RRect::new(shape, radii.map(widen));
                let src = premul(color);
                self.fill_region(bounds, caster.solid_core(), |x, y| {
                    let a = shadow_alpha(&shape, x, y, blur);
                    if a == 0 {
                        return [0; 4];
                    }
                    scale4(src, div255(a * (255 - caster.coverage(x, y))))
                });
            }
            DrawCmd::Image {
                rect,
                image,
                uv,
                tint,
                fit,
                filter,
            } => self.draw_image(rect, image, uv, tint, fit, filter),
            DrawCmd::GlyphRun {
                origin,
                color,
                run,
                clip,
            } => self.draw_glyphs(origin, color, run, clip),
            DrawCmd::Line { a, b, width, color } => {
                let src = premul(color);
                let pts = [a, b];
                self.fill_region(bounds, None, |x, y| {
                    scale4(src, line_coverage(&pts, width, false, x, y))
                });
            }
            DrawCmd::Polyline {
                first,
                len,
                width,
                color,
                centred,
            } => {
                let start = first as usize;
                let end = start.saturating_add(len as usize).min(points.len());
                let src = premul(color);
                let pts = &points[start..end];
                self.fill_region(bounds, None, |x, y| {
                    scale4(src, line_coverage(pts, width, centred, x, y))
                });
            }
            DrawCmd::Clear { rect } => self.draw_clear(rect),
            _ => {}
        }
    }

    /// Makes the pixels of `rect` the clip reaches transparent; under a rounded clip each pixel
    /// keeps the part the clip does not cover.
    fn draw_clear(&mut self, rect: PhysRect) {
        let Some(area) = self.area().and_then(|a| intersect(a, rect)) else {
            return;
        };
        let rounded = std::mem::take(&mut self.rounded);
        let (buf, stride, ox, oy) = self.target();
        let mut count = 0u64;
        for y in area.y..area.y + area.h {
            for x in area.x..area.x + area.w {
                let at = (y - oy) as usize * stride + (x - ox) as usize * 4;
                let px = &mut buf[at..at + 4];
                if rounded.is_empty() {
                    px.fill(0);
                } else {
                    let k = rounded
                        .iter()
                        .fold(255, |k, rr| div255(k * rr.coverage(x, y)));
                    let kept = scale4([px[0], px[1], px[2], px[3]], 255 - k);
                    px.copy_from_slice(&kept);
                }
                count += 1;
            }
        }
        self.written += count;
        self.rounded = rounded;
    }

    fn draw_rect(&mut self, rect: PhysRect, radii: [u16; 4], fill: Fill) {
        let shape = RRect::new(rect, radii);
        match fill {
            Fill::Solid(c) => {
                let src = premul(c);
                if self.fast() {
                    return self.fill_fast(rect, &shape, radii, src);
                }
                self.fill_region(rect, None, |x, y| scale4(src, shape.coverage(x, y)));
            }
            Fill::Linear(g) => {
                self.fill_region(rect, None, |x, y| {
                    let k = shape.coverage(x, y);
                    if k == 0 {
                        return [0; 4];
                    }
                    scale4(premul(gradient_at(&g, x - rect.x, y - rect.y)), k)
                });
            }
        }
    }

    /// Whether the row fast paths apply: not the reference painter, and no rounded clip
    /// (which would scale the coverage of every pixel).
    fn fast(&self) -> bool {
        !self.frame.reference && self.rounded.is_empty()
    }

    /// A solid fill of a rectangle through the row paths (same pixels as `fill_region`).
    fn fill_fast(&mut self, rect: PhysRect, shape: &RRect, radii: [u16; 4], src: [u8; 4]) {
        if src[3] == 0 {
            return;
        }
        let Some(area) = self.area().and_then(|a| intersect(rect, a)) else {
            return;
        };
        let max_r = crate::paint::geom::clamp_radii(radii, rect)
            .into_iter()
            .max()
            .map_or(0, i32::from);
        let (buf, stride, ox, oy) = self.target();
        let mut t = Target {
            buf,
            stride,
            origin: [ox, oy],
        };
        self.written += if max_r == 0 {
            fill_rows(&mut t, area, src)
        } else {
            fill_rounded(&mut t, area, shape, rect, max_r, src)
        };
    }

    fn draw_border(&mut self, rect: PhysRect, widths: [u16; 4], radii: [u16; 4], color: Rgba) {
        if self.fast() && radii == [0; 4] {
            let src = premul(color);
            for strip in border_strips(rect, widths) {
                self.fill_fast(strip, &RRect::new(strip, [0; 4]), [0; 4], src);
            }
            return;
        }
        let [wl, wt, wr, wb] = widths.map(i32::from);
        let outer = RRect::new(rect, radii);
        let inner_rect = PhysRect {
            x: rect.x + wl,
            y: rect.y + wt,
            w: rect.w - wl - wr,
            h: rect.h - wt - wb,
        };
        let radii = crate::paint::geom::clamp_radii(radii, rect);
        let shrink =
            |r: u16, a: i32, b: i32| u16::try_from((i32::from(r) - a.max(b)).max(0)).unwrap_or(0);
        let inner = (!is_empty(inner_rect)).then(|| {
            RRect::new(
                inner_rect,
                [
                    shrink(radii[0], wl, wt),
                    shrink(radii[1], wr, wt),
                    shrink(radii[2], wr, wb),
                    shrink(radii[3], wl, wb),
                ],
            )
        });
        let hole = inner.and_then(|i| i.solid_core());
        let src = premul(color);
        let ring = |x: i32, y: i32| {
            let oc = outer.coverage(x, y);
            if oc == 0 {
                return [0; 4];
            }
            let ic = inner.map_or(0, |i| i.coverage(x, y));
            scale4(src, div255(oc * (255 - ic)))
        };
        // Between the corners the ring is four strips of full coverage.
        if let Some(inner) = inner.filter(|_| self.fast()) {
            let (strips, corners) =
                round_border_parts(rect, inner_rect, outer.straight(), inner.straight());
            for strip in strips {
                self.fill_fast(strip, &RRect::new(strip, [0; 4]), [0; 4], src);
            }
            for corner in corners {
                self.fill_region(corner, None, ring);
            }
            return;
        }
        self.fill_region(rect, hole, ring);
    }

    fn draw_glyphs(&mut self, origin: [i32; 2], color: Rgba, run: GlyphRunId, clip: PhysRect) {
        // The table was filled before the bands: nothing is asked of the source here.
        let Some(bm) = self.frame.glyphs.get(run) else {
            return;
        };
        let rect = PhysRect {
            x: origin[0].saturating_add(bm.left),
            y: origin[1].saturating_add(bm.top),
            w: i32::try_from(bm.width).unwrap_or(0),
            h: i32::try_from(bm.height).unwrap_or(0),
        };
        let Some(area) = intersect(rect, clip) else {
            return;
        };
        let src = premul(color);
        let width = bm.width as usize;
        if self.fast() {
            let Some(area) = self.area().and_then(|a| intersect(area, a)) else {
                return;
            };
            let (buf, stride, ox, oy) = self.target();
            let mut t = Target {
                buf,
                stride,
                origin: [ox, oy],
            };
            let first = (area.y - rect.y) as usize * width + (area.x - rect.x) as usize;
            let alpha = bm.alpha.get(first..).unwrap_or_default();
            self.written += blit_rows(&mut t, area, alpha, width, src);
            return;
        }
        self.fill_region(area, None, |x, y| {
            let i = (y - rect.y) as usize * width + (x - rect.x) as usize;
            bm.alpha
                .get(i)
                .map_or([0; 4], |a| scale4(src, u32::from(*a)))
        });
    }

    fn draw_image(
        &mut self,
        rect: PhysRect,
        handle: ImageHandle,
        uv: [u32; 4],
        tint: Rgba,
        fit: Fit,
        filter: Filter,
    ) {
        let Some(view) = self.frame.image(handle) else {
            return;
        };
        if view.width == 0
            || view.height == 0
            || view.rgba.len() < view.width as usize * view.height as usize * 4
        {
            return;
        }
        let span = |a: u32, b: u32, n: u32| -> i64 {
            ((i64::from(b) - i64::from(a)) * i64::from(n) + 32768) >> 16
        };
        let iw = span(uv[0], uv[2], view.width).max(1);
        let ih = span(uv[1], uv[3], view.height).max(1);
        let dest = fit_dest(rect, fit, iw, ih);
        let Some(area) = intersect(dest, rect) else {
            return;
        };
        let (u0, v0) = (i64::from(uv[0]), i64::from(uv[1]));
        let (du, dv) = (i64::from(uv[2]) - u0, i64::from(uv[3]) - v0);
        let (dw, dh) = (i64::from(dest.w), i64::from(dest.h));
        self.fill_region(area, None, |x, y| {
            let uq = u0 + (2 * i64::from(x - dest.x) + 1) * du / (2 * dw);
            let vq = v0 + (2 * i64::from(y - dest.y) + 1) * dv / (2 * dh);
            let texel = match filter {
                Filter::Nearest => nearest(&view, uq, vq),
                Filter::Bilinear => bilinear(&view, uq, vq),
            };
            tint_px(texel, tint)
        });
    }
}
