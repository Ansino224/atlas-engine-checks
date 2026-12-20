//! The real window (feature `window`): opens it through `atlas-platform`, creates the graphics
//! when it exists, and runs a [`WindowLoop`] in it. With the feature `project`,
//! [`run_project_window`] shows a loaded project: its scene's meshes and textures uploaded once
//! (each texture with its own sampler; the decoded pixels are dropped after the upload), the
//! simulation on the window's thread, fed the window's input, drawn with its PBR materials
//! and the light, sky, fog, grade and sun shadow of the scene's `Environment` (the settings the Studio viewport uses) and the
//! point and spot lights of its `Light` entities (`Snapshot::lights`, set on the renderer with
//! `apply_lights` when they change). The renderer is made with the project's render settings
//! (`render.aa.*`, `render.scale`, `render.shadow.filter`; MSAA 4x and 3x3 PCF by default),
//! resolved on the window's device, and draws the sun's contact shadows of
//! `render.shadow.contact.*` (on by default). [`run_project_view`] draws the same scene with no window, on
//! a headless device (`GpuFrames`), and sends the read-back frames to the Studio's view.

use atlas_core::Result;
use atlas_platform::{
    App, Flow, FrameContext, InputState, NextFrame, Window, WindowApp, WindowConfig,
};
use atlas_render::{ContactShadow, Material, MeshData, RenderSettings, Renderer};
use atlas_rhi::{Gpu, PresentMode, Surface};
use atlas_scene_render::{Shading, TextureData};

use crate::frames::{look, prepare, upload};
use crate::{Controls, LoopOptions, LoopStats, Presenter, View, ViewSource, WindowLoop};

/// What to open and how the loop ends.
#[derive(Clone, Debug, Default)]
pub struct WindowRun {
    /// The window.
    pub window: WindowConfig,
    /// How the loop ends besides closing the window.
    pub options: LoopOptions,
    /// The meshes the pictures use, uploaded in this order: `DrawItem::mesh` is an index here.
    pub meshes: Vec<MeshData>,
    /// The textures the pictures use, uploaded in this order: `DrawItem::texture` is an index
    /// here.
    pub textures: Vec<TextureData>,
    /// The PBR materials, uploaded after the textures in this order: `DrawItem::material` is an
    /// index here.
    pub materials: Vec<Material>,
}

struct Graphics {
    gpu: Gpu,
    surface: Surface,
    renderer: Renderer,
}

/// Draws views on the surface of the window.
pub struct GpuPresenter {
    meshes: Vec<MeshData>,
    textures: Vec<TextureData>,
    materials: Vec<Material>,
    shading: Option<Shading>,
    /// The sun's contact shadows of the project (`render.shadow.contact.*`).
    contact: Option<ContactShadow>,
    /// What the renderer is made with on the window's device.
    render: RenderSettings,
    graphics: Option<Graphics>,
    /// The draw items of the last picture, a buffer kept across frames.
    items: Vec<atlas_render::DrawItem>,
    /// The game interface drawn over the scene (a run whose scene has `UiScreen` entities).
    #[cfg(feature = "game-ui")]
    ui: Option<crate::game_ui_window::UiLayer>,
    /// The debug overlay drawn over the scene while it is shown.
    #[cfg(feature = "debug-overlay")]
    overlay: Option<crate::overlay_window::OverlayLayer>,
}

impl GpuPresenter {
    pub(crate) fn new(
        meshes: Vec<MeshData>,
        (textures, materials): (Vec<TextureData>, Vec<Material>),
        shading: Option<Shading>,
    ) -> Self {
        Self {
            meshes,
            textures,
            materials,
            shading,
            contact: None,
            render: RenderSettings::default(),
            graphics: None,
            items: Vec::new(),
            #[cfg(feature = "game-ui")]
            ui: None,
            #[cfg(feature = "debug-overlay")]
            overlay: None,
        }
    }

    /// Uploads the meshes, textures and materials in order (their ids are the ones the parts
    /// use), each texture with its own sampler, then drops the texture list: the GPU holds the
    /// pixels (L-scene-render-06).
    pub(crate) fn upload(&mut self, gpu: &Gpu, renderer: &mut Renderer) -> Result<()> {
        let textures = std::mem::take(&mut self.textures);
        upload(gpu, renderer, &self.meshes, &textures, &self.materials)
    }

