//! The real window (feature `window`): opens it through `atlas-platform`, creates the graphics
//! when it exists, and runs a [`WindowLoop`] in it. With the feature `project`,
//! [`run_project_window`] shows a loaded project: its scene's meshes and textures uploaded once
//! (each texture with its own sampler; the decoded pixels are dropped after the upload) and
//! then what a live reload changed (RO-1), the simulation on the window's thread, fed the
//! window's input, drawn with its PBR materials and the light, sky, fog, grade and sun shadow
//! of the scene's `Environment` (the settings the Studio viewport uses) and the point and spot
//! lights of its `Light` entities (`Snapshot::lights`, set on the renderer with `apply_lights`
//! when they change). The renderer is made with the project's render settings (`render.aa.*`,
//! `render.scale`, `render.shadow.filter`; MSAA 4x and 3x3 PCF by default), resolved on the
//! window's device, and draws the sun's contact shadows of `render.shadow.contact.*` (on by
//! default). [`run_project_view`] draws the same scene with no window, on a headless device
//! (`GpuFrames`), and sends the read-back frames to the Studio's view. Both hold the mouse
//! pointer a script asks for ([`crate::pointer`]): the window itself, the view by telling the
//! Studio with each frame. Their source is [`WindowSource`] (`window_source.rs`).

use std::time::Instant;

use atlas_core::Result;
use std::sync::Arc;

use atlas_platform::{
    App, Flow, FrameContext, IconPicture, InputState, NextFrame, PlatformEvent, Window, WindowApp,
    WindowConfig, WindowIcon, HEADLESS_WINDOWS_VAR,
};
use atlas_render::{ContactShadow, MeshData, RenderSettings, Renderer};
use atlas_rhi::{Gpu, GpuError, GpuErrors, PresentMode, Surface, Texture};
use atlas_scene_render::{GpuObjects, MaterialUpload, Shading, TextureData};

use crate::frames::{look, prepare};
#[cfg(feature = "project")]
use crate::gpu_lines::RunLog;
use crate::pointer::{PointerGate, PointerShare};
use crate::window_recovery::{Guard, Reload, Uploads};
#[cfg(feature = "project")]
pub(crate) use crate::window_source::{desktop_source, WindowSource};
use crate::{Controls, LoopOptions, LoopStats, Presenter, Snapshot, View, ViewSource, WindowLoop};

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
    /// The materials, uploaded after the textures in this order: `DrawItem::material` is an
    /// index here.
    pub materials: Vec<MaterialUpload>,
}

/// Makes the device and the surface of the window, at the start and after a loss.
pub(crate) type Opener = Box<dyn Fn() -> Result<(Gpu, Surface)>>;

struct Graphics {
    gpu: Gpu,
    output: Output,
    renderer: Renderer,
    /// Where the picture of a window with bars is drawn.
    bars: crate::bars::Bars,
}

/// Where the frames go: the window's surface, or (in tests of the window path) a texture read
/// back afterwards.
enum Output {
    Window(Surface),
    #[cfg(all(test, feature = "game-ui"))]
    Texture(atlas_rhi::TextureFormat, Option<atlas_rhi::Texture>),
}

/// Draws views on the surface of the window.
pub struct GpuPresenter {
    /// What the renderer uploads first, by the ids of the pictures (dropped after the upload
    /// unless the presenter keeps it).
    uploads: Uploads,
    /// The renderer's ids of the uploads.
    objects: GpuObjects,
    /// A project run's changes after a reload.
    #[cfg(feature = "project")]
    changes: crate::scene_draw::Changes,
    shading: Option<Shading>,
    /// The sun's contact shadows of the project (`render.shadow.contact.*`).
    contact: Option<ContactShadow>,
    /// What the renderer is made with on the window's device.
    render: RenderSettings,
    graphics: Option<Graphics>,
    /// The GPU errors of every device of the run.
    errors: GpuErrors,
    /// The draw items of the last picture, a buffer kept across frames.
    items: Vec<atlas_render::DrawItem>,
    /// The game interface drawn over the scene (a run whose scene has `UiScreen` entities).
    #[cfg(feature = "game-ui")]
    ui: Option<crate::game_ui_window::UiLayer>,
    /// The debug overlay drawn over the scene while it is shown.
    #[cfg(feature = "debug-overlay")]
    overlay: Option<crate::overlay_window::OverlayLayer>,
    /// The window, shown after the first presented picture (L-runtime-58).
    reveal: Reveal<Window>,
    /// Makes the graphics again after a loss.
    opener: Option<Opener>,
    /// What happens when the device or the surface is lost (L-rhi-08).
    guard: Guard,
    /// The presenter keeps its uploads for a device made again (a run with no source to hand
    /// them, [`run_window`]); a project run gets them from its source instead.
    keep: bool,
}

