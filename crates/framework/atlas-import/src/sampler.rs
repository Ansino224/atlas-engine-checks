//! How a texture is sampled: filters, wrapping per axis and anisotropy, from the import
//! settings of a picture or from the sampler of a glTF texture. Plain data: the renderer turns
//! it into its own sampler description.

/// Filtering between texels or between mip levels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TextureFilter {
    /// The nearest texel (or level).
    Nearest,
    /// A blend of the nearest ones.
    Linear,
}

/// What sampling does outside `0..1` along one axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TextureWrap {
    /// Tile the texture.
    Repeat,
    /// Repeat the edge texel.
    Clamp,
    /// Tile it, flipping every other copy.
    Mirror,
}

/// The sampler of a texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextureSampler {
    /// Filtering when magnified.
    pub mag: TextureFilter,
    /// Filtering when minified.
    pub min: TextureFilter,
    /// Filtering between mip levels.
    pub mip: TextureFilter,
    /// Wrapping along `u`.
    pub wrap_u: TextureWrap,
    /// Wrapping along `v`.
    pub wrap_v: TextureWrap,
    /// Most samples along a grazing footprint, 1 to 16 (used only when every filter is linear).
    pub anisotropy: u8,
}

impl Default for TextureSampler {
    /// Trilinear, tiling on both axes, no anisotropy.
    fn default() -> Self {
        Self {
            mag: TextureFilter::Linear,
            min: TextureFilter::Linear,
            mip: TextureFilter::Linear,
            wrap_u: TextureWrap::Repeat,
            wrap_v: TextureWrap::Repeat,
            anisotropy: 1,
        }
    }
}

/// The settings names of the filter presets: (name, magnify and minify, between mips).
// fixed: the `sampler.filter` values of texture-and-mesh-pipeline section 3b
pub(crate) const FILTERS: [(&str, TextureFilter, TextureFilter); 3] = [
    ("trilinear", TextureFilter::Linear, TextureFilter::Linear),
    ("bilinear", TextureFilter::Linear, TextureFilter::Nearest),
    ("nearest", TextureFilter::Nearest, TextureFilter::Nearest),
];

/// The settings names of the wrap modes.
// fixed: the `sampler.wrap_u` and `wrap_v` values of texture-and-mesh-pipeline section 3b
pub(crate) const WRAPS: [(&str, TextureWrap); 3] = [
    ("repeat", TextureWrap::Repeat),
    ("clamp", TextureWrap::Clamp),
    ("mirror", TextureWrap::Mirror),
];

impl TextureSampler {
    /// The name of its filter preset, or `None` when magnify and minify differ (a glTF
    /// sampler can say so; the settings cannot).
    #[must_use]
    pub fn filter_name(self) -> Option<&'static str> {
        if self.mag != self.min {
            return None;
        }
        FILTERS
            .iter()
            .find(|(_, texel, mip)| *texel == self.mag && *mip == self.mip)
            .map(|(name, _, _)| *name)
    }

    /// The bytes it adds to a content hash: nothing for the default sampler, so textures that
    /// keep it hash as they did before samplers were imported.
    pub(crate) fn hash_bytes(self) -> Vec<u8> {
        if self == Self::default() {
            return Vec::new();
        }
        let filter = |f: TextureFilter| u8::from(f == TextureFilter::Linear);
        let wrap = |w: TextureWrap| match w {
            TextureWrap::Repeat => 0,
            TextureWrap::Clamp => 1,
            TextureWrap::Mirror => 2,
        };
        vec![
            b's',
            filter(self.mag),
            filter(self.min),
            filter(self.mip),
            wrap(self.wrap_u),
            wrap(self.wrap_v),
            self.anisotropy,
        ]
    }
}
