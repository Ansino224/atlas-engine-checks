//! The capability record of a device (gpu-interface-v1 slice GI-0, the part the render state of
//! GI-1 reads): the limits the device was created with, the optional features it has, and what
//! each Atlas texture format can do on it. Plain data, so the renderer and its tests can reason
//! about a device without one ([`Capabilities::software_baseline`]).

use crate::{AdapterInfo, DeviceKind, TextureFormat};

/// The numeric limits the renderer uses, as the device was created (after the raise policy of
/// section 5.2), not the adapter maximum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Largest width or height of a 2D texture.
    pub max_texture_side: u32,
    /// Most layers of one texture.
    pub max_texture_layers: u32,
    /// Most colour targets of one pipeline or pass.
    pub max_color_attachments: u32,
    /// Most bind groups of one pipeline.
    pub max_bind_groups: u32,
    /// Largest uniform buffer binding, bytes.
    pub max_uniform_binding: u64,
}

/// Optional features of the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Features {
    /// Timestamp queries around passes.
    pub timestamps: bool,
    /// The vertex stage can read a storage buffer.
    pub vertex_storage: bool,
}

/// What one texture format can do on the device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent yes or no answers of the format table, as gpu-interface-v1 section 5.1 lists them"
)]
pub struct FormatCaps {
    /// Can be drawn into.
    pub render_target: bool,
    /// Can be sampled by shaders.
    pub sampled: bool,
    /// Can be sampled with linear filtering.
    pub filterable: bool,
    /// Can be blended into.
    pub blendable: bool,
    /// Is a depth format.
    pub depth: bool,
    /// Can have 2 samples per pixel.
    pub multisample_2: bool,
    /// Can have 4 samples per pixel.
    pub multisample_4: bool,
    /// Can have 8 samples per pixel.
    pub multisample_8: bool,
}

impl FormatCaps {
    /// Whether a texture of the format can have `samples` samples per pixel: 1 always, 2, 4 and
    /// 8 as the device says, any other count never.
    #[must_use]
    pub fn supports_samples(&self, samples: u32) -> bool {
        match samples {
            1 => true,
            2 => self.multisample_2,
            4 => self.multisample_4,
            8 => self.multisample_8,
            _ => false,
        }
    }
}

/// The capability record of a device.
#[derive(Clone, Debug, PartialEq)]
pub struct Capabilities {
    /// The adapter.
    pub adapter: AdapterInfo,
    /// The limits the device was created with.
    pub limits: Limits,
    /// Its optional features.
    pub features: Features,
    /// What each format can do, for every [`TextureFormat::ALL`] entry in that order.
    pub formats: Vec<(TextureFormat, FormatCaps)>,
}

impl Capabilities {
    /// What `format` can do (nothing, for a format missing from the record).
    #[must_use]
    pub fn format(&self, format: TextureFormat) -> FormatCaps {
        self.formats
            .iter()
            .find(|(f, _)| *f == format)
            .map(|(_, caps)| *caps)
            .unwrap_or_default()
    }

    /// The baseline every supported device reaches (`wgpu`'s default limits, the WebGPU core
    /// formats, no optional feature): what a device-free renderer and its tests assume.
    #[must_use]
    pub fn software_baseline() -> Self {
        let defaults = wgpu::Limits::default();
        Self {
            adapter: AdapterInfo {
                name: "baseline".to_owned(),
                backend: "none".to_owned(),
                kind: DeviceKind::Software,
            },
            limits: limits_of(&defaults),
            features: Features {
                timestamps: false,
                vertex_storage: false,
            },
            formats: TextureFormat::ALL
                .iter()
                .map(|f| (*f, baseline_format(*f)))
                .collect(),
        }
    }
}

pub(crate) fn limits_of(limits: &wgpu::Limits) -> Limits {
    Limits {
        max_texture_side: limits.max_texture_dimension_2d,
        max_texture_layers: limits.max_texture_array_layers,
        max_color_attachments: limits.max_color_attachments,
        max_bind_groups: limits.max_bind_groups,
        max_uniform_binding: limits.max_uniform_buffer_binding_size,
    }
}

/// The WebGPU core guarantees for `format`.
fn baseline_format(format: TextureFormat) -> FormatCaps {
    let depth = format.is_depth();
    FormatCaps {
        render_target: true,
        sampled: true,
        filterable: !depth,
        blendable: !depth,
        depth,
        multisample_2: false,
        multisample_4: true,
        multisample_8: false,
    }
}

/// What `format` can do on a device whose adapter is `adapter`. Without the adapter-specific
/// format features on the device, only the WebGPU core guarantees hold (4 samples, never 2 or
/// 8), so those are what the record says.
pub(crate) fn format_caps(
    adapter: &wgpu::Adapter,
    format: TextureFormat,
    adapter_specific: bool,
) -> FormatCaps {
    if !adapter_specific {
        return FormatCaps {
            multisample_2: false,
            multisample_8: false,
            ..adapter_caps(adapter, format)
        };
    }
    adapter_caps(adapter, format)
}

/// What the adapter says `format` can do.
fn adapter_caps(adapter: &wgpu::Adapter, format: TextureFormat) -> FormatCaps {
    let features = adapter.get_texture_format_features(format.to_wgpu());
    let usages = features.allowed_usages;
    let flags = features.flags;
    FormatCaps {
        render_target: usages.contains(wgpu::TextureUsages::RENDER_ATTACHMENT),
        sampled: usages.contains(wgpu::TextureUsages::TEXTURE_BINDING),
        filterable: flags.contains(wgpu::TextureFormatFeatureFlags::FILTERABLE),
        blendable: flags.contains(wgpu::TextureFormatFeatureFlags::BLENDABLE),
        depth: format.is_depth(),
        multisample_2: flags.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X2),
        multisample_4: flags.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4),
        multisample_8: flags.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X8),
    }
}