/// What can be shown: the window of a run, or a test's stand-in.
pub(crate) trait Show {
    /// Shows it.
    fn show(&self);
}

impl Show for Window {
    fn show(&self) {
        self.set_visible(true);
    }
}

/// A window that opened hidden and waits for its first presented picture to be shown, so no
/// empty window is seen while the device and the renderer start (L-runtime-58).
pub(crate) struct Reveal<W>(Option<W>);

impl<W: Show> Reveal<W> {
    /// Waits to show `window`.
    pub(crate) fn waiting(window: W) -> Self {
        Self(Some(window))
    }

    /// After a frame: shows the window once, when the frame `presented` a picture.
    pub(crate) fn after(&mut self, presented: bool) {
        if presented {
            if let Some(window) = self.0.take() {
                window.show();
            }
        }
    }
}

impl GpuPresenter {
    pub(crate) fn new(
        meshes: Vec<MeshData>,
        (textures, materials): (Vec<TextureData>, Vec<MaterialUpload>),
        shading: Option<Shading>,
    ) -> Self {
        Self {
            uploads: Uploads::in_order(meshes, textures, materials),
            objects: GpuObjects::default(),
            #[cfg(feature = "project")]
            changes: crate::scene_draw::Changes::default(),
            shading,
            contact: None,
            render: RenderSettings::default(),
            graphics: None,
            errors: GpuErrors::default(),
            items: Vec::new(),
            #[cfg(feature = "game-ui")]
            ui: None,
            #[cfg(feature = "debug-overlay")]
            overlay: None,
            reveal: Reveal(None),
            opener: None,
            guard: Guard::default(),
            keep: false,
        }
    }

    /// Uploads the meshes, textures and materials (each texture with its own sampler), then
    /// drops the lists: the GPU holds the pixels (L-scene-render-06). A presenter that keeps
    /// its uploads keeps them.
    pub(crate) fn upload(&mut self, gpu: &Gpu, renderer: &mut Renderer) -> Result<()> {
        self.objects = GpuObjects::default();
        let uploads = if self.keep {
            self.uploads.clone()
        } else {
            std::mem::take(&mut self.uploads)
        };
        self.objects.apply(gpu, renderer, &uploads)
    }

    fn init(&mut self, window: &Window) -> Result<()> {
        self.reveal = Reveal::waiting(window.clone());
        let window = window.clone();
        self.start(Box::new(move || {
            Gpu::for_window(window.clone(), window.size(), PresentMode::Vsync)
        }))
    }

    /// Makes the graphics with `opener`, now and after every loss.
    ///
    /// # Errors
    /// No adapter, a device below the baseline, or a surface, shader or pipeline it refuses.
    pub(crate) fn start(&mut self, opener: Opener) -> Result<()> {
        let made = opener();
        self.opener = Some(opener);
        self.open(made, None)
    }

    /// Makes the renderer for the device and the surface `opened` and uploads `uploads` (a
    /// device made again) or the presenter's own lists (the first one).
    fn open(&mut self, opened: Result<(Gpu, Surface)>, uploads: Option<&Uploads>) -> Result<()> {
        let (gpu, surface) = opened?;
        let format = surface.format();
        self.set_up(gpu, format, Output::Window(surface), uploads)
    }

