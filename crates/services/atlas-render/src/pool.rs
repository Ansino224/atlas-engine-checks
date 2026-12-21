//! The textures that frames borrow for their transient resources.

use atlas_core::Result;
use atlas_rhi::{Gpu, Texture, TextureFormat, TextureUsage};

/// The textures that frames borrow for their transient resources, one per pool slot of the
/// compiled graph. A texture is kept from frame to frame and made again only when the format,
/// the size or the sample count of its slot changes.
#[derive(Default)]
pub(crate) struct TexturePool {
    pub(crate) slots: Vec<Option<PoolEntry>>,
    /// How many textures were made in all (a reused one does not count).
    pub(crate) created: usize,
}

pub(crate) struct PoolEntry {
    key: (TextureFormat, u32, u32, u32),
    texture: Texture,
}

impl TexturePool {
    pub(crate) fn acquire(
        &mut self,
        gpu: &Gpu,
        slot: usize,
        key: (TextureFormat, u32, u32, u32),
    ) -> Result<()> {
        if self.slots.len() <= slot {
            self.slots.resize_with(slot + 1, || None);
        }
        if self.slots[slot].as_ref().is_some_and(|e| e.key == key) {
            return Ok(());
        }
        let (format, width, height, samples) = key;
        // A single-sample transient may be read by a later full-screen pass.
        let usage = if samples == 1 {
            TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED
        } else {
            TextureUsage::RENDER_TARGET
        };
        let texture = gpu.create_texture_ms(
            "frame graph transient",
            width,
            height,
            format,
            usage,
            samples,
        )?;
        self.slots[slot] = Some(PoolEntry { key, texture });
        self.created += 1;
        Ok(())
    }

    pub(crate) fn get(&self, slot: usize) -> Option<&Texture> {
        self.slots.get(slot)?.as_ref().map(|e| &e.texture)
    }
}
