//! GPU hardware interface of Atlas: the only crate that names the graphics library.
//!
//! The rest of the engine sees Atlas types (`Gpu`, `Buffer`, `Texture`, `RenderPipeline`...), so
//! the backend can change without touching it (see ADR 0019).

mod adapter;
#[cfg(test)]
mod adapter_tests;
mod binding;
mod buffer;
mod caps;
mod compute;
#[cfg(test)]
mod depth_tests;
mod error_sink;
#[cfg(test)]
mod error_sink_tests;
pub mod errors;
#[cfg(test)]
mod feature_tests;
mod frame;
mod gpu;
#[cfg(test)]
mod indirect_tests;
#[cfg(test)]
mod loss_tests;
#[cfg(test)]
mod mips_tests;
mod pipeline;
mod recovery;
#[cfg(test)]
mod recovery_tests;
#[cfg(test)]
mod shared_tests;
mod state;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod stress_tests;
mod surface;
#[cfg(test)]
mod surface_tests;
#[cfg(any(test, feature = "test-device"))]
mod test_window;
#[cfg(test)]
mod tests;
mod texture;
mod timing;
#[cfg(test)]
mod timing_tests;

pub use binding::{
    AddressMode, BindLayout, Binding, BindingKind, FilterMode, Resource, Sampler, SamplerDesc,
    Stages, MAX_ANISOTROPY,
};
pub use buffer::{Buffer, BufferUsage};
pub use caps::{Capabilities, Features, FormatCaps, Limits};
pub use compute::{ComputePass, ComputePipeline};
pub use error_sink::{as_error, GpuError, GpuErrors, GPU_ERRORS_KEPT};
pub use frame::{Frame, PassDesc, RenderPass};
pub use gpu::{AdapterInfo, DeviceId, DeviceKind, Gpu, TEXTURE_SIDE_CAP};
pub use pipeline::{
    BindGroup, BlendMode, CullMode, DepthMode, PipelineDesc, PrimitiveTopology, RenderPipeline,
    Shader, StepMode, VertexAttribute, VertexFormat, VertexLayout,
};
pub use recovery::{DeviceRecovery, LOSSES_IN_A_MINUTE, LOSS_WINDOW, RECREATE_TRIES};
pub use state::{
    ColorAttachment, ColorTarget, Compare, DepthAttachment, DepthBias, DepthLoad, DepthState,
    LoadOp, PipelineState, RenderPassDesc,
};
pub use surface::{PresentMode, Surface, SurfaceFrame, SURFACE_LOSSES_IN_A_ROW};
#[cfg(any(test, feature = "test-device"))]
pub use test_window::{SurfaceFault, TestWindow};
pub use texture::{mip_level_count, Texture, TextureFormat, TextureShape, TextureUsage};
pub use timing::{PassTimer, PassTiming};
