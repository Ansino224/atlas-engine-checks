//! What the Studio's window draws with: the device, the surface, the presenter of the interface
//! and the viewport's renderer. They are made together, at the start and after a loss; the
//! viewport's first pass is drawn on a thread of its own meanwhile (L-studio-123).

use atlas_core::Result;
use atlas_rhi::{Gpu, GpuErrors, PresentMode, Surface as WindowSurface};
use atlas_ui_host::Presenter;

use crate::viewport::render::ViewportRenderer;
use crate::viewport::warm::Warming;

/// What the window draws with; all of it goes when its device or surface is lost.
pub(super) struct Gfx {
    pub(super) gpu: Gpu,
    pub(super) surface: WindowSurface,
    pub(super) presenter: Presenter,
    pub(super) viewport: Warming,
    /// The Game panel's last frame on the GPU, and its generation.
    pub(super) game: Option<(atlas_rhi::Texture, u64)>,
}

/// Uploads the run's newest frame for the Game panel's layer when its generation moved; `true`
/// when it uploaded one (the window presents again).
pub(super) fn upload_game(
    gfx: &mut Gfx,
    frame: &crate::play::Frame,
    generation: u64,
) -> Result<bool> {
    if gfx.game.as_ref().is_some_and(|(_, g)| *g == generation) {
        return Ok(false);
    }
    let fits = gfx
        .game
        .as_ref()
        .is_some_and(|(t, _)| (t.width(), t.height()) == (frame.width, frame.height));
    if !fits {
        let texture = gfx.gpu.create_texture(
            "game view",
            frame.width,
            frame.height,
            crate::viewport::render::FORMAT,
            atlas_rhi::TextureUsage::SAMPLED,
        )?;
        gfx.game = Some((texture, generation));
    }
    if let Some((texture, g)) = gfx.game.as_mut() {
        gfx.gpu.write_texture(texture, &frame.pixels)?;
        *g = generation;
    }
    Ok(true)
}

/// The device and the surface of `window` (the Studio's own, or a test's).
pub(super) type Opener = Box<dyn Fn(PresentMode) -> Result<(Gpu, WindowSurface)>>;

/// Makes what the window draws with, on a device and a surface of `opener`.
pub(super) fn open(
    opener: &Opener,
    mode: PresentMode,
    timing: bool,
    errors: &GpuErrors,
) -> Result<Gfx> {
    let (mut gpu, surface) = opener(mode)?;
    gpu.send_errors_to(errors);
    let presenter = Presenter::new(&gpu, &surface)?;
    let mut viewport = ViewportRenderer::new(&gpu)?;
    if timing {
        // An adapter without timestamp queries measures nothing; the view still draws.
        let _ = viewport.renderer_mut().set_gpu_timing(&gpu, true);
    }
    let viewport = Warming::start(&gpu, viewport)?;
    Ok(Gfx {
        gpu,
        surface,
        presenter,
        viewport,
        game: None,
    })
}
