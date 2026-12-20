//! Window surfaces and presentation.

use atlas_core::{err, Result};

use crate::errors::SURFACE_FAILED;
use crate::{Gpu, Texture, TextureFormat};

/// How frames are presented to the display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresentMode {
    /// Wait for the display refresh (no tearing). Supported everywhere.
    Vsync,
    /// Present immediately (may tear, lowest latency).
    Immediate,
    /// Wait for the refresh without blocking the renderer; the newest frame wins.
    Mailbox,
    /// Wait for the refresh, but tear instead of stalling when a frame is late.
    Adaptive,
}

/// Picks the closest mode the surface supports. `Vsync` (and any mode that is not supported)
/// resolves to `Fifo`, which every surface supports; `Immediate` falls back to `Mailbox` first.
pub(crate) fn resolve_present_mode(
    requested: PresentMode,
    supported: &[wgpu::PresentMode],
) -> wgpu::PresentMode {
    use wgpu::PresentMode as W;
    let has = |mode| supported.contains(&mode);
    match requested {
        PresentMode::Immediate if has(W::Immediate) => W::Immediate,
        PresentMode::Immediate | PresentMode::Mailbox if has(W::Mailbox) => W::Mailbox,
        PresentMode::Adaptive if has(W::FifoRelaxed) => W::FifoRelaxed,
        _ => W::Fifo,
    }
}

/// Picks the surface format: sRGB formats first (the renderer writes linear colour and lets the
/// hardware encode), then linear ones; formats Atlas does not know are ignored.
pub(crate) fn choose_format(supported: &[wgpu::TextureFormat]) -> Option<TextureFormat> {
    const PREFERENCE: [TextureFormat; 4] = [
        TextureFormat::Bgra8UnormSrgb,
        TextureFormat::Rgba8UnormSrgb,
        TextureFormat::Bgra8Unorm,
        TextureFormat::Rgba8Unorm,
    ];
    PREFERENCE
        .into_iter()
        .find(|format| supported.contains(&format.to_wgpu()))
}

/// A window surface the renderer can draw into and present.
pub struct Surface {
    raw: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    format: TextureFormat,
    /// The size the user asked for; zero in either axis means "nothing to draw".
    size: (u32, u32),
    needs_configure: bool,
}

/// One acquired surface image. Render into [`SurfaceFrame::texture`], submit, then present with
/// [`Gpu::present`].
pub struct SurfaceFrame {
    surface_texture: wgpu::SurfaceTexture,
    texture: Texture,
}

impl SurfaceFrame {
    /// Returns the texture to render into.
    #[must_use]
    pub fn texture(&self) -> &Texture {
        &self.texture
    }
}

impl Surface {
    pub(crate) fn new(
        surface: wgpu::Surface<'static>,
        adapter: &wgpu::Adapter,
        gpu: &Gpu,
        size: (u32, u32),
        present: PresentMode,
    ) -> Result<Self> {
        let caps = surface.get_capabilities(adapter);
        let format = choose_format(&caps.formats).ok_or_else(|| {
            err!(
                SURFACE_FAILED,
                reason = "the surface supports no colour format Atlas can use"
            )
        })?;
        let mut config = surface
            .get_default_config(adapter, size.0.max(1), size.1.max(1))
            .ok_or_else(|| {
                err!(
                    SURFACE_FAILED,
                    reason = "the surface is not compatible with the adapter"
                )
            })?;
        config.format = format.to_wgpu();
        config.present_mode = resolve_present_mode(present, &caps.present_modes);
        let mut this = Self {
            raw: surface,
            config,
            format,
            size,
            needs_configure: true,
        };
        this.configure(gpu);
        Ok(this)
    }

    /// Returns the surface format; create the renderer with it.
    #[must_use]
    pub fn format(&self) -> TextureFormat {
        self.format
    }

    /// Returns the size the surface is configured for.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Changes the size (window resize). A zero size is remembered and pauses drawing until a
    /// real size arrives (a minimised window).
    pub fn resize(&mut self, gpu: &Gpu, width: u32, height: u32) {
        if (width, height) == self.size && !self.needs_configure {
            return;
        }
        self.size = (width, height);
        self.needs_configure = true;
        self.configure(gpu);
    }

