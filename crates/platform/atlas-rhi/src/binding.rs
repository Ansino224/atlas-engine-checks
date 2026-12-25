//! Samplers, bind group layouts and bind groups made of buffers, textures and samplers.
//!
//! A [`BindLayout`] says what a shader group contains (kind, binding number and the stages that
//! see it); a [`BindGroup`](crate::BindGroup) made from it binds the actual resources, and the
//! RHI checks that the resources fit the layout before the graphics API sees them.

use std::ops::BitOr;

use atlas_core::{err, Result};

use crate::errors::BAD_BINDING;
use crate::{BindGroup, Buffer, Compare, Gpu, Texture, TextureShape, TextureUsage};

/// Shader stages that can see a binding (combine with `|`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stages(u8);

impl Stages {
    /// The vertex stage.
    pub const VERTEX: Self = Self(1);
    /// The fragment stage.
    pub const FRAGMENT: Self = Self(2);
    /// Compute shaders.
    pub const COMPUTE: Self = Self(4);
    /// Vertex and fragment stages.
    pub const RENDER: Self = Self(3);

    fn to_wgpu(self) -> wgpu::ShaderStages {
        let mut stages = wgpu::ShaderStages::NONE;
        for (flag, wgpu_flag) in [
            (Self::VERTEX, wgpu::ShaderStages::VERTEX),
            (Self::FRAGMENT, wgpu::ShaderStages::FRAGMENT),
            (Self::COMPUTE, wgpu::ShaderStages::COMPUTE),
        ] {
            if self.0 & flag.0 == flag.0 {
                stages |= wgpu_flag;
            }
        }
        stages
    }
}

impl BitOr for Stages {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

/// What a binding holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingKind {
    /// A uniform buffer.
    Uniform,
    /// A storage buffer, read-only or read-write.
    Storage {
        /// Whether shaders may only read it.
        read_only: bool,
    },
    /// A float texture to sample (`texture_2d<f32>` in WGSL, or the kind of [`Binding::shape`]).
    Texture,
    /// A sampler (`sampler` in WGSL).
    Sampler,
    /// A depth texture to sample or compare (`texture_depth_2d` in WGSL).
    DepthTexture,
    /// A comparison sampler (`sampler_comparison` in WGSL), for `textureSampleCompare`.
    ComparisonSampler,
}

/// One entry of a bind group layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Binding {
    /// Shader `@binding` number.
    pub binding: u32,
    /// What it holds.
    pub kind: BindingKind,
    /// Stages that can see it.
    pub stages: Stages,
    /// The shape of the texture it takes; `D2` for what is not a texture.
    pub shape: TextureShape,
}

impl Binding {
    /// A uniform buffer visible to the render stages.
    #[must_use]
    pub fn uniform(binding: u32) -> Self {
        Self {
            binding,
            kind: BindingKind::Uniform,
            stages: Stages::RENDER,
            shape: TextureShape::D2,
        }
    }

    /// A storage buffer visible to compute shaders.
    #[must_use]
    pub fn storage(binding: u32, read_only: bool) -> Self {
        Self {
            binding,
            kind: BindingKind::Storage { read_only },
            stages: Stages::COMPUTE,
            shape: TextureShape::D2,
        }
    }

    /// A sampled texture visible to the fragment stage.
    #[must_use]
    pub fn texture(binding: u32) -> Self {
        Self {
            binding,
            kind: BindingKind::Texture,
            stages: Stages::FRAGMENT,
            shape: TextureShape::D2,
        }
    }

    /// A sampler visible to the fragment stage.
    #[must_use]
    pub fn sampler(binding: u32) -> Self {
        Self {
            binding,
            kind: BindingKind::Sampler,
            stages: Stages::FRAGMENT,
            shape: TextureShape::D2,
        }
    }

    /// A depth texture visible to the fragment stage.
    #[must_use]
    pub fn depth_texture(binding: u32) -> Self {
        Self {
            binding,
            kind: BindingKind::DepthTexture,
            stages: Stages::FRAGMENT,
            shape: TextureShape::D2,
        }
    }

    /// A comparison sampler visible to the fragment stage.
    #[must_use]
    pub fn comparison_sampler(binding: u32) -> Self {
        Self {
            binding,
            kind: BindingKind::ComparisonSampler,
            stages: Stages::FRAGMENT,
            shape: TextureShape::D2,
        }
    }

    /// The same binding seen by other stages.
    #[must_use]
    pub fn seen_by(mut self, stages: Stages) -> Self {
        self.stages = stages;
        self
    }

    /// The same texture binding for an array or a cube (`texture_2d_array`, `texture_cube` and
    /// their depth kinds in WGSL).
    #[must_use]
    pub fn with_shape(mut self, shape: TextureShape) -> Self {
        self.shape = shape;
        self
    }
}

/// How a sampler reads between pixels (or between mip levels).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FilterMode {
    /// The nearest pixel.
    Nearest,
    /// A blend of the four nearest pixels.
    Linear,
}

