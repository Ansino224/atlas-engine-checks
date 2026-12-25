//! Recording of render passes and submission.

use std::ops::Range;

use atlas_core::{err, Result};

use crate::errors::UNSUPPORTED;
use crate::{
    BindGroup, Buffer, ColorAttachment, DepthAttachment, DepthLoad, Gpu, LoadOp, RenderPassDesc,
    RenderPipeline, Texture,
};

/// Targets and clear values of a render pass.
pub struct PassDesc<'a> {
    /// Colour target.
    pub color: &'a Texture,
    /// Clear colour (red, green, blue, alpha).
    pub clear: [f64; 4],
    /// Depth target, cleared to 1.0, if any.
    pub depth: Option<&'a Texture>,
    /// If set, `color` is multisampled and is resolved into this single-sample texture at the end
    /// of the pass (the multisampled contents are then discarded).
    pub resolve: Option<&'a Texture>,
}

/// Commands being recorded for one submission.
pub struct Frame {
    pub(crate) encoder: wgpu::CommandEncoder,
}

/// A render pass being recorded.
pub struct RenderPass<'a> {
    pass: wgpu::RenderPass<'a>,
}

impl Gpu {
    /// Starts recording commands.
    #[must_use]
    pub fn begin_frame(&self) -> Frame {
        Frame {
            encoder: self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default()),
        }
    }

    /// Submits recorded commands to the GPU.
    pub fn submit(&self, frame: Frame) {
        self.queue.submit(Some(frame.encoder.finish()));
    }
}

impl Frame {
    /// Begins a render pass; the pass ends when the returned value is dropped. The colour target
    /// is cleared to `desc.clear` and the depth target to 1.0 (the conventional depth).
    pub fn render_pass<'a>(&'a mut self, desc: &PassDesc<'a>) -> RenderPass<'a> {
        self.render_pass_with(desc, None)
    }

    pub(crate) fn render_pass_with<'a>(
        &'a mut self,
        desc: &PassDesc<'a>,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'a>>,
    ) -> RenderPass<'a> {
        let colors = [ColorAttachment {
            texture: desc.color,
            load: LoadOp::Clear(desc.clear),
            resolve: desc.resolve,
        }];
        let depth = desc.depth.map(|texture| DepthAttachment {
            texture,
            load: DepthLoad::Clear(1.0),
        });
        self.record(
            &RenderPassDesc {
                colors: &colors,
                depth,
            },
            timestamp_writes,
        )
    }

    /// Begins a render pass with its attachments as data: several colour targets (or none, for
    /// a depth-only pass), their load operations and the depth clear value.
    ///
    /// # Errors
    /// `ATL-RHI-0009` for more colour targets than the device allows, a depth texture as a
    /// colour target, a colour texture as the depth target, or an attachment that is more than
    /// one mip level of one layer (draw into [`Texture::layer`]).
    pub fn begin_pass<'a>(
        &'a mut self,
        gpu: &Gpu,
        desc: &RenderPassDesc<'_>,
    ) -> Result<RenderPass<'a>> {
        check_pass(gpu, desc)?;
        Ok(self.record(desc, None))
    }

    pub(crate) fn record<'a>(
        &'a mut self,
        desc: &RenderPassDesc<'_>,
        timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) -> RenderPass<'a> {
        let colors: Vec<Option<wgpu::RenderPassColorAttachment<'_>>> = desc
            .colors
            .iter()
            .map(|c| {
                Some(wgpu::RenderPassColorAttachment {
                    view: &c.texture.view,
                    depth_slice: None,
                    resolve_target: c.resolve.map(|texture| &texture.view),
                    ops: wgpu::Operations {
                        load: match c.load {
                            LoadOp::Clear([r, g, b, a]) => {
                                wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a })
                            }
                            LoadOp::Load => wgpu::LoadOp::Load,
                        },
                        store: if c.resolve.is_some() {
                            wgpu::StoreOp::Discard
                        } else {
                            wgpu::StoreOp::Store
                        },
                    },
                })
            })
            .collect();
        let depth = desc.depth.map(|d| wgpu::RenderPassDepthStencilAttachment {
            view: &d.texture.view,
            depth_ops: Some(wgpu::Operations {
                load: match d.load {
                    DepthLoad::Clear(value) => wgpu::LoadOp::Clear(value),
                    DepthLoad::Load => wgpu::LoadOp::Load,
                },
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        });
        RenderPass {
            pass: self
                .encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &colors,
                    depth_stencil_attachment: depth,
                    timestamp_writes,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime(),
        }
    }
}

