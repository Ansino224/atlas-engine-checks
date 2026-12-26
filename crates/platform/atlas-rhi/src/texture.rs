//! 2D textures, arrays of them, cubes and render targets.

use std::ops::BitOr;

use atlas_core::{err, Result};

use crate::buffer::align_up;
use crate::errors::{INVALID_SIZE, UNSUPPORTED};
use crate::Gpu;

/// Pixel formats Atlas uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureFormat {
    /// 8-bit RGBA, linear.
    Rgba8Unorm,
    /// 8-bit RGBA with sRGB encoding.
    Rgba8UnormSrgb,
    /// 8-bit BGRA, linear.
    Bgra8Unorm,
    /// 8-bit BGRA with sRGB encoding.
    Bgra8UnormSrgb,
    /// 16-bit float RGBA (HDR).
    Rgba16Float,
    /// 32-bit float depth.
    Depth32Float,
}

impl TextureFormat {
    /// Every format, in declaration order.
    // fixed: one entry per variant
    pub const ALL: [Self; 6] = [
        Self::Rgba8Unorm,
        Self::Rgba8UnormSrgb,
        Self::Bgra8Unorm,
        Self::Bgra8UnormSrgb,
        Self::Rgba16Float,
        Self::Depth32Float,
    ];

    pub(crate) fn to_wgpu(self) -> wgpu::TextureFormat {
        match self {
            Self::Rgba8Unorm => wgpu::TextureFormat::Rgba8Unorm,
            Self::Rgba8UnormSrgb => wgpu::TextureFormat::Rgba8UnormSrgb,
            Self::Bgra8Unorm => wgpu::TextureFormat::Bgra8Unorm,
            Self::Bgra8UnormSrgb => wgpu::TextureFormat::Bgra8UnormSrgb,
            Self::Rgba16Float => wgpu::TextureFormat::Rgba16Float,
            Self::Depth32Float => wgpu::TextureFormat::Depth32Float,
        }
    }

    /// Returns the size of one pixel in bytes.
    #[must_use]
    pub fn bytes_per_pixel(self) -> u32 {
        match self {
            Self::Rgba8Unorm
            | Self::Rgba8UnormSrgb
            | Self::Bgra8Unorm
            | Self::Bgra8UnormSrgb
            | Self::Depth32Float => 4,
            Self::Rgba16Float => 8,
        }
    }

    /// Returns whether the format stores sRGB-encoded colour.
    #[must_use]
    pub fn is_srgb(self) -> bool {
        matches!(self, Self::Rgba8UnormSrgb | Self::Bgra8UnormSrgb)
    }

    /// Returns whether the format is a depth format.
    #[must_use]
    pub fn is_depth(self) -> bool {
        self == Self::Depth32Float
    }
}

/// How a texture will be used (combine with `|`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureUsage(u8);

impl TextureUsage {
    /// Can be drawn into.
    pub const RENDER_TARGET: Self = Self(1);
    /// Can be sampled by shaders.
    pub const SAMPLED: Self = Self(2);
    /// Can be read back to the CPU.
    pub const COPY_SRC: Self = Self(4);

    pub(crate) fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    fn to_wgpu(self) -> wgpu::TextureUsages {
        let mut usage = wgpu::TextureUsages::COPY_DST;
        for (flag, wgpu_flag) in [
            (Self::RENDER_TARGET, wgpu::TextureUsages::RENDER_ATTACHMENT),
            (Self::SAMPLED, wgpu::TextureUsages::TEXTURE_BINDING),
            (Self::COPY_SRC, wgpu::TextureUsages::COPY_SRC),
        ] {
            if self.contains(flag) {
                usage |= wgpu_flag;
            }
        }
        usage
    }
}