    fn init(&mut self, window: &Window) -> Result<()> {
        let (gpu, surface) = Gpu::for_window(window.clone(), window.size(), PresentMode::Vsync)?;
        let mut renderer = Renderer::with_settings(&gpu, surface.format(), &self.render)?;
        look(&mut renderer, self.shading.as_ref(), self.contact);
        self.upload(&gpu, &mut renderer)?;
        #[cfg(feature = "game-ui")]
        if let Some(ui) = self.ui.as_mut() {
            ui.init(&gpu, &surface)?;
        }
        #[cfg(feature = "debug-overlay")]
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.init(&gpu, &surface)?;
        }
        self.graphics = Some(Graphics {
            gpu,
            surface,
            renderer,
        });
        Ok(())
    }

    /// The bytes of decoded pixels the presenter still holds.
    #[cfg(test)]
    pub(crate) fn texture_bytes(&self) -> usize {
        self.textures.iter().map(|t| t.rgba.len()).sum()
    }

    /// The messages the graphics layer collected, which a clean run leaves empty.
    #[must_use]
    pub fn take_gpu_errors(&self) -> Vec<String> {
        self.graphics
            .as_ref()
            .map_or_else(Vec::new, |g| g.gpu.take_errors())
    }
}

impl Presenter for GpuPresenter {
    fn present(&mut self, view: &View, size: (u32, u32)) -> Result<bool> {
        let Some(g) = self.graphics.as_mut() else {
            return Ok(false);
        };
        if g.surface.size() != size {
            g.surface.resize(&g.gpu, size.0, size.1);
        }
        let s = &view.snapshot;
        prepare(&mut g.renderer, s)?;
        #[cfg(feature = "debug-overlay")]
        let rows = self
            .overlay
            .as_ref()
            .and_then(crate::overlay_window::OverlayLayer::rows);
        #[cfg(feature = "game-ui")]
        if let Some(ui) = self.ui.as_mut() {
            #[cfg(feature = "debug-overlay")]
            ui.set_overlay(rows);
            return ui.present(&g.gpu, &mut g.surface, &mut g.renderer, s, size);
        }
        #[cfg(feature = "debug-overlay")]
        if let (Some(rows), Some(overlay)) = (rows, self.overlay.as_mut()) {
            let gpu = (&g.gpu, &mut g.surface, &mut g.renderer);
            return overlay.present(gpu, s, size, &rows);
        }
        let Some(frame) = g.surface.acquire(&g.gpu)? else {
            return Ok(false);
        };
        s.fill_draw_items(&mut self.items);
        g.renderer.render(
            &g.gpu,
            frame.texture(),
            &s.camera,
            &s.light,
            &self.items,
            s.clear,
        )?;
        g.gpu.present(frame);
        Ok(true)
    }
}

/// Borrows the loop so its statistics survive the run, and the control lines of a run started
/// with `--control`.
struct Host<'a, 'c, S: ViewSource>(&'a mut WindowLoop<S, GpuPresenter>, Option<Controls<'c>>);

impl<S: ViewSource> App for Host<'_, '_, S> {
    fn frame(&mut self, ctx: &FrameContext<'_>, input: &InputState) -> Flow {
        match self.1.as_mut() {
            Some(controls) => self.0.frame_controlled(ctx, input, controls),
            None => self.0.frame(ctx, input),
        }
    }
}

impl<S: ViewSource> WindowApp for Host<'_, '_, S> {
    fn window_ready(&mut self, window: &Window) {
        if let Err(error) = self.0.presenter_mut().init(window) {
            self.0.fail(error);
        }
    }

    fn next_frame(&mut self) -> NextFrame {
        NextFrame::Now
    }
}

/// Opens a window and runs `source` in it until the window is closed, the loop's own end
/// conditions are met, or a tick or the graphics fail. The simulation ticks are fixed whatever
/// the frame rate; pictures are drawn at the rate of `run.window.target_fps`.
///
/// # Errors
/// The window errors of `atlas-platform`, the error of a failed tick or of the graphics layer, or
/// the messages the graphics validation collected.
pub fn run_window<S: ViewSource>(run: WindowRun, source: S) -> Result<LoopStats> {
    run_shaded(run, None, source)
}

/// [`run_window`] with the renderer set to `shading` once it exists (`None`: the engine
/// defaults).
fn run_shaded<S: ViewSource>(
    run: WindowRun,
    shading: Option<Shading>,
    source: S,
) -> Result<LoopStats> {
    let presenter = GpuPresenter::new(run.meshes, (run.textures, run.materials), shading);
    run_presented(&run.window, run.options, presenter, source, None)
}