/// The checks of [`Frame::begin_pass`] that the capability record answers.
pub(crate) fn check_pass(gpu: &Gpu, desc: &RenderPassDesc<'_>) -> Result<()> {
    let refuse = |detail: String| Err(err!(UNSUPPORTED, what = "render pass", detail = detail));
    let most = gpu.capabilities().limits.max_color_attachments;
    if u32::try_from(desc.colors.len()).map_or(true, |n| n > most) {
        return refuse(format!(
            "{} colour targets (the device allows {most})",
            desc.colors.len()
        ));
    }
    if let Some(c) = desc.colors.iter().find(|c| c.texture.format().is_depth()) {
        return refuse(format!("{:?} as a colour target", c.texture.format()));
    }
    if let Some(d) = desc.depth.filter(|d| !d.texture.format().is_depth()) {
        return refuse(format!("{:?} as the depth target", d.texture.format()));
    }
    let colors = desc.colors.iter();
    let whole = colors
        .flat_map(|c| [Some(c.texture), c.resolve])
        .chain([desc.depth.map(|d| d.texture)])
        .flatten()
        .find(|t| !t.is_one_image());
    if let Some(t) = whole {
        return refuse(format!(
            "{} layers and {} mip levels in one attachment (a pass draws into one of each)",
            t.layers(),
            t.mip_levels()
        ));
    }
    Ok(())
}

impl RenderPass<'_> {
    /// Selects the pipeline for the next draws.
    pub fn set_pipeline(&mut self, pipeline: &RenderPipeline) {
        self.pass.set_pipeline(&pipeline.pipeline);
    }

    /// Binds a group at slot 0.
    pub fn set_bind_group(&mut self, group: &BindGroup) {
        self.pass.set_bind_group(0, &group.group, &[]);
    }

    /// Binds a group at `slot`.
    pub fn set_bind_group_at(&mut self, slot: u32, group: &BindGroup) {
        self.pass.set_bind_group(slot, &group.group, &[]);
    }

    /// Draws the next draws into the rectangle of `width` by `height` pixels whose top-left
    /// corner is at (`x`, `y`) of the attachments, with the full depth range: clip space maps to
    /// that rectangle and nothing outside it is touched (a tile of an atlas). The rectangle must
    /// lie inside the attachments.
    pub fn set_viewport(&mut self, x: u32, y: u32, width: u32, height: u32) {
        #[expect(
            clippy::cast_precision_loss,
            reason = "attachment sides are far below 2^24"
        )]
        let [x, y, width, height] = [x, y, width, height].map(|v| v as f32);
        self.pass.set_viewport(x, y, width, height, 0.0, 1.0);
    }

    /// Binds a vertex buffer to a slot.
    pub fn set_vertex_buffer(&mut self, slot: u32, buffer: &Buffer) {
        self.pass.set_vertex_buffer(slot, buffer.inner.slice(..));
    }

    /// Binds an index buffer of `u32` indices.
    pub fn set_index_buffer(&mut self, buffer: &Buffer) {
        self.pass
            .set_index_buffer(buffer.inner.slice(..), wgpu::IndexFormat::Uint32);
    }

    /// Draws `vertices` vertices for each instance in `instances`.
    pub fn draw(&mut self, vertices: u32, instances: Range<u32>) {
        self.pass.draw(0..vertices, instances);
    }

    /// Draws `indices` indices for each instance in `instances`.
    pub fn draw_indexed(&mut self, indices: u32, instances: Range<u32>) {
        self.pass.draw_indexed(0..indices, 0, instances);
    }

    /// Draws with the four `u32` at `offset` of `buffer` ([`Gpu::draw_args`]) as they are when
    /// the GPU gets there, so an earlier compute pass can write them. The graphics library skips
    /// a draw past the end of the bound buffers, and one whose first instance is not 0 where the
    /// device cannot start at it ([`Gpu::supports_indirect_first_instance`]).
    ///
    /// # Errors
    /// `ATL-RHI-0014` for a buffer without [`crate::BufferUsage::INDIRECT`], an offset that is
    /// not a multiple of 4 or arguments past the end of the buffer; `ATL-RHI-0009` on a device
    /// that cannot run indirect calls. The pass stays usable.
    pub fn draw_indirect(&mut self, buffer: &Buffer, offset: u64) -> Result<()> {
        buffer.check_indirect("draw", offset, 16)?;
        self.pass.draw_indirect(&buffer.inner, offset);
        Ok(())
    }

    /// [`RenderPass::draw_indirect`] with the bound index buffer and the five words of
    /// [`Gpu::draw_indexed_args`].
    ///
    /// # Errors
    /// As [`RenderPass::draw_indirect`].
    pub fn draw_indexed_indirect(&mut self, buffer: &Buffer, offset: u64) -> Result<()> {
        buffer.check_indirect("indexed draw", offset, 20)?;
        self.pass.draw_indexed_indirect(&buffer.inner, offset);
        Ok(())
    }
}
