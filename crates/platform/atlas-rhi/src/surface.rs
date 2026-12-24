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

/// The images of a window, as a [`Surface`] uses them: the graphics library's surface, or a
/// test's window (`TestWindow`), so every loss is tested without a fault of a real driver.
pub(crate) trait Images: Send + Sync {
    /// Makes the images for `config`; the library's words when it refuses.
    fn configure(
        &self,
        gpu: &Gpu,
        config: &wgpu::SurfaceConfiguration,
    ) -> std::result::Result<(), String>;

    /// The next image, and whether the images should be made again after it.
    fn next(
        &self,
        gpu: &Gpu,
        format: TextureFormat,
    ) -> std::result::Result<(SurfaceFrame, bool), Missed>;
}

/// Why a window gave no image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Missed {
    /// Nobody can see the window.
    Occluded,
    /// No image came in time.
    Timeout,
    /// The images no longer fit the window.
    Outdated,
    /// The window gives no image any more, or the library refuses to ask for one; why.
    Lost(String),
}

impl Images for wgpu::Surface<'static> {
    fn configure(
        &self,
        gpu: &Gpu,
        config: &wgpu::SurfaceConfiguration,
    ) -> std::result::Result<(), String> {
        // Caught here: a surface made again is not an error of the run, and one left without
        // images panics in the library at the next request (wgpu 30, `handle_error_fatal`).
        match gpu.caught(|| self.configure(&gpu.device, config)).1 {
            Some(error) => Err(error.to_string()),
            // The library does not report a lost device as an error.
            None => gpu.lost().map_or(Ok(()), Err),
        }
    }

    fn next(
        &self,
        gpu: &Gpu,
        format: TextureFormat,
    ) -> std::result::Result<(SurfaceFrame, bool), Missed> {
        use wgpu::CurrentSurfaceTexture as Current;
        let (current, refused) = gpu.caught(|| self.get_current_texture());
        let (frame, again) = match current {
            Current::Success(frame) => (frame, false),
            Current::Suboptimal(frame) => (frame, true),
            Current::Occluded => return Err(Missed::Occluded),
            Current::Timeout => return Err(Missed::Timeout),
            Current::Outdated => return Err(Missed::Outdated),
            Current::Lost => return Err(Missed::Lost("the window's images are gone".to_owned())),
            Current::Validation => {
                let why = refused.map_or_else(|| "refused".to_owned(), |e| e.to_string());
                return Err(Missed::Lost(why));
            }
        };
        let texture = Texture::wrap(frame.texture.clone(), format);
        Ok((SurfaceFrame::of(texture, Some(frame)), again))
    }
}

/// Makes the window's surface again, from the instance and the window it was made from.
pub(crate) type Remake = Box<dyn Fn() -> Result<Box<dyn Images>> + Send + Sync>;

/// Counts the surfaces lost in a row.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LostRow(u32);