/// Runs `source` and `presenter` in a window (see [`run_window`]), obeying `controls` when
/// given.
fn run_presented<S: ViewSource>(
    window: &WindowConfig,
    options: LoopOptions,
    presenter: GpuPresenter,
    source: S,
    controls: Option<Controls<'_>>,
) -> Result<LoopStats> {
    let mut window_loop = WindowLoop::new(source, presenter, options);
    atlas_platform::run_window(window, Host(&mut window_loop, controls))?;
    if let Some(error) = window_loop.take_failure() {
        return Err(error);
    }
    let errors = window_loop.presenter().take_gpu_errors();
    if !errors.is_empty() {
        return Err(atlas_core::AtlasError::Internal(errors.join("; ")));
    }
    Ok(window_loop.stats())
}

/// Opens a window and shows the loaded project `run` in it: the meshes and textures of its scene
/// are uploaded once (their ids are the ones its parts use), and the simulation ticks on the
/// window's thread at the run rate ([`ProjectSource`](crate::ProjectSource)), fed the window's
/// input every frame, until the window closes, `options` end the loop or a `stop` control line
/// arrives. With `controls` (a run started with `--control`) the window obeys the control lines
/// ([`WindowLoop::frame_controlled`]). The renderer draws with the run's
/// [`shading`](crate::ProjectRun::shading).
///
/// # Errors
/// As [`run_window`].
#[cfg(feature = "project")]
#[expect(
    clippy::needless_pass_by_value,
    reason = "the public signature takes the window config by value, as before"
)]
pub fn run_project_window(
    run: crate::ProjectRun,
    window: WindowConfig,
    options: LoopOptions,
    controls: Option<Controls<'_>>,
) -> Result<LoopStats> {
    run.begin_work("runtime.set-up");
    let run = with_audio(run);
    let (meshes, textures) = run.uploads();
    let materials = run.materials();
    let shading = run.shading().copied();
    let contact = run.contact_shadow();
    let render = run.render_settings();
    #[cfg(feature = "game-ui")]
    let view = run.ui_view();
    #[cfg_attr(
        not(feature = "debug-overlay"),
        expect(unused_mut, reason = "the overlay gets the system clipboard")
    )]
    let mut source = crate::ProjectSource::new(run)?;
    let mut presenter = GpuPresenter::new(meshes, (textures, materials), shading);
    presenter.render = render;
    presenter.contact = contact;
    #[cfg(feature = "debug-overlay")]
    {
        // Without a desktop clipboard the overlay copies into memory only.
        if let Ok(clipboard) = atlas_platform::SystemClipboard::open() {
            source.set_clipboard(Box::new(clipboard));
        }
        presenter.overlay = Some(crate::overlay_window::OverlayLayer::new(
            source.overlay_rows(),
        ));
    }
    #[cfg(feature = "game-ui")]
    if let Some(view) = view {
        let (source, layer) = crate::game_ui_window::split(source, view?);
        presenter.ui = Some(layer);
        return run_presented(&window, options, presenter, source, controls);
    }
    run_presented(&window, options, presenter, source, controls)
}

/// Audio (feature `audio`): the sound card instead of the null output; without one the run goes
/// on silent with a warning line.
#[cfg(feature = "project")]
#[cfg_attr(
    not(feature = "audio"),
    expect(unused_mut, reason = "the sound card is opened on the run")
)]
fn with_audio(mut run: crate::ProjectRun) -> crate::ProjectRun {
    #[cfg(feature = "audio")]
    if let Err(error) = run.open_audio_device() {
        run.pending.push(format!(
            "atlas run: warning: {error}; the run plays no sound"
        ));
    }
    run
}

/// Runs the loaded project `run` off screen and sends its frames through `channel` to the
/// Studio's view ([`run_view`](crate::run_view)): the scene drawn as in a window on a headless
/// device, read back and sent once per drawn frame, with the debug overlay laid over it while
/// the Studio asks for it (feature `debug-overlay`); the simulation ticks at the run rate, and
/// `controls` act as in a window run.
///
/// # Errors
/// No graphics adapter (`ATL-RHI-0001`), the error of a failed tick or render, or the messages
/// the graphics validation collected.
#[cfg(feature = "project")]
pub fn run_project_view(
    run: crate::ProjectRun,
    channel: Box<dyn crate::FrameChannel>,
    options: crate::ViewOptions,
    controls: Option<Controls<'_>>,
) -> Result<crate::ViewStats> {
    run.begin_work("runtime.set-up");
    let run = with_audio(run);
    let frames = crate::frames::GpuFrames::of(&run, std::sync::Arc::new(Gpu::headless()?))?;
    let source = crate::ProjectSource::new(run)?;
    let presenter = crate::ViewPresenter::new(frames, channel);
    let source = crate::ViewProject::new(source, &presenter);
    crate::run_view(source, presenter, options, controls)
}