    /// The renderer, the uploads (`uploads` for a device made again, else the presenter's own)
    /// and the presenters of the layers on `gpu` for frames of
    /// `format`, drawn into `output`.
    fn set_up(
        &mut self,
        mut gpu: Gpu,
        format: atlas_rhi::TextureFormat,
        output: Output,
        uploads: Option<&Uploads>,
    ) -> Result<()> {
        gpu.send_errors_to(&self.errors);
        let mut renderer = Renderer::with_settings(&gpu, format, &self.render)?;
        look(&mut renderer, self.shading.as_ref(), self.contact);
        if let Some(u) = uploads {
            self.uploads = u.clone();
        }
        self.upload(&gpu, &mut renderer)?;
        #[cfg(feature = "game-ui")]
        if let Some(ui) = self.ui.as_mut() {
            ui.init(&gpu, format)?;
        }
        #[cfg(feature = "debug-overlay")]
        if let Some(overlay) = self.overlay.as_mut() {
            overlay.init(&gpu, format)?;
        }
        self.graphics = Some(Graphics {
            gpu,
            output,
            renderer,
            bars: crate::bars::Bars::default(),
        });
        Ok(())
    }

    /// Makes the device, the surface and the renderer again when a try is due; the run ends
    /// only when the budget of tries is spent (`ATL-RHI-0010`).
    fn recover(&mut self) -> Result<()> {
        let now = Instant::now();
        if self.keep && self.guard.waiting() {
            // No source hands the uploads: the presenter's own lists are them.
            let _ = self.guard.reload().serve(|| self.uploads.clone());
        }
        let Some(uploads) = self.guard.due(now) else {
            return Ok(());
        };
        // The old graphics are gone since the loss: a window holds one surface at a time.
        let Some(opened) = self.opener.as_ref().map(|open| open()) else {
            return Ok(());
        };
        match self.open(opened, Some(&uploads)) {
            Ok(()) => {
                self.guard.recovered();
                Ok(())
            }
            Err(error) => self.guard.failed(now, &error),
        }
    }

    /// The exchange with the run's source after a loss.
    pub(crate) fn reload(&self) -> Reload {
        self.guard.reload().clone()
    }

    /// The window path drawing into a texture of `format` on `gpu` instead of a window (tests
    /// of the window path read it back with [`GpuPresenter::last_frame`]).
    #[cfg(all(test, feature = "game-ui"))]
    pub(crate) fn offscreen(&mut self, gpu: Gpu, format: atlas_rhi::TextureFormat) -> Result<()> {
        self.set_up(gpu, format, Output::Texture(format, None), None)
    }

    /// The pixels of the last frame drawn [`GpuPresenter::offscreen`].
    #[cfg(all(test, feature = "game-ui"))]
    pub(crate) fn last_frame(&self) -> Option<Vec<u8>> {
        let g = self.graphics.as_ref()?;
        let Output::Texture(_, Some(texture)) = &g.output else {
            return None;
        };
        g.gpu.read_texture(texture).ok()
    }

    /// The device in use; `None` while a lost one is made again.
    #[cfg(all(test, feature = "project"))]
    pub(crate) fn gpu(&self) -> Option<&Gpu> {
        self.graphics.as_ref().map(|g| &g.gpu)
    }

    /// How many times the device was made again.
    #[cfg(all(test, feature = "project"))]
    pub(crate) fn recoveries(&self) -> u64 {
        self.guard.recoveries()
    }

    /// The bytes of decoded pixels the presenter still holds.
    #[cfg(test)]
    pub(crate) fn texture_bytes(&self) -> usize {
        let textures = &self.uploads.textures;
        textures.iter().map(|(_, t)| t.rgba.len()).sum()
    }

    /// The messages the graphics layer collected, each once with its count, which a clean run
    /// leaves empty.
    #[must_use]
    pub fn take_gpu_errors(&self) -> Vec<String> {
        self.errors.take().iter().map(GpuError::text).collect()
    }
}

