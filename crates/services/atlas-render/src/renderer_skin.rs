//! The renderer's skinned meshes: their palettes, the path that deforms them and its counts
//! (the machinery is in `skin.rs`).

use atlas_core::{err, Result};
use atlas_rhi::Gpu;

use super::Renderer;
use crate::errors::{INVALID_MESH, UNKNOWN_MESH};
use crate::skin::{SkinPath, SkinStats};

impl Renderer {
    /// Deforms skinned meshes on `path` from the next palette set ([`SkinPath::Gpu`] by
    /// default; always the CPU when the device refused the compute pipeline).
    pub fn set_skinning(&mut self, path: SkinPath) {
        self.skins.set_path(path);
    }

    /// Where skinned meshes are deformed.
    #[must_use]
    pub fn skinning(&self) -> SkinPath {
        self.skins.path
    }

    /// Sets the palette of the skinned mesh `mesh` (one model-times-inverse-bind matrix per
    /// joint, column-major, as `atlas_anim::skinning_palette` writes it): the next frame draws
    /// the mesh deformed by it, and the frames after keep that shape until another palette is
    /// set. A palette equal to the last one skins nothing. Its bounds (culling) follow the
    /// palette.
    ///
    /// # Errors
    /// `ATL-RENDER-0003` for an unknown mesh; `ATL-RENDER-0001` for a mesh without a skin, a
    /// palette shorter than the joints the mesh names, or a value that is not finite.
    pub fn set_skin_palette(&mut self, mesh: usize, palette: &[[f32; 16]]) -> Result<()> {
        let count = self.meshes.len();
        let Some(gpu_mesh) = self.meshes.get_mut(mesh) else {
            return Err(err!(UNKNOWN_MESH, mesh = mesh, count = count));
        };
        if !self.skins.has(mesh) {
            return Err(err!(
                INVALID_MESH,
                reason = format!("mesh {mesh} has no skin to set a palette for")
            ));
        }
        let (centre, radius) = self.skins.set_palette(mesh, palette)?;
        gpu_mesh.centre = centre;
        gpu_mesh.radius = radius;
        Ok(())
    }

    /// What the last frame did for skinned meshes.
    #[must_use]
    pub fn skin_stats(&self) -> SkinStats {
        self.skins.stats
    }

    /// Deforms the skinned meshes whose palette changed (the CPU path writes their vertices,
    /// the GPU path uploads the palettes once).
    pub(super) fn prepare_skins(&mut self, gpu: &Gpu) -> Result<()> {
        let meshes = &self.meshes;
        let vertices = |id| meshes.get(id).map(|m| &m.vertices);
        self.skins.prepare(gpu, &vertices, &mut self.off)
    }

    /// Whether the compute pipeline that skins was made.
    #[cfg(test)]
    pub(crate) fn has_skin_pipeline(&self) -> bool {
        self.skins.has_pipeline()
    }

    /// The vertex buffer of skinned mesh `mesh`, read back.
    #[cfg(test)]
    pub(crate) fn skinned_vertices(&self, gpu: &Gpu, mesh: usize) -> Result<Vec<f32>> {
        let buffer = &self
            .meshes
            .get(mesh)
            .ok_or_else(|| err!(UNKNOWN_MESH, mesh = mesh, count = self.meshes.len()))?
            .vertices;
        let bytes = gpu.read_buffer(buffer)?;
        Ok(bytes
            .chunks_exact(4)
            .map(|b| f32::from_ne_bytes([b[0], b[1], b[2], b[3]]))
            .collect())
    }
}