impl BitOr for TextureUsage {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

/// The levels of a full mip chain of a `width` by `height` texture: each level halves both
/// sides (rounding down, never below 1) down to one texel. 0 when a side is 0.
#[must_use]
pub fn mip_level_count(width: u32, height: u32) -> u32 {
    if width == 0 || height == 0 {
        0
    } else {
        u32::BITS - width.max(height).leading_zeros()
    }
}

/// The size of `level` of a `width` by `height` texture.
fn level_size(width: u32, height: u32, level: u32) -> (u32, u32) {
    let half = |side: u32| side.checked_shr(level).unwrap_or(0).max(1);
    (half(width), half(height))
}

/// How shaders see a texture; a binding takes only textures of its own shape
/// ([`crate::Binding::with_shape`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextureShape {
    /// One picture (`texture_2d` in WGSL).
    #[default]
    D2,
    /// Pictures of one size, read by index (`texture_2d_array`).
    Array,
    /// Six square pictures, read by direction (`texture_cube`).
    Cube,
}

impl TextureShape {
    pub(crate) fn to_wgpu(self) -> wgpu::TextureViewDimension {
        match self {
            Self::D2 => wgpu::TextureViewDimension::D2,
            Self::Array => wgpu::TextureViewDimension::D2Array,
            Self::Cube => wgpu::TextureViewDimension::Cube,
        }
    }
}

/// The faces of a cube.
const CUBE_FACES: u32 = 6; // fixed: a cube

/// A 2D texture, an array of them or a cube, or a part of one: [`Texture::layer`] and
/// [`Texture::cube`] give another value on the same GPU memory, used like any texture.
pub struct Texture {
    pub(crate) raw: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
    shape: TextureShape,
    /// The first layer and mip level of `raw` that this value covers.
    first_layer: u32,
    first_level: u32,
    layers: u32,
    width: u32,
    height: u32,
    format: TextureFormat,
    samples: u32,
    levels: u32,
    pub(crate) usage: TextureUsage,
}

impl Texture {
    /// Returns the number of mip levels (1 for a texture without mips).
    #[must_use]
    pub fn mip_levels(&self) -> u32 {
        self.levels
    }

    /// Returns the width in pixels.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Returns the height in pixels.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Returns the pixel format.
    #[must_use]
    pub fn format(&self) -> TextureFormat {
        self.format
    }

    /// Returns the samples per pixel (1, or 2, 4 or 8 for a multisampled target).
    #[must_use]
    pub fn sample_count(&self) -> u32 {
        self.samples
    }

    /// Returns how shaders see it.
    #[must_use]
    pub fn shape(&self) -> TextureShape {
        self.shape
    }

    /// Returns the number of layers (1 for a plain texture, 6 for a cube).
    #[must_use]
    pub fn layers(&self) -> u32 {
        self.layers
    }

    /// One mip level of one layer as a plain texture of its size: to draw into it, to sample it
    /// alone, to write it or to read it back.
    ///
    /// # Errors
    /// `ATL-RHI-0009` for a layer or a level the texture does not have.
    pub fn layer(&self, layer: u32, level: u32) -> Result<Self> {
        if layer >= self.layers || level >= self.levels {
            return Err(err!(
                UNSUPPORTED,
                what = "part of a texture",
                detail = format!(
                    "layer {layer}, level {level} of a texture with {} layers and {} levels",
                    self.layers, self.levels
                )
            ));
        }
        Ok(self.part(TextureShape::D2, [layer, 1], [level, 1]))
    }

    /// The six layers as a cube, with every mip level, to sample by direction. The layers are
    /// the faces +X, -X, +Y, -Y, +Z and -Z.
    ///
    /// # Errors
    /// `ATL-RHI-0009` unless the texture has 6 square layers.
    pub fn cube(&self) -> Result<Self> {
        if self.layers != CUBE_FACES || self.width != self.height {
            return Err(err!(
                UNSUPPORTED,
                what = "cube texture",
                detail = format!(
                    "{} layers of {}x{} (a cube has {CUBE_FACES} square ones)",
                    self.layers, self.width, self.height
                )
            ));
        }
        Ok(self.part(TextureShape::Cube, [0, self.layers], [0, self.levels]))
    }

