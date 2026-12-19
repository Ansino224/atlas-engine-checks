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

/// Surfaces lost in a row, with no image acquired between them, that make
/// [`Surface::acquire`] give up: the device is likely lost too, and the caller makes everything
/// again (runtime robustness RR-4).
// fixed: runtime robustness section 4, "three losses in a row go to the device-loss path"
pub const SURFACE_LOSSES_IN_A_ROW: u32 = 3;

/// Makes the window's surface again, from the instance and the window it was made from.
pub(crate) type Remake = Box<dyn Fn() -> Result<wgpu::Surface<'static>> + Send + Sync>;

/// Counts the surfaces lost in a row.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LostRow(u32);

impl LostRow {
    /// One more loss.
    ///
    /// # Errors
    /// `ATL-RHI-0006` at the [`SURFACE_LOSSES_IN_A_ROW`]th loss in a row.
    pub(crate) fn lost(&mut self) -> Result<()> {
        self.0 += 1;
        if self.0 >= SURFACE_LOSSES_IN_A_ROW {
            self.0 = 0;
            return Err(err!(
                SURFACE_FAILED,
                reason = format!("the surface was lost {SURFACE_LOSSES_IN_A_ROW} times in a row")
            ));
        }
        Ok(())
    }

    /// An image was acquired: the row ends.
    pub(crate) fn acquired(&mut self) {
        self.0 = 0;
    }
}

/// A window surface the renderer can draw into and present.
pub struct Surface {
    /// `None` between a loss and the surface made again.
    raw: Option<wgpu::Surface<'static>>,
    remake: Remake,
    config: wgpu::SurfaceConfiguration,
    format: TextureFormat,
    /// The size the user asked for; zero in either axis means "nothing to draw".
    size: (u32, u32),
    needs_configure: bool,
    lost: LostRow,
    /// The next acquire sees a lost surface ([`Surface::inject_lost`]).
    inject: bool,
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
        (surface, remake): (wgpu::Surface<'static>, Remake),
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
            raw: Some(surface),
            remake,
            config,
            format,
            size,
            needs_configure: true,
            lost: LostRow::default(),
            inject: false,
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
        let Some(raw) = self.raw.as_ref() else {
            return;
        };
        self.config.width = self.size.0;
        self.config.height = self.size.1;
        raw.configure(&gpu.device, &self.config);
        self.needs_configure = false;
    }

    /// Acquires the next image to draw into.
    ///
    /// Returns `Ok(None)` when there is nothing to draw this time (zero size, occluded window,
    /// timeout, the surface was outdated and has been reconfigured, or it was lost and has been
    /// made again from the window): skip the frame and try again.
    ///
    /// # Errors
    /// `ATL-RHI-0010` if the device is lost; `ATL-RHI-0006` if the surface cannot be made again
    /// or was lost [`SURFACE_LOSSES_IN_A_ROW`] times in a row. Either way make the device and
    /// the surface again ([`Gpu::for_window`]).
    pub fn acquire(&mut self, gpu: &Gpu) -> Result<Option<SurfaceFrame>> {
        use wgpu::CurrentSurfaceTexture as Current;
        gpu.check_device()?;
        if self.raw.is_none() {
            self.raw = Some((self.remake)()?);
            self.needs_configure = true;
        }
        if self.needs_configure {
            self.configure(gpu);
        }
        if self.size.0 == 0 || self.size.1 == 0 {
            return Ok(None);
        }
        let Some(raw) = self.raw.as_ref() else {
            return Ok(None);
        };
        // An injected loss acquires no image: the surface is dropped below, and an image still
        // held would outlive its swap chain (the Vulkan backend panics on that).
        let current = if std::mem::take(&mut self.inject) {
            Current::Lost
        } else {
            raw.get_current_texture()
        };
        match current {
            Current::Success(frame) => {
                self.lost.acquired();
                Ok(Some(self.frame(frame)))
            }
            Current::Suboptimal(frame) => {
                self.lost.acquired();
                self.needs_configure = true;
                Ok(Some(self.frame(frame)))
            }
            Current::Timeout | Current::Occluded | Current::Validation => Ok(None),
            Current::Outdated => {
                self.needs_configure = true;
                self.configure(gpu);
                Ok(None)
            }
            Current::Lost => {
                self.lost.lost()?;
                // The old surface goes first: a window holds one swap chain at a time.
                self.raw = None;
                self.raw = Some((self.remake)()?);
                self.needs_configure = true;
                self.configure(gpu);
                Ok(None)
            }
        }
    }

    /// Makes the next [`Surface::acquire`] see a lost surface, as after a display change: the
    /// recovery tests and the Studio's `lose-surface` script statement use it.
    pub fn inject_lost(&mut self) {
        self.inject = true;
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
    use super::{choose_format, resolve_present_mode, LostRow, PresentMode};
    use crate::TextureFormat;

    #[test]
    fn a_lost_surface_is_made_again_until_three_in_a_row() {
        let mut row = LostRow::default();
        assert!(row.lost().is_ok(), "the first loss is made again");
        assert!(row.lost().is_ok(), "the second too");
        let error = row.lost().unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-RHI-0006");
        // An acquired image ends the row.
        assert!(row.lost().is_ok());
        row.acquired();
        assert!(row.lost().is_ok());
        assert!(row.lost().is_ok());
    }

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