impl Presenter for GpuPresenter {
    fn present(&mut self, view: &View, size: (u32, u32)) -> Result<bool> {
        let drawn = self.draw(view, size);
        self.guard.reload().say(&self.errors);
        let drawn = drawn?;
        self.reveal.after(drawn);
        Ok(drawn)
    }
}

impl GpuPresenter {
    /// Draws `view` on the window's surface; whether a picture was presented. A lost device or
    /// surface skips the frame and the graphics are made again on a later one (L-rhi-08).
    fn draw(&mut self, view: &View, size: (u32, u32)) -> Result<bool> {
        if self.guard.waiting() {
            self.recover()?;
        }
        match self.draw_on(view, size) {
            Ok(drawn) => Ok(drawn),
            Err(error) => {
                let Some(g) = self.graphics.as_ref() else {
                    return Err(error);
                };
                let Some(reason) = Guard::loss_of(&g.gpu, &error) else {
                    return Err(error);
                };
                self.graphics = None;
                self.guard.lost(Instant::now(), reason)?;
                Ok(false)
            }
        }
    }

    /// [`GpuPresenter::draw`] on the current graphics.
    fn draw_on(&mut self, view: &View, size: (u32, u32)) -> Result<bool> {
        let Some(g) = self.graphics.as_mut() else {
            return Ok(false);
        };
        g.gpu.check_device()?;
        #[cfg(feature = "project")]
        if let Some(line) =
            crate::frames::follow(&g.gpu, &mut g.renderer, (&mut self.objects, &self.changes))
        {
            self.guard.reload().warn(line);
        }
        crate::frames::warnings_of(&mut g.renderer).for_each(|line| self.guard.reload().warn(line));
        let s = &view.snapshot;
        prepare(&mut g.renderer, &self.objects, s)?;
        let picture = s.fit.picture(size);
        let layers = Layers {
            below: Below {
                items: &mut self.items,
                objects: &self.objects,
                #[cfg(feature = "game-ui")]
                ui: self.ui.as_mut(),
            },
            #[cfg(feature = "debug-overlay")]
            overlay: self.overlay.as_mut(),
        };
        match &mut g.output {
            Output::Window(surface) => {
                if surface.size() != size {
                    surface.resize(size.0, size.1);
                }
                let Some(frame) = surface.acquire(&g.gpu)? else {
                    return Ok(false);
                };
                let out = (picture, frame.texture());
                layers.draw_in(&mut g.bars, &g.gpu, &mut g.renderer, s, out)?;
                g.gpu.present(frame);
            }
            #[cfg(all(test, feature = "game-ui"))]
            Output::Texture(format, slot) => {
                if slot
                    .as_ref()
                    .is_none_or(|t| (t.width(), t.height()) != size)
                {
                    use atlas_rhi::TextureUsage as Use;
                    let usage = Use::RENDER_TARGET | Use::COPY_SRC;
                    *slot = Some(
                        g.gpu
                            .create_texture("frame", size.0, size.1, *format, usage)?,
                    );
                }
                if let Some(texture) = slot.as_ref() {
                    let out = (picture, texture);
                    layers.draw_in(&mut g.bars, &g.gpu, &mut g.renderer, s, out)?;
                }
            }
        }
        Ok(true)
    }
}

/// The mouse pointer of a window run: the share its scripts ask through, the gate that decides,
/// the window once it exists, and whether the window holds it.
struct Seat {
    share: Arc<PointerShare>,
    gate: PointerGate,
    window: Option<Window>,
    /// What the gate decided last, and whether the window holds it.
    holding: bool,
    caught: bool,
}

impl Seat {
    /// Holds or lets go of the pointer as the gate decides for this frame (`end`: the run ends).
    fn frame(&mut self, events: &[PlatformEvent], paused: bool, end: bool) {
        let hold = if end {
            self.gate.end(&self.share);
            false
        } else {
            self.gate.frame(events, paused, &self.share)
        };
        if hold != self.holding {
            self.caught = self.window.as_ref().is_some_and(|w| w.hold_pointer(hold));
            self.holding = hold;
        }
        // A system that cannot hold it leaves it free: the scripts are told so.
        self.share.give(self.share.grants(), self.caught);
    }
}