    /// The same memory seen as `shape`: the first layer and how many, the first mip level and
    /// how many, counted from this value's own.
    fn part(
        &self,
        shape: TextureShape,
        [layer, layers]: [u32; 2],
        [level, levels]: [u32; 2],
    ) -> Self {
        let (first_layer, first_level) = (self.first_layer + layer, self.first_level + level);
        let (width, height) = level_size(self.width, self.height, level);
        Self {
            raw: self.raw.clone(),
            view: self.raw.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(shape.to_wgpu()),
                base_mip_level: first_level,
                mip_level_count: Some(levels),
                base_array_layer: first_layer,
                array_layer_count: Some(layers),
                ..wgpu::TextureViewDescriptor::default()
            }),
            shape,
            first_layer,
            first_level,
            layers,
            width,
            height,
            format: self.format,
            samples: self.samples,
            levels,
            usage: self.usage,
        }
    }

    /// Whether the CPU can write its pixels: one layer of a single-sample colour texture.
    fn is_writable(&self) -> bool {
        !self.format.is_depth() && self.samples == 1 && self.layers == 1
    }

    /// Whether it is one mip level of one layer, all a pass can draw into.
    pub(crate) fn is_one_image(&self) -> bool {
        self.layers == 1 && self.levels == 1
    }

    /// Where a copy to or from mip `level` of this value's first layer starts.
    fn copy_at(&self, level: u32, x: u32, y: u32) -> wgpu::TexelCopyTextureInfo<'_> {
        wgpu::TexelCopyTextureInfo {
            texture: &self.raw,
            mip_level: self.first_level + level,
            origin: wgpu::Origin3d {
                x,
                y,
                z: self.first_layer,
            },
            aspect: wgpu::TextureAspect::All,
        }
    }

    /// Wraps a texture of the graphics library with one layer (used by surfaces).
    pub(crate) fn wrap(texture: wgpu::Texture, format: TextureFormat) -> Self {
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            width: texture.width(),
            height: texture.height(),
            levels: texture.mip_level_count(),
            layers: texture.depth_or_array_layers(),
            shape: TextureShape::D2,
            first_layer: 0,
            first_level: 0,
            raw: texture,
            view,
            format,
            samples: 1,
            usage: TextureUsage::RENDER_TARGET,
        }
    }
}

impl Gpu {
    /// Creates a 2D texture.
    ///
    /// # Errors
    /// `ATL-RHI-0007` if a dimension is zero or larger than the device supports.
    pub fn create_texture(
        &self,
        label: &str,
        width: u32,
        height: u32,
        format: TextureFormat,
        usage: TextureUsage,
    ) -> Result<Texture> {
        self.create_texture_ms(label, width, height, format, usage, 1)
    }

    /// Creates a 2D texture with `samples` samples per pixel (1, or 2, 4 or 8 where the format
    /// has them, see [`crate::FormatCaps::supports_samples`]). A multisampled texture is
    /// a render target that a pass resolves into a single-sample texture; it cannot be sampled
    /// or read back directly.
    ///
    /// # Errors
    /// `ATL-RHI-0007` for a bad size, `ATL-RHI-0009` for a sample count the format does not have
    /// on this device, or a multisampled texture that is meant to be sampled or copied.
    pub fn create_texture_ms(
        &self,
        label: &str,
        width: u32,
        height: u32,
        format: TextureFormat,
        usage: TextureUsage,
        samples: u32,
    ) -> Result<Texture> {
        self.create_texture_full(label, (width, height, 1), format, usage, samples, 1)
    }

    /// Creates a single-sample 2D texture with `levels` mip levels (1 up to
    /// [`mip_level_count`] of its size); each level is written with
    /// [`Gpu::write_texture_level`] and the default view samples them all.
    ///
    /// # Errors
    /// `ATL-RHI-0007` for a bad size, `ATL-RHI-0009` for a level count outside that range.
    pub fn create_texture_levels(
        &self,
        label: &str,
        (width, height): (u32, u32),
        format: TextureFormat,
        usage: TextureUsage,
        levels: u32,
    ) -> Result<Texture> {
        self.create_texture_full(label, (width, height, 1), format, usage, 1, levels)
    }

