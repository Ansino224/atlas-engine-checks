//! The outlines of a frame: queued by the caller, drawn into the mask by the `outline-mask`
//! pass and around it by the `outline` pass (see [`crate::outline`]).

use atlas_core::{err, Result};

use super::Renderer;
use crate::errors::UNKNOWN_MESH;
use crate::outline::Outline;

impl Renderer {
    /// Queues an outline of a mesh for the next [`Renderer::render`], which draws it over the
    /// scene around the mesh's silhouette, in flat colour, and then forgets it (like the debug
    /// lines). Where two outlines meet, the one queued last is drawn: queue the most important
    /// last. An outline with a non-finite matrix, colour or width is dropped.
    ///
    /// # Errors
    /// `ATL-RENDER-0003` if the mesh was not added, or was removed.
    pub fn outline(&mut self, outline: Outline) -> Result<()> {
        if !self.meshes.contains(outline.mesh) {
            return Err(err!(
                UNKNOWN_MESH,
                mesh = outline.mesh,
                count = self.meshes.len()
            ));
        }
        if let Some(drawer) = self.outline.as_mut().filter(|_| outline.is_finite()) {
            drawer.pending.push(outline);
        }
        Ok(())
    }

    /// Number of outlines queued for the next frame.
    #[must_use]
    pub fn pending_outlines(&self) -> usize {
        self.outline.as_ref().map_or(0, |o| o.pending.len())
    }

    /// Records the mask pass: every outlined mesh, flat, one instance each.
    pub(super) fn draw_outline_mask(&self, pass: &mut atlas_rhi::RenderPass<'_>) {
        let Some(outline) = &self.outline else {
            return;
        };
        outline.begin_mask(pass);
        for (i, o) in outline.drawn.iter().enumerate() {
            let (Some(mesh), Ok(at)) = (self.meshes.get(o.mesh), u32::try_from(i)) else {
                continue;
            };
            pass.set_vertex_buffer(0, &mesh.vertices);
            pass.set_index_buffer(&mesh.indices);
            pass.draw_indexed(mesh.index_count, at..at + 1);
        }
    }
}