/// What a window frame draws besides the scene, borrowed from the presenter.
struct Layers<'a> {
    below: Below<'a>,
    #[cfg(feature = "debug-overlay")]
    overlay: Option<&'a mut crate::overlay_window::OverlayLayer>,
}

impl Layers<'_> {
    /// Draws the frame of `s` into the part `picture` of `dest`, between black bars when it does
    /// not fill it.
    fn draw_in(
        self,
        bars: &mut crate::bars::Bars,
        gpu: &Gpu,
        renderer: &mut Renderer,
        s: &Snapshot,
        (picture, dest): (atlas_camera::Picture, &Texture),
    ) -> Result<()> {
        bars.draw(gpu, renderer, picture, dest, |r, t| self.draw(gpu, r, s, t))
    }

    /// Draws the frame of `s` into `dest` in the order the Studio's view lays it: the scene,
    /// the game interface over it, the debug overlay over both while it is shown.
    fn draw(self, gpu: &Gpu, renderer: &mut Renderer, s: &Snapshot, dest: &Texture) -> Result<()> {
        let below = self.below;
        #[cfg(feature = "debug-overlay")]
        if let Some(overlay) = self.overlay {
            if let Some(rows) = overlay.rows() {
                return overlay.draw(gpu, dest, &rows, |t| below.draw(gpu, renderer, s, t));
            }
        }
        below.draw(gpu, renderer, s, dest)
    }
}

/// The frame under the debug overlay: the scene, with the game interface over it when the run
/// has one.
struct Below<'a> {
    /// The draw items of the last picture, a buffer kept across frames.
    items: &'a mut Vec<atlas_render::DrawItem>,
    objects: &'a GpuObjects,
    #[cfg(feature = "game-ui")]
    ui: Option<&'a mut crate::game_ui_window::UiLayer>,
}

impl Below<'_> {
    fn draw(self, gpu: &Gpu, renderer: &mut Renderer, s: &Snapshot, dest: &Texture) -> Result<()> {
        #[cfg(feature = "game-ui")]
        if let Some(ui) = self.ui {
            return ui.draw(gpu, (renderer, self.objects), s, dest);
        }
        s.fill_draw_items(self.items);
        self.objects.map(self.items);
        crate::frames::draw_mapped(gpu, (renderer, self.objects), dest, (s, self.items), &[])
    }
}

/// How the source of a window run hands its uploads to a presenter that lost its device, and
/// takes its warning lines (L-rhi-08).
type Feed<S> = fn(&mut S, &Reload);

/// Borrows the loop so its statistics survive the run, the control lines of a run started
/// with `--control`, the source's side of a device made again, and the pointer the scripts
/// hold.
struct Host<'a, 'c, S: ViewSource>(
    &'a mut WindowLoop<S, GpuPresenter>,
    Option<Controls<'c>>,
    (Feed<S>, Reload),
    Option<Seat>,
);

impl<S: ViewSource> App for Host<'_, '_, S> {
    fn frame(&mut self, ctx: &FrameContext<'_>, input: &InputState) -> Flow {
        let (feed, reload) = &self.2;
        feed(self.0.source_mut(), reload);
        let paused = self.0.paused();
        let flow = match self.1.as_mut() {
            Some(controls) => self.0.frame_controlled(ctx, input, controls),
            None => self.0.frame(ctx, input),
        };
        if let Some(seat) = self.3.as_mut() {
            seat.frame(ctx.events, paused, flow == Flow::Exit);
        }
        flow
    }
}