    fn configure(&mut self, gpu: &Gpu) {
        if self.size.0 == 0 || self.size.1 == 0 {
            return;
        }
        self.config.width = self.size.0;
        self.config.height = self.size.1;
        self.raw.configure(&gpu.device, &self.config);
        self.needs_configure = false;
    }

    /// Acquires the next image to draw into.
    ///
    /// Returns `Ok(None)` when there is nothing to draw this time (zero size, occluded window,
    /// timeout, or the surface was outdated and has been reconfigured): skip the frame and try
    /// again.
    ///
    /// # Errors
    /// `ATL-RHI-0006` if the surface was lost and must be recreated.
    pub fn acquire(&mut self, gpu: &Gpu) -> Result<Option<SurfaceFrame>> {
        use wgpu::CurrentSurfaceTexture as Current;
        if self.needs_configure {
            self.configure(gpu);
        }
        if self.size.0 == 0 || self.size.1 == 0 {
            return Ok(None);
        }
        match self.raw.get_current_texture() {
            Current::Success(frame) => Ok(Some(self.frame(frame))),
            Current::Suboptimal(frame) => {
                self.needs_configure = true;
                Ok(Some(self.frame(frame)))
            }
            Current::Timeout | Current::Occluded | Current::Validation => Ok(None),
            Current::Outdated => {
                self.needs_configure = true;
                self.configure(gpu);
                Ok(None)
            }
            Current::Lost => Err(err!(SURFACE_FAILED, reason = "the surface was lost")),
        }
    }

    fn frame(&self, surface_texture: wgpu::SurfaceTexture) -> SurfaceFrame {
        let texture = Texture::wrap(surface_texture.texture.clone(), self.format);
        SurfaceFrame {
            surface_texture,
            texture,
        }
    }
}

impl Gpu {
    /// Presents a rendered surface image. Submit the commands that draw into it first.
    pub fn present(&self, frame: SurfaceFrame) {
        self.queue.present(frame.surface_texture);
    }
}

#[cfg(test)]
mod tests {
    use super::{choose_format, resolve_present_mode, PresentMode};
    use crate::TextureFormat;

    #[test]
    fn vsync_always_uses_fifo_which_every_surface_supports() {
        assert_eq!(
            resolve_present_mode(PresentMode::Vsync, &[]),
            wgpu::PresentMode::Fifo
        );
    }

    #[test]
    fn requested_modes_fall_back_in_order_when_unsupported() {
        use wgpu::PresentMode as W;
        assert_eq!(
            resolve_present_mode(PresentMode::Immediate, &[W::Fifo, W::Immediate]),
            W::Immediate
        );
        assert_eq!(
            resolve_present_mode(PresentMode::Immediate, &[W::Fifo, W::Mailbox]),
            W::Mailbox
        );
        assert_eq!(
            resolve_present_mode(PresentMode::Immediate, &[W::Fifo]),
            W::Fifo
        );
        assert_eq!(
            resolve_present_mode(PresentMode::Mailbox, &[W::Fifo, W::Mailbox]),
            W::Mailbox
        );
        assert_eq!(
            resolve_present_mode(PresentMode::Mailbox, &[W::Fifo, W::Immediate]),
            W::Fifo
        );
        assert_eq!(
            resolve_present_mode(PresentMode::Adaptive, &[W::Fifo, W::FifoRelaxed]),
            W::FifoRelaxed
        );
        assert_eq!(
            resolve_present_mode(PresentMode::Adaptive, &[W::Fifo]),
            W::Fifo
        );
    }

    #[test]
    fn srgb_formats_are_preferred_and_unknown_ones_are_ignored() {
        use wgpu::TextureFormat as W;
        assert_eq!(
            choose_format(&[W::Rgba16Float, W::Bgra8Unorm, W::Bgra8UnormSrgb]),
            Some(TextureFormat::Bgra8UnormSrgb)
        );
        assert_eq!(
            choose_format(&[W::Rgba8Unorm, W::Rgba8UnormSrgb]),
            Some(TextureFormat::Rgba8UnormSrgb)
        );
        assert_eq!(
            choose_format(&[W::Bgra8Unorm]),
            Some(TextureFormat::Bgra8Unorm)
        );
        assert_eq!(choose_format(&[W::Rgba16Float, W::R8Unorm]), None);
        assert_eq!(choose_format(&[]), None);
    }
}