/// What a sampler does outside the texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AddressMode {
    /// Repeat the edge pixel.
    Clamp,
    /// Tile the texture.
    Repeat,
    /// Tile it, flipping every other copy.
    Mirror,
}

/// The most anisotropic samples a sampler takes (the WebGPU maximum).
pub const MAX_ANISOTROPY: u8 = 16; // fixed: the limit of WebGPU and of every desktop GPU

/// Description of a sampler. Equal descriptions make equal samplers, so a cache can key by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SamplerDesc {
    /// Filtering when magnifying.
    pub mag_filter: FilterMode,
    /// Filtering when minifying.
    pub min_filter: FilterMode,
    /// Filtering between mip levels.
    pub mip_filter: FilterMode,
    /// Behaviour outside `0..1` along `u`.
    pub address_u: AddressMode,
    /// Behaviour outside `0..1` along `v`.
    pub address_v: AddressMode,
    /// Most samples along the axis of a grazing footprint, 1 to [`MAX_ANISOTROPY`]; see
    /// [`SamplerDesc::anisotropy_used`].
    pub anisotropy: u8,
}

impl SamplerDesc {
    /// `filter` for magnifying, minifying and between mips, `address` on both axes, no
    /// anisotropy.
    #[must_use]
    pub const fn new(filter: FilterMode, address: AddressMode) -> Self {
        Self {
            mag_filter: filter,
            min_filter: filter,
            mip_filter: filter,
            address_u: address,
            address_v: address,
            anisotropy: 1,
        }
    }

    /// The anisotropy the device is given: clamped to 1 to [`MAX_ANISOTROPY`], and 1 unless
    /// every filter is linear (WebGPU allows anisotropy only then).
    #[must_use]
    pub fn anisotropy_used(&self) -> u16 {
        let linear = [self.mag_filter, self.min_filter, self.mip_filter]
            .iter()
            .all(|f| *f == FilterMode::Linear);
        if linear {
            u16::from(self.anisotropy.clamp(1, MAX_ANISOTROPY))
        } else {
            1
        }
    }
}

impl Default for SamplerDesc {
    /// Trilinear, tiling on both axes, no anisotropy.
    fn default() -> Self {
        Self::new(FilterMode::Linear, AddressMode::Repeat)
    }
}

/// A sampler.
pub struct Sampler {
    pub(crate) raw: wgpu::Sampler,
    /// Whether it compares (made by [`Gpu::create_comparison_sampler`]).
    comparison: bool,
}

