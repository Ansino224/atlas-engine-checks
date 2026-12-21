//! The layers drawn over the scene: debug lines, the ground grid and overlay triangles.

use atlas_math::{ToGpu, Vec3};
use atlas_rhi::Gpu;

use super::{bytes, line_buffer, DebugLine, Renderer, LINE_VERTEX_FLOATS};
use crate::grid::Grid;
use crate::layers::OverlayTriangle;
use crate::Camera;

impl Renderer {
    /// Queues a one-pixel line for the next [`Renderer::render`], which draws it after the
    /// meshes, tested against their depth, in flat colour (no lighting, exposure or tone curve)
    /// and then forgets it. Positions are world space in `f64`. A line with a non-finite end or
    /// colour is dropped.
    pub fn debug_line(&mut self, from: Vec3, to: Vec3, color: [f32; 4]) {
        let finite = from.is_finite() && to.is_finite() && color.iter().all(|c| c.is_finite());
        if finite {
            self.pending_lines.push(DebugLine { from, to, color });
        }
    }

    /// Queues the ground grid for the next [`Renderer::render`]: a pass over the scene on the
    /// plane y = 0, alpha blended, tested against the scene's depth and never written to it,
    /// with lines that stay one pixel wide and fade with distance and at a grazing view. It is
    /// drawn once and then forgotten, like the debug lines.
    pub fn set_grid(&mut self, grid: Grid) {
        if let Some(drawer) = &mut self.grid {
            drawer.pending = Some(grid);
        }
    }

    /// Queues a flat-coloured triangle for the overlay pass of the next [`Renderer::render`]:
    /// drawn over everything with alpha blending; the part hidden behind the scene's geometry
    /// is drawn at 35 percent of its alpha. A non-finite point or colour drops the triangle.
    pub fn overlay_triangle(&mut self, a: Vec3, b: Vec3, c: Vec3, color: [f32; 4]) {
        let finite = [a, b, c].iter().all(|p| p.is_finite()) && color.iter().all(|v| v.is_finite());
        if let Some(overlay) = self.overlay.as_mut().filter(|_| finite) {
            overlay.pending.push(OverlayTriangle {
                points: [a, b, c],
                color,
            });
        }
    }

    /// Number of debug lines queued for the next frame.
    #[must_use]
    pub fn pending_debug_lines(&self) -> usize {
        self.pending_lines.len()
    }

    pub(super) fn draw_lines(&self, pass: &mut atlas_rhi::RenderPass<'_>, vertices: u32) {
        let Some(lines) = &self.lines else {
            return;
        };
        pass.set_pipeline(&lines.pipeline);
        pass.set_bind_group(&lines.bind_group);
        pass.set_vertex_buffer(0, &lines.vertices);
        pass.draw(vertices, 0..1);
    }

    /// Uploads the queued lines (camera-relative, converted to `f32` only after the
    /// subtraction in `f64`), forgets them and returns the number of vertices to draw.
    pub(super) fn upload_lines(&mut self, gpu: &Gpu, camera: &Camera) -> u32 {
        let Some(lines) = &mut self.lines else {
            self.pending_lines.clear();
            return 0;
        };
        let mut data = Vec::with_capacity(self.pending_lines.len() * 2 * LINE_VERTEX_FLOATS);
        for line in self.pending_lines.drain(..) {
            for end in [line.from, line.to] {
                let relative = (end - camera.position).to_gpu();
                data.extend([relative.x, relative.y, relative.z]);
                data.extend(line.color);
            }
        }
        let count = u64::try_from(data.len() / LINE_VERTEX_FLOATS).unwrap_or(0);
        if count > lines.capacity {
            lines.capacity = count.next_power_of_two();
            lines.vertices = line_buffer(gpu, lines.capacity);
        }
        if !data.is_empty() {
            gpu.write_buffer(&lines.vertices, 0, &bytes(&data));
        }
        u32::try_from(count).unwrap_or(u32::MAX)
    }
}
