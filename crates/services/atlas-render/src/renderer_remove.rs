//! Taking meshes, textures and materials out of the renderer (RO-1). An id used after its
//! removal is refused, also when another object took its place ([`crate::Slots`]). Removing what
//! a frame still being drawn uses is safe: the graphics layer keeps its memory until the GPU is
//! done with that frame.

use atlas_core::{err, Result};

use super::Renderer;
use crate::errors::{TEXTURE_IN_USE, UNKNOWN_MATERIAL, UNKNOWN_MESH, UNKNOWN_TEXTURE};

impl Renderer {
    /// Frees mesh `id`, with its skin and palette. An outline queued for it draws nothing.
    ///
    /// # Errors
    /// `ATL-RENDER-0003` for an id that names no mesh (never added, or removed before).
    pub fn remove_mesh(&mut self, id: usize) -> Result<()> {
        if self.meshes.remove(id).is_none() {
            return Err(err!(UNKNOWN_MESH, mesh = id, count = self.meshes.len()));
        }
        self.skins.remove(id);
        self.batch.still.forget(|item| item.mesh == id);
        Ok(())
    }

    /// Frees texture `id`, and the view drawn in its place if there is one. Remove the
    /// materials that sample it first.
    ///
    /// # Errors
    /// `ATL-RENDER-0011` for an id that names no texture; `ATL-RENDER-0019` while a material
    /// samples it (nothing is removed).
    pub fn remove_texture(&mut self, id: usize) -> Result<()> {
        if !self.textures.contains(id) {
            let count = self.textures.len();
            return Err(err!(UNKNOWN_TEXTURE, texture = id, count = count));
        }
        if let Some(material) = self.materials.user_of(id) {
            return Err(err!(TEXTURE_IN_USE, texture = id, material = material));
        }
        self.textures.remove(id);
        self.views.live.retain(|_, view| view.slot != Some(id));
        self.materials.forget_texture(id);
        self.batch.still.forget(|item| item.texture == Some(id));
        Ok(())
    }

    /// Frees material `id`; its textures stay.
    ///
    /// # Errors
    /// `ATL-RENDER-0015` for an id that names no material.
    pub fn remove_material(&mut self, id: usize) -> Result<()> {
        if self.materials.remove(id) {
            self.batch.still.forget(|item| item.material == Some(id));
            return Ok(());
        }
        let count = self.materials.len();
        Err(err!(UNKNOWN_MATERIAL, material = id, count = count))
    }

    /// How many meshes there are.
    #[must_use]
    pub fn mesh_count(&self) -> usize {
        self.meshes.len()
    }

    /// How many textures there are.
    #[must_use]
    pub fn texture_count(&self) -> usize {
        self.textures.len()
    }

    /// The palette matrices held for the skinned meshes.
    #[cfg(test)]
    pub(crate) fn skin_matrices(&self) -> usize {
        self.skins.matrices()
    }

    /// The bind groups held for the materials.
    #[cfg(test)]
    pub(crate) fn material_groups(&self) -> usize {
        self.materials.group_count()
    }
}