/// A resource to bind, in the order of the layout's bindings.
#[derive(Clone, Copy)]
pub enum Resource<'a> {
    /// A buffer, for a uniform or storage binding.
    Buffer(&'a Buffer),
    /// A texture, for a texture binding (it needs the `SAMPLED` usage).
    Texture(&'a Texture),
    /// A sampler, for a sampler binding.
    Sampler(&'a Sampler),
}

/// The layout of a bind group.
pub struct BindLayout {
    pub(crate) layout: wgpu::BindGroupLayout,
    bindings: Vec<Binding>,
}

impl BindLayout {
    /// The bindings, in the order resources must be given.
    #[must_use]
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }
}

fn filter(mode: FilterMode) -> wgpu::FilterMode {
    match mode {
        FilterMode::Nearest => wgpu::FilterMode::Nearest,
        FilterMode::Linear => wgpu::FilterMode::Linear,
    }
}

fn address(mode: AddressMode) -> wgpu::AddressMode {
    match mode {
        AddressMode::Clamp => wgpu::AddressMode::ClampToEdge,
        AddressMode::Repeat => wgpu::AddressMode::Repeat,
        AddressMode::Mirror => wgpu::AddressMode::MirrorRepeat,
    }
}

impl Gpu {
    /// Creates a sampler.
    #[must_use]
    pub fn create_sampler(&self, desc: &SamplerDesc) -> Sampler {
        let raw = self.device.create_sampler(&wgpu::SamplerDescriptor {
            label: None,
            address_mode_u: address(desc.address_u),
            address_mode_v: address(desc.address_v),
            address_mode_w: address(desc.address_u),
            mag_filter: filter(desc.mag_filter),
            min_filter: filter(desc.min_filter),
            mipmap_filter: match desc.mip_filter {
                FilterMode::Nearest => wgpu::MipmapFilterMode::Nearest,
                FilterMode::Linear => wgpu::MipmapFilterMode::Linear,
            },
            anisotropy_clamp: desc.anisotropy_used(),
            ..wgpu::SamplerDescriptor::default()
        });
        Sampler {
            raw,
            comparison: false,
        }
    }

    /// Creates a comparison sampler: `textureSampleCompare` returns 1 where `compare(reference,
    /// stored depth)` passes and 0 where it fails, filtered linearly between texels (2x2
    /// percentage-closer filtering), clamped at the edges.
    #[must_use]
    pub fn create_comparison_sampler(&self, compare: Compare) -> Sampler {
        let raw = self.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("comparison"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            compare: Some(compare.to_wgpu()),
            ..wgpu::SamplerDescriptor::default()
        });
        Sampler {
            raw,
            comparison: true,
        }
    }

    /// Creates a bind group layout.
    ///
    /// # Errors
    /// `ATL-RHI-0008` if two bindings use the same number, or one that is not a texture has the
    /// shape of an array or a cube.
    pub fn create_bind_layout(&self, label: &str, bindings: &[Binding]) -> Result<BindLayout> {
        for (i, a) in bindings.iter().enumerate() {
            if bindings[..i].iter().any(|b| b.binding == a.binding) {
                return Err(err!(
                    BAD_BINDING,
                    what = label,
                    detail = format!("binding {} appears twice", a.binding)
                ));
            }
            let is_texture = matches!(a.kind, BindingKind::Texture | BindingKind::DepthTexture);
            if a.shape != TextureShape::D2 && !is_texture {
                return Err(err!(
                    BAD_BINDING,
                    what = label,
                    detail = format!("binding {} is {:?} and has a shape", a.binding, a.kind)
                ));
            }
        }
        let entries: Vec<wgpu::BindGroupLayoutEntry> = bindings
            .iter()
            .map(|b| wgpu::BindGroupLayoutEntry {
                binding: b.binding,
                visibility: b.stages.to_wgpu(),
                ty: match b.kind {
                    BindingKind::Uniform => wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    BindingKind::Storage { read_only } => wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    BindingKind::Texture => wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: b.shape.to_wgpu(),
                        multisampled: false,
                    },
                    BindingKind::Sampler => {
                        wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)
                    }
                    BindingKind::DepthTexture => wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: b.shape.to_wgpu(),
                        multisampled: false,
                    },
                    BindingKind::ComparisonSampler => {
                        wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison)
                    }
                },
                count: None,
            })
            .collect();
        let layout = self
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &entries,
            });
        Ok(BindLayout {
            layout,
            bindings: bindings.to_vec(),
        })
    }

    /// Binds resources to a layout, in the order of the layout's bindings.
    ///
    /// # Errors
    /// `ATL-RHI-0008` if the number or the kind of a resource does not fit the layout, or a
    /// texture has another shape, lacks the `SAMPLED` usage or is multisampled.
    pub fn create_bind_group_for(
        &self,
        layout: &BindLayout,
        resources: &[Resource<'_>],
    ) -> Result<BindGroup> {
        let bad = |detail: String| err!(BAD_BINDING, what = "bind group", detail = detail);
        if resources.len() != layout.bindings.len() {
            return Err(bad(format!(
                "the layout has {} bindings and {} resources were given",
                layout.bindings.len(),
                resources.len()
            )));
        }
        let mut entries = Vec::with_capacity(resources.len());
        for (binding, resource) in layout.bindings.iter().zip(resources) {
            let resource = match (binding.kind, resource) {
                (BindingKind::Uniform | BindingKind::Storage { .. }, Resource::Buffer(buffer)) => {
                    buffer.inner.as_entire_binding()
                }
                (
                    kind @ (BindingKind::Texture | BindingKind::DepthTexture),
                    Resource::Texture(texture),
                ) => {
                    if !texture.usage.contains(TextureUsage::SAMPLED) {
                        return Err(bad(format!(
                            "the texture at binding {} lacks the SAMPLED usage",
                            binding.binding
                        )));
                    }
                    if texture.sample_count() != 1 {
                        return Err(bad(format!(
                            "the texture at binding {} is multisampled; resolve it first",
                            binding.binding
                        )));
                    }
                    if texture.format().is_depth() != (kind == BindingKind::DepthTexture) {
                        return Err(bad(format!(
                            "binding {} expects {kind:?} and got a {:?} texture",
                            binding.binding,
                            texture.format()
                        )));
                    }
                    if texture.shape() != binding.shape {
                        return Err(bad(format!(
                            "binding {} expects the shape {:?} and got {:?}",
                            binding.binding,
                            binding.shape,
                            texture.shape()
                        )));
                    }
                    wgpu::BindingResource::TextureView(&texture.view)
                }
                (
                    kind @ (BindingKind::Sampler | BindingKind::ComparisonSampler),
                    Resource::Sampler(sampler),
                ) => {
                    if sampler.comparison != (kind == BindingKind::ComparisonSampler) {
                        return Err(bad(format!(
                            "binding {} expects {kind:?} and got another kind of sampler",
                            binding.binding
                        )));
                    }
                    wgpu::BindingResource::Sampler(&sampler.raw)
                }
                (kind, _) => {
                    return Err(bad(format!(
                        "binding {} expects {kind:?} and got another kind of resource",
                        binding.binding
                    )));
                }
            };
            entries.push(wgpu::BindGroupEntry {
                binding: binding.binding,
                resource,
            });
        }
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout.layout,
            entries: &entries,
        });
        match pollster::block_on(scope.pop()) {
            Some(error) => Err(err!(crate::errors::VALIDATION, message = error)),
            None => Ok(BindGroup { group }),
        }
    }
}
