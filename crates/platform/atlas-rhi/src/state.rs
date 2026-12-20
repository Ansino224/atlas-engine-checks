//! Render state as data (gpu-interface-v1 slice GI-1): the depth compare and write of a
//! pipeline, its colour targets each with its own blend, and the attachments of a pass with
//! their load operations and the depth clear value.

use crate::{BlendMode, DepthMode, Texture, TextureFormat};

/// How a depth (or comparison-sampler) test compares a new value with the stored one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compare {
    /// Never passes.
    Never,
    /// Passes when the new value is smaller.
    Less,
    /// Passes when the new value is smaller or equal.
    LessEqual,
    /// Passes when the values are equal.
    Equal,
    /// Passes when the new value is larger.
    Greater,
    /// Passes when the new value is larger or equal: the reverse-Z test.
    GreaterEqual,
    /// Passes when the values differ.
    NotEqual,
    /// Always passes.
    Always,
}

impl Compare {
    pub(crate) fn to_wgpu(self) -> wgpu::CompareFunction {
        match self {
            Self::Never => wgpu::CompareFunction::Never,
            Self::Less => wgpu::CompareFunction::Less,
            Self::LessEqual => wgpu::CompareFunction::LessEqual,
            Self::Equal => wgpu::CompareFunction::Equal,
            Self::Greater => wgpu::CompareFunction::Greater,
            Self::GreaterEqual => wgpu::CompareFunction::GreaterEqual,
            Self::NotEqual => wgpu::CompareFunction::NotEqual,
            Self::Always => wgpu::CompareFunction::Always,
        }
    }
}

/// A depth offset added to every fragment of a pipeline before it is tested and written: what
/// a shadow pass uses so a surface does not shadow itself ("acne"). The offset is
/// `constant * r + slope_scale * m`, with `r` the smallest step of the depth format and `m` the
/// largest depth slope of the triangle per pixel; under reverse-Z a negative value moves a
/// surface away from the viewer. All zero by default: no offset.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DepthBias {
    /// Steps of the depth format added to every fragment.
    pub constant: i32,
    /// Factor of the triangle's depth slope added to every fragment.
    pub slope_scale: f32,
    /// The largest offset in magnitude; 0 means no limit.
    pub clamp: f32,
}

/// The depth test and write of a pipeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DepthState {
    /// The test.
    pub compare: Compare,
    /// Whether a passing fragment writes its depth.
    pub write: bool,
    /// The offset added before the test ([`DepthBias::default`]: none).
    pub bias: DepthBias,
}

impl DepthState {
    /// This state with `bias` added to every fragment.
    #[must_use]
    pub fn with_bias(self, bias: DepthBias) -> Self {
        Self { bias, ..self }
    }
}

impl DepthMode {
    /// The state of this mode with the conventional depth (near is 0, far is 1, cleared to 1):
    /// `Less`.
    #[must_use]
    pub fn forward(self) -> DepthState {
        self.with(Compare::Less)
    }

    /// The state of this mode under reverse-Z (near is 1, far or infinity is 0, cleared to 0):
    /// `GreaterEqual`.
    #[must_use]
    pub fn reversed(self) -> DepthState {
        self.with(Compare::GreaterEqual)
    }

    fn with(self, test: Compare) -> DepthState {
        match self {
            Self::Write => DepthState {
                compare: test,
                write: true,
                bias: DepthBias::default(),
            },
            Self::Read => DepthState {
                compare: test,
                write: false,
                bias: DepthBias::default(),
            },
            Self::Off => DepthState {
                compare: Compare::Always,
                write: false,
                bias: DepthBias::default(),
            },
        }
    }
}

/// One colour target of a pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColorTarget {
    /// Its format.
    pub format: TextureFormat,
    /// How the fragment's output for it combines with what is there.
    pub blend: BlendMode,
}

/// The render state of a pipeline beyond [`crate::PipelineDesc`]: the depth state and, when
/// `targets` is given, the colour targets in `@location` order (replacing the description's
/// single `color_format` and `blend`; an empty list is a depth-only pipeline).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PipelineState<'a> {
    /// The depth test and write (used when the description has a depth format).
    pub depth: DepthState,
    /// The colour targets; `None` means the one target of the description.
    pub targets: Option<&'a [ColorTarget]>,
}

/// What a pass does with an attachment's contents when it begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LoadOp {
    /// Clears the colour attachment to this value (red, green, blue, alpha).
    Clear([f64; 4]),
    /// Keeps what an earlier pass left.
    Load,
}

/// One colour attachment of a pass.
#[derive(Clone, Copy)]
pub struct ColorAttachment<'a> {
    /// The texture drawn into.
    pub texture: &'a Texture,
    /// What happens to its contents when the pass begins.
    pub load: LoadOp,
    /// If set, `texture` is multisampled and is resolved into this one at the end of the pass
    /// (the samples are then discarded).
    pub resolve: Option<&'a Texture>,
}

/// What a pass does with the depth attachment when it begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DepthLoad {
    /// Clears it to this value (1.0 for the conventional depth, 0.0 for reverse-Z).
    Clear(f32),
    /// Keeps what an earlier pass left.
    Load,
}

/// The depth attachment of a pass.
#[derive(Clone, Copy)]
pub struct DepthAttachment<'a> {
    /// A texture of a depth format.
    pub texture: &'a Texture,
    /// What happens to its contents when the pass begins.
    pub load: DepthLoad,
}

/// The attachments of a render pass: any number of colour targets up to the device limit
/// (none for a depth-only pass) and an optional depth target.
#[derive(Clone, Copy)]
pub struct RenderPassDesc<'a> {
    /// The colour targets, in `@location` order.
    pub colors: &'a [ColorAttachment<'a>],
    /// The depth target.
    pub depth: Option<DepthAttachment<'a>>,
}