impl LostRow {
    /// One more loss, for `reason`.
    ///
    /// # Errors
    /// `ATL-RHI-0006` at the [`SURFACE_LOSSES_IN_A_ROW`]th loss in a row.
    pub(crate) fn lost(&mut self, reason: &str) -> Result<()> {
        self.0 += 1;
        if self.0 >= SURFACE_LOSSES_IN_A_ROW {
            self.0 = 0;
            return Err(err!(
                SURFACE_FAILED,
                reason = format!(
                    "the surface was lost {SURFACE_LOSSES_IN_A_ROW} times in a row: {reason}"
                )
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
    /// `None` between a loss and the next acquire, which makes them again.
    images: Option<Box<dyn Images>>,
    remake: Remake,
    /// The presentation modes the window has.
    modes: Vec<wgpu::PresentMode>,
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
    /// What the window shows; a test's window shows nothing.
    shown: Option<wgpu::SurfaceTexture>,
    texture: Texture,
}

impl SurfaceFrame {
    pub(crate) fn of(texture: Texture, shown: Option<wgpu::SurfaceTexture>) -> Self {
        Self { shown, texture }
    }

    /// Returns the texture to render into.
    #[must_use]
    pub fn texture(&self) -> &Texture {
        &self.texture
    }
}

/// What a surface is made of.
pub(crate) struct Parts {
    pub(crate) images: Box<dyn Images>,
    pub(crate) remake: Remake,
    pub(crate) modes: Vec<wgpu::PresentMode>,
    pub(crate) config: wgpu::SurfaceConfiguration,
    pub(crate) format: TextureFormat,
    pub(crate) size: (u32, u32),
}

impl Surface {
    pub(crate) fn new(
        (surface, remake): (wgpu::Surface<'static>, Remake),
        adapter: &wgpu::Adapter,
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
        Ok(Self::of(Parts {
            images: Box::new(surface),
            remake,
            modes: caps.present_modes,
            config,
            format,
            size,
        }))
    }

    /// A surface whose images are made at the first [`Surface::acquire`].
    pub(crate) fn of(parts: Parts) -> Self {
        Self {
            images: Some(parts.images),
            remake: parts.remake,
            modes: parts.modes,
            config: parts.config,
            format: parts.format,
            size: parts.size,
            needs_configure: true,
            lost: LostRow::default(),
            inject: false,
        }
    }

    /// Returns the surface format; create the renderer with it.
    #[must_use]
    pub fn format(&self) -> TextureFormat {
        self.format
    }

    /// Returns the size the surface was last given.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Changes the size (window resize); the next [`Surface::acquire`] makes the images for it. A
    /// zero size pauses drawing until a real size arrives (a minimised window).
    pub fn resize(&mut self, width: u32, height: u32) {
        self.needs_configure |= (width, height) != self.size;
        self.size = (width, height);
    }

    /// Changes how frames are presented, to the closest mode the window has; the next
    /// [`Surface::acquire`] makes the images for it.
    pub fn set_present_mode(&mut self, requested: PresentMode) {
        let mode = resolve_present_mode(requested, &self.modes);
        self.needs_configure |= mode != self.config.present_mode;
        self.config.present_mode = mode;
    }

    /// Returns how frames are presented: the mode the window has, which may not be the one asked
    /// for.
    #[must_use]
    pub fn present_mode(&self) -> PresentMode {
        match self.config.present_mode {
            wgpu::PresentMode::Immediate => PresentMode::Immediate,
            wgpu::PresentMode::Mailbox => PresentMode::Mailbox,
            wgpu::PresentMode::FifoRelaxed => PresentMode::Adaptive,
            _ => PresentMode::Vsync,
        }
    }

    /// Acquires the next image to draw into.
    ///
    /// Returns `Ok(None)` when there is nothing to draw this time (zero size, occluded window, no
    /// image in time, or the images were lost and are made again at the next call): skip the frame
    /// and try again. Outdated images (the window grew since they were made) are made again in
    /// this call, once, so the drag of an edge skips no frame. A surface that the graphics library
    /// refuses is a lost one.
    ///
    /// # Errors
    /// `ATL-RHI-0010` if the device is lost; `ATL-RHI-0006` if the surface cannot be made again
    /// or was lost [`SURFACE_LOSSES_IN_A_ROW`] times in a row. Either way make the device and
    /// the surface again ([`Gpu::for_window`]).
    pub fn acquire(&mut self, gpu: &Gpu) -> Result<Option<SurfaceFrame>> {
        gpu.check_device()?;
        if self.size.0 == 0 || self.size.1 == 0 {
            return Ok(None);
        }
        if std::mem::take(&mut self.inject) {
            return self.lose(gpu, "injected");
        }
        if self.images.is_none() {
            self.images = Some((self.remake)()?);
            self.needs_configure = true;
        }
        let Some(images) = self.images.as_ref() else {
            return Ok(None);
        };
        let mut outdated = false;
        loop {
            if self.needs_configure {
                (self.config.width, self.config.height) = self.size;
                if let Err(reason) = images.configure(gpu, &self.config) {
                    return self.lose(gpu, &reason);
                }
                self.needs_configure = false;
            }
            match images.next(gpu, self.format) {
                Ok((frame, again)) => {
                    self.lost.acquired();
                    self.needs_configure = again;
                    return Ok(Some(frame));
                }
                Err(Missed::Occluded) => return Ok(None),
                Err(Missed::Outdated) if !outdated => {
                    (self.needs_configure, outdated) = (true, true);
                }
                Err(Missed::Timeout | Missed::Outdated) => {
                    self.needs_configure = true;
                    return Ok(None);
                }
                Err(Missed::Lost(reason)) => return self.lose(gpu, &reason),
            }
        }
    }

    /// The surface is lost: the next [`Surface::acquire`] makes it again. The old images go now,
    /// because a window holds one set at a time.
    fn lose(&mut self, gpu: &Gpu, reason: &str) -> Result<Option<SurfaceFrame>> {
        self.images = None;
        gpu.check_device()?;
        self.lost.lost(reason)?;
        Ok(None)
    }

    /// Makes the next [`Surface::acquire`] see a lost surface, as after a display change: the
    /// recovery tests and the Studio's `lose-surface` script statement use it.
    pub fn inject_lost(&mut self) {
        self.inject = true;
    }
}

impl Gpu {
    /// Presents a rendered surface image. Submit the commands that draw into it first.
    pub fn present(&self, frame: SurfaceFrame) {
        if let Some(shown) = frame.shown {
            self.queue.present(shown);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{choose_format, resolve_present_mode, LostRow, PresentMode};
    use crate::TextureFormat;

    #[test]
    fn a_lost_surface_is_made_again_until_three_in_a_row() {
        let mut row = LostRow::default();
        assert!(row.lost("gone").is_ok(), "the first loss is made again");
        assert!(row.lost("gone").is_ok(), "the second too");
        let error = row.lost("gone").unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-RHI-0006");
        assert!(error.to_string().contains("gone"), "{error}");
        // An acquired image ends the row.
        assert!(row.lost("gone").is_ok());
        row.acquired();
        assert!(row.lost("gone").is_ok());
        assert!(row.lost("gone").is_ok());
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