impl<S: ViewSource> WindowApp for Host<'_, '_, S> {
    fn window_ready(&mut self, window: &Window) {
        if let Err(error) = self.0.presenter_mut().init(window) {
            self.0.fail(error);
        }
        if let Some(seat) = self.3.as_mut() {
            seat.window = Some(window.clone());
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
    let mut presenter = GpuPresenter::new(run.meshes, (run.textures, run.materials), shading);
    // No source to hand the uploads again: the presenter keeps them.
    presenter.keep = true;
    let errors = presenter.errors.clone();
    let stats = run_presented(
        &run.window,
        run.options,
        presenter,
        (source, |_, _| {}),
        (None, None),
    )?;
    errors.check()?;
    Ok(stats)
}

/// The window of a game: `window` as given, with the engine's app icon when it has no icon of
/// its own, opened hidden and shown by the presenter after its first picture (L-runtime-58).
pub(crate) fn game_window(window: &WindowConfig) -> WindowConfig {
    let mut window = window.clone();
    window.shown_by_app = true;
    if window.icon.is_none() {
        window.icon = app_icon();
    }
    window
}

/// The engine's app icon (`atlas_image::brand::app_icon`) at the window's two sizes; `None`, the
/// system's icon, only if it cannot be drawn.
fn app_icon() -> Option<WindowIcon> {
    let picture = |side| {
        let image = atlas_image::brand::app_icon(side).ok()?;
        IconPicture::new(side, image.rgba().to_vec()).ok()
    };
    Some(WindowIcon {
        small: picture(WindowIcon::SMALL)?,
        large: picture(WindowIcon::LARGE)?,
    })
}

/// Runs `source` and `presenter` in a window (see [`run_window`]), obeying the control lines
/// when given and holding the pointer the scripts sharing the [`PointerShare`] ask for. The GPU
/// errors the run survived are the caller's to check.
fn run_presented<S: ViewSource>(
    window: &WindowConfig,
    options: LoopOptions,
    presenter: GpuPresenter,
    (source, feed): (S, Feed<S>),
    (controls, pointer): (Option<Controls<'_>>, Option<Arc<PointerShare>>),
) -> Result<LoopStats> {
    let window = game_window(window);
    // The window an automated run gets is hidden, and a hidden one never takes the pointer.
    let shown = window
        .clone()
        .automated(std::env::var_os(HEADLESS_WINDOWS_VAR).as_deref())
        .visible;
    let seat = pointer.map(|share| Seat {
        share,
        gate: PointerGate::new(true, shown),
        window: None,
        holding: false,
        caught: false,
    });
    let reload = presenter.reload();
    let mut window_loop = WindowLoop::new(source, presenter, options);
    let host = Host(&mut window_loop, controls, (feed, reload), seat);
    atlas_platform::run_window(&window, host)?;
    if let Some(error) = window_loop.take_failure() {
        return Err(error);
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
/// As [`run_window`]; an exported game a person plays keeps the GPU errors it survived in its
/// log.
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
    let run = with_audio(run).loading_in_background();
    let pointer = Some(run.pointer());
    let (log, a_persons) = (RunLog::of(&run), run.a_persons);
    let (source, presenter) = project_window(run, desktop_source)?;
    let (reload, errors) = (presenter.reload(), presenter.errors.clone());
    let feed: Feed<WindowSource> = WindowSource::serve;
    let ended = run_presented(
        &window,
        options,
        presenter,
        (source, feed),
        (controls, pointer),
    );
    log.ended(ended, (&reload, &errors), a_persons)
}

/// The source and the presenter of the loaded project `run` in a window, its source made by
/// `source_of` ([`desktop_source`] for a real window).
#[cfg(feature = "project")]
pub(crate) fn project_window(
    run: crate::ProjectRun,
    source_of: impl FnOnce(crate::ProjectRun) -> Result<crate::ProjectSource>,
) -> Result<(WindowSource, GpuPresenter)> {
    let uploads = run.meshes.all();
    let changes = run.meshes.follow();
    let shading = run.shading().copied();
    let contact = run.contact_shadow();
    let render = run.render_settings();
    #[cfg(feature = "game-ui")]
    let view = run.ui_view();
    let source = source_of(run)?;
    let mut presenter = GpuPresenter::new(Vec::new(), (Vec::new(), Vec::new()), shading);
    (presenter.uploads, presenter.changes) = (uploads, changes);
    presenter.render = render;
    presenter.contact = contact;
    #[cfg(feature = "debug-overlay")]
    {
        presenter.overlay = Some(crate::overlay_window::OverlayLayer::new(
            source.overlay_rows(),
        ));
    }
    #[cfg(feature = "game-ui")]
    if let Some(view) = view {
        let (source, layer) = crate::game_ui_window::split(source, view?);
        presenter.ui = Some(layer);
        return Ok((WindowSource::Ui(source), presenter));
    }
    Ok((WindowSource::Plain(source), presenter))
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
/// device, read back and sent once per drawn frame, with the game interface of a scene with
/// `UiScreen` entities laid over it as the window lays it (feature `game-ui`; its clicks and
/// moves come from the view's input) and the debug overlay over both while the Studio asks for
/// it (feature `debug-overlay`; its copy goes to the system clipboard, as in a window); the
/// simulation ticks at the run rate, and `controls` act as in a window run.
///
/// # Errors
/// No graphics adapter (`ATL-RHI-0001`), an interface font that does not load, the error of a
/// failed tick or render, or the messages the graphics validation collected.
#[cfg(feature = "project")]
pub fn run_project_view(
    run: crate::ProjectRun,
    channel: Box<dyn crate::FrameChannel>,
    options: crate::ViewOptions,
    controls: Option<Controls<'_>>,
) -> Result<crate::ViewStats> {
    run.begin_work("runtime.set-up");
    let run = with_audio(run).loading_in_background();
    let gpu = std::sync::Arc::new(Gpu::headless()?);
    project_view(run, gpu, desktop_source, channel, (options, controls))
}

/// [`run_project_view`] of a set-up `run` on `gpu`, its source made by `source_of`.
///
/// # Errors
/// As [`run_project_view`].
#[cfg(feature = "project")]
pub(crate) fn project_view(
    run: crate::ProjectRun,
    gpu: std::sync::Arc<Gpu>,
    source_of: impl FnOnce(crate::ProjectRun) -> Result<crate::ProjectSource>,
    channel: Box<dyn crate::FrameChannel>,
    driven: (crate::ViewOptions, Option<Controls<'_>>),
) -> Result<crate::ViewStats> {
    let (log, errors, reload) = (RunLog::of(&run), gpu.errors(), Reload::default());
    let ended = view_until_end(run, (gpu, reload.clone()), source_of, channel, driven);
    log.end(&reload, &errors);
    ended
}

/// [`project_view`] until the run ends, its presenter's lines handed through `reload`.
#[cfg(feature = "project")]
fn view_until_end(
    run: crate::ProjectRun,
    (gpu, reload): (std::sync::Arc<Gpu>, Reload),
    source_of: impl FnOnce(crate::ProjectRun) -> Result<crate::ProjectSource>,
    channel: Box<dyn crate::FrameChannel>,
    (options, controls): (crate::ViewOptions, Option<Controls<'_>>),
) -> Result<crate::ViewStats> {
    // A lost device is made again and the scene uploaded from the run (L-rhi-08).
    let frames = crate::frames::GpuFrames::of(&run, gpu)?.recovering(Gpu::headless, reload.clone());
    #[cfg(feature = "game-ui")]
    let ui = run.ui_view();
    let pointer = run.pointer();
    let source = source_of(run)?;
    // The same interface exchange as a window run (`game_ui_window::split`), laid by the same
    // rule over the read-back frame instead of by the window's presenter.
    #[cfg(feature = "game-ui")]
    if let Some(view) = ui {
        let (side, paint) = crate::game_ui_share::split(view?);
        let presenter =
            crate::ViewPresenter::new(crate::view_run::UiFrames::new(frames, paint), channel)
                .with_pointer(pointer);
        let source = crate::ViewProject::new(source, &presenter)
            .with_ui(side)
            .with_reload(reload);
        return crate::run_view(source, presenter, options, controls);
    }
    let presenter = crate::ViewPresenter::new(frames, channel).with_pointer(pointer);
    let source = crate::ViewProject::new(source, &presenter).with_reload(reload);
    crate::run_view(source, presenter, options, controls)
}
