//! The textures the renderer samples (render-core V1-3, gpu-interface-v1 GI-2): a full mip
//! chain made on the CPU at upload (box filtered in linear light for sRGB data, the same bytes
//! on every machine; [`atlas_image::mip_chain`]), uploaded from the first level that fits the
//! device, and a small cache of samplers keyed by their description.

use std::collections::BTreeMap;

use atlas_core::Result;
use atlas_image::{mip_chain, MipLevel};
use atlas_rhi::{Gpu, Sampler, SamplerDesc, Texture, TextureFormat, TextureUsage};

/// How many top levels of a `width` by `height` chain are larger than `limit` on a side: the
/// upload starts below them, so a texture over the device limit is drawn smaller instead of
/// being refused.
pub(crate) fn levels_to_skip(width: u32, height: u32, limit: u32) -> u32 {
    let side = |s: u32, level: u32| s.checked_shr(level).unwrap_or(0).max(1);
    (0..u32::BITS)
        .find(|&level| side(width, level).max(side(height, level)) <= limit.max(1))
        .unwrap_or(u32::BITS)
}

/// The levels below the top of a picture's mip chain, made ahead of its upload: on a worker
/// thread, so the frame that uploads the picture only copies bytes (BL-1). They are the bytes
/// [`crate::Renderer::add_texture_sampled`] makes itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mips {
    /// The picture's size and colour space, so a chain is never uploaded under another.
    top: (u32, u32, bool),
    levels: Vec<MipLevel>,
}

impl Mips {
    /// The chain of an RGBA8 picture of `width` by `height` (rows from the top), filtered in
    /// linear light when `srgb`.
    ///
    /// # Errors
    /// `ATL-IMAGE-0001` for a size of zero or data that is not `width * height * 4` bytes.
    pub fn of(width: u32, height: u32, rgba: &[u8], srgb: bool) -> Result<Self> {
        Ok(Self {
            top: (width, height, srgb),
            levels: mip_chain(width, height, rgba, srgb)?,
        })
    }

    /// The bytes of the levels below the top.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.levels.iter().map(|l| l.rgba().len()).sum()
    }

    /// The levels below the top, largest first.
    pub(crate) fn levels(&self) -> &[MipLevel] {
        &self.levels
    }

    /// Whether it is the chain of a picture of this size and colour space.
    #[must_use]
    pub fn fits(&self, width: u32, height: u32, srgb: bool) -> bool {
        self.top == (width, height, srgb)
    }
}

/// Uploads an RGBA8 picture with its whole mip chain, from the first level within the device
/// limit. The caller has checked the size and the data length.
///
/// # Errors
/// `ATL-RHI-0007` if the device refuses the size.
pub(crate) fn upload(
    gpu: &Gpu,
    (width, height): (u32, u32),
    rgba: &[u8],
    srgb: bool,
) -> Result<Texture> {
    let chain = mip_chain(width, height, rgba, srgb)?;
    upload_levels(gpu, (width, height), rgba, &chain, srgb)
}

/// [`upload`] of a picture whose levels below the top are `chain`.
///
/// # Errors
/// `ATL-RHI-0007` if the device refuses the size.
pub(crate) fn upload_levels(
    gpu: &Gpu,
    (width, height): (u32, u32),
    rgba: &[u8],
    chain: &[MipLevel],
    srgb: bool,
) -> Result<Texture> {
    let format = if srgb {
        TextureFormat::Rgba8UnormSrgb
    } else {
        TextureFormat::Rgba8Unorm
    };
    let skip = levels_to_skip(width, height, gpu.max_texture_side()) as usize;
    let levels: Vec<(u32, u32, &[u8])> = std::iter::once((width, height, rgba))
        .chain(chain.iter().map(|l| (l.width(), l.height(), l.rgba())))
        .skip(skip)
        .collect();
    let Some(&(top_width, top_height, _)) = levels.first() else {
        return Err(atlas_core::AtlasError::Internal(
            "a mip chain ends at one texel".to_owned(),
        ));
    };
    let count = u32::try_from(levels.len()).unwrap_or(1);
    let texture = gpu.create_texture_levels(
        "albedo",
        (top_width, top_height),
        format,
        TextureUsage::SAMPLED,
        count,
    )?;
    for (level, (_, _, data)) in (0_u32..).zip(&levels) {
        gpu.write_texture_level(&texture, level, data)?;
    }
    Ok(texture)
}

/// The samplers made so far, one per description.
#[derive(Default)]
pub(crate) struct SamplerCache {
    samplers: BTreeMap<SamplerDesc, Sampler>,
}

impl SamplerCache {
    /// The sampler of `desc`, made the first time it is asked for.
    pub(crate) fn get(&mut self, gpu: &Gpu, desc: SamplerDesc) -> &Sampler {
        self.samplers
            .entry(desc)
            .or_insert_with(|| gpu.create_sampler(&desc))
    }

    /// The sampler of `desc` if it was made.
    pub(crate) fn existing(&self, desc: SamplerDesc) -> Option<&Sampler> {
        self.samplers.get(&desc)
    }

    /// How many samplers were made.
    pub(crate) fn len(&self) -> usize {
        self.samplers.len()
    }
}