    /// Creates `layers` single-sample 2D textures of one size and `levels` mip levels in one:
    /// shaders read it whole as an array, or as a cube through [`Texture::cube`].
    /// [`Texture::layer`] is one picture of it, to draw into, write or read back.
    ///
    /// # Errors
    /// `ATL-RHI-0007` for a bad size, `ATL-RHI-0009` for a level count outside 1 to
    /// [`mip_level_count`], no layers or more than [`crate::Limits::max_texture_layers`].
    pub fn create_texture_layers(
        &self,
        label: &str,
        (width, height): (u32, u32),
        layers: u32,
        format: TextureFormat,
        usage: TextureUsage,
        levels: u32,
    ) -> Result<Texture> {
        let size = (width, height, layers);
        let texture = self.create_texture_full(label, size, format, usage, 1, levels)?;
        Ok(texture.part(TextureShape::Array, [0, layers], [0, levels]))
    }

    fn create_texture_full(
        &self,
        label: &str,
        (width, height, layers): (u32, u32, u32),
        format: TextureFormat,
        usage: TextureUsage,
        samples: u32,
        levels: u32,
    ) -> Result<Texture> {
        let most_layers = self.capabilities().limits.max_texture_layers;
        if layers == 0 || layers > most_layers {
            return Err(err!(
                UNSUPPORTED,
                what = label,
                detail = format!("{layers} layers (1 to {most_layers} on this device)")
            ));
        }
        let most = mip_level_count(width, height);
        if levels == 0 || (most > 0 && levels > most) || (levels > 1 && samples > 1) {
            return Err(err!(
                UNSUPPORTED,
                what = label,
                detail = format!(
                    "{levels} mip levels (1 to {most} for {width}x{height}, 1 when multisampled)"
                )
            ));
        }
        if !self.capabilities().format(format).supports_samples(samples) {
            return Err(err!(
                UNSUPPORTED,
                what = label,
                detail = format!(
                    "{samples} samples of {format:?} (1, and 2, 4 or 8 where the device has them)"
                )
            ));
        }
        if samples > 1
            && (usage.contains(TextureUsage::SAMPLED) || usage.contains(TextureUsage::COPY_SRC))
        {
            return Err(err!(
                UNSUPPORTED,
                what = label,
                detail = "a multisampled texture cannot be sampled or copied; resolve it into a single-sample texture"
            ));
        }
        let limit = self.device.limits().max_texture_dimension_2d;
        if width == 0 || height == 0 || width > limit || height > limit {
            return Err(err!(
                INVALID_SIZE,
                width = width,
                height = height,
                what = label
            ));
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: layers,
            },
            mip_level_count: levels,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format: format.to_wgpu(),
            usage: usage.to_wgpu(),
            view_formats: &[],
        });
        let mut created = Texture::wrap(texture, format);
        created.samples = samples;
        created.usage = usage;
        Ok(created)
    }

    /// Replaces the whole contents of a single-sample colour texture with tightly packed rows.
    ///
    /// # Errors
    /// `ATL-RHI-0009` for a depth or multisampled texture or several layers (write each
    /// [`Texture::layer`]), `ATL-RHI-0007` if the data is not
    /// `width * height * bytes per pixel` bytes.
    pub fn write_texture(&self, texture: &Texture, data: &[u8]) -> Result<()> {
        self.write_texture_level(texture, 0, data)
    }

    /// Replaces the whole of mip `level` of a single-sample colour texture with tightly packed
    /// rows; level `n` is `max(1, side >> n)` on each side.
    ///
    /// # Errors
    /// `ATL-RHI-0009` for a depth or multisampled texture, several layers or a level past its
    /// chain,
    /// `ATL-RHI-0007` if the data is not the level's `width * height * bytes per pixel` bytes.
    pub fn write_texture_level(&self, texture: &Texture, level: u32, data: &[u8]) -> Result<()> {
        if !texture.is_writable() || level >= texture.levels {
            return Err(err!(
                UNSUPPORTED,
                what = "texture upload",
                detail = format!(
                    "level {level} of a texture with {} levels and {} layers (only one layer of a single-sample colour texture can be written)",
                    texture.levels, texture.layers
                )
            ));
        }
        let (width, height) = level_size(texture.width, texture.height, level);
        let row = width * texture.format.bytes_per_pixel();
        if data.len() != row as usize * height as usize {
            return Err(err!(
                INVALID_SIZE,
                width = data.len(),
                height = 1,
                what = "texture data (expected width * height * bytes per pixel bytes)"
            ));
        }
        self.queue.write_texture(
            texture.copy_at(level, 0, 0),
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        Ok(())
    }

    /// Replaces a rectangle `[x, y, width, height]` of a single-sample colour texture. `data` is
    /// the whole source image from its first row, `stride` bytes per row (it may be wider than
    /// the rectangle): the rectangle is read from where it lies in the image, so a software
    /// surface is uploaded in place with no copy.
    ///
    /// # Errors
    /// `ATL-RHI-0009` for a depth or multisampled texture or several layers, `ATL-RHI-0007` if the
    /// rectangle is empty or outside the texture, or `data` is too short for it.
    pub fn write_texture_region(
        &self,
        texture: &Texture,
        region: [u32; 4],
        data: &[u8],
        stride: usize,
    ) -> Result<()> {
        if !texture.is_writable() {
            return Err(err!(
                UNSUPPORTED,
                what = "texture upload",
                detail = "only one layer of a single-sample colour texture can be written"
            ));
        }
        let [x, y, w, h] = region;
        let bpp = texture.format.bytes_per_pixel() as usize;
        let inside = |origin: u32, len: u32, limit: u32| {
            len > 0 && origin.checked_add(len).is_some_and(|end| end <= limit)
        };
        let first = y as usize * stride + x as usize * bpp;
        let needed = first + (h as usize).saturating_sub(1) * stride + w as usize * bpp;
        if !inside(x, w, texture.width)
            || !inside(y, h, texture.height)
            || stride < w as usize * bpp
            || data.len() < needed
        {
            return Err(err!(
                INVALID_SIZE,
                width = w,
                height = h,
                what = "texture region (outside the texture or the data is too short)"
            ));
        }
        self.queue.write_texture(
            texture.copy_at(0, x, y),
            data,
            wgpu::TexelCopyBufferLayout {
                offset: first as u64,
                bytes_per_row: Some(u32::try_from(stride).unwrap_or(u32::MAX)),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        Ok(())
    }

    /// Reads a colour texture (its first mip level) back to the CPU as tightly packed rows (no
    /// GPU row padding). The texture needs the `COPY_SRC` usage.
    ///
    /// # Errors
    /// `ATL-RHI-0009` for several layers (read each [`Texture::layer`]), `ATL-RHI-0004` if the
    /// copy fails.
    pub fn read_texture(&self, texture: &Texture) -> Result<Vec<u8>> {
        if texture.layers != 1 {
            return Err(err!(
                UNSUPPORTED,
                what = "texture readback",
                detail = format!("{} layers at once (one is read at a time)", texture.layers)
            ));
        }
        let row = u64::from(texture.width * texture.format.bytes_per_pixel());
        let padded_row = align_up(row, u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT));
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("texture readback"),
            size: padded_row * u64::from(texture.height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            texture.copy_at(0, 0, 0),
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(u32::try_from(padded_row).unwrap_or(u32::MAX)),
                    rows_per_image: Some(texture.height),
                },
            },
            wgpu::Extent3d {
                width: texture.width,
                height: texture.height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));
        let padded = self.map_and_copy(&staging)?;
        let (row, padded_row) = (
            usize::try_from(row).unwrap_or(0),
            usize::try_from(padded_row).unwrap_or(1),
        );
        let mut tight = Vec::with_capacity(row * texture.height as usize);
        for chunk in padded.chunks(padded_row) {
            tight.extend_from_slice(&chunk[..row.min(chunk.len())]);
        }
        Ok(tight)
    }
}
