//! The renderer side of a frame, one path for the window (`window`), the Studio's view
//! (`run_project_view`) and the pictures of a headless run (`capture`): how a renderer takes the
//! look, the uploads, the lights and the skin palettes of a run, and [`GpuFrames`], which draws
//! its views off screen and reads the pixels back. The ids of a picture are those of the run's
//! table; a [`GpuObjects`] turns them into the renderer's, and takes the run's changes after a
//! live reload (RO-1).

use atlas_core::Result;
use atlas_render::{ContactShadow, Renderer, ViewRect};
use atlas_rhi::{Gpu, Texture};
use atlas_scene_render::{GpuObjects, Shading};

#[cfg(feature = "project")]
use crate::scene_follow::{Changes, NewLight};
use crate::seen::SeenItems;
use crate::Snapshot;

/// Sets the scene's `shading` (light, sky, fog, grade, sun shadow) and the project's `contact`
/// shadows on `renderer`, as the Studio viewport does.
pub(crate) fn look(
    renderer: &mut Renderer,
    shading: Option<&Shading>,
    contact: Option<ContactShadow>,
) {
    atlas_scene_render::apply(renderer, shading);
    renderer.set_contact_shadow(contact);
}

/// Sets what `renderer` keeps between frames to the picture `s`: the local lights when they
/// changed and the poses of the skinned meshes (an unchanged palette is not skinned again; a
/// mesh a reload removed has none).
pub(crate) fn prepare(renderer: &mut Renderer, objects: &GpuObjects, s: &Snapshot) -> Result<()> {
    if renderer.lights() != s.lights.as_slice() {
        atlas_scene_render::apply_lights(renderer, &s.lights);
    }
    for (mesh, palette) in &s.skins {
        if let Some(mesh) = objects.mesh(*mesh) {
            renderer.set_skin_palette(mesh, palette)?;
        }
    }
    Ok(())
}

/// What `renderer` has to tell since it was last asked (a pass the device refused, an
/// anti-aliasing it lacks), as lines of the run.
#[cfg(any(feature = "project", feature = "window"))]
pub(crate) fn warnings_of(renderer: &mut Renderer) -> impl Iterator<Item = String> {
    let warnings = renderer.take_warnings().into_iter();
    warnings.map(|warning| format!("atlas run: warning: {warning}"))
}

/// The run's changes up to the scene of the picture `s` taken and uploaded, and the shading of
/// another scene set and kept in `shading`; a failure is the warning line of the run.
#[cfg(feature = "project")]
pub(crate) fn follow(
    gpu: &Gpu,
    renderer: &mut Renderer,
    (objects, changes): (&mut GpuObjects, &Changes),
    (s, shading): (&Snapshot, &mut Option<Shading>),
) -> Option<String> {
    let (changes, light) = changes.take_for(s.scene)?;
    if let Some(NewLight(light)) = light {
        atlas_scene_render::apply(renderer, light.as_ref());
        *shading = light;
    }
    let done = objects.apply(gpu, renderer, &changes).err()?;
    Some(format!(
        "atlas run: warning: {done}; the reloaded file is not drawn whole"
    ))
}

/// [`draw_mapped`] of a renderer whose ids are the run's.
#[cfg(all(test, feature = "capture"))]
pub(crate) fn draw_scene(
    gpu: &Gpu,
    renderer: &mut Renderer,
    target: &Texture,
    (s, items): (&Snapshot, &[atlas_render::DrawItem]),
    shown: &[ViewRect],
) -> Result<()> {
    let objects = GpuObjects::default();
    let items = SeenItems::of(items, &s.stack.item_layers);
    draw_mapped(gpu, (renderer, &objects), target, (s, &items), shown)
}

/// Draws the scene of `s` (its items in `seen`, already the renderer's ids) into `target`:
/// first the cameras that draw into view textures, then the main picture and its stack, then
/// the views the interface shows, laid into their rectangles `shown`, where the interface drawn
/// after is transparent. The main cameras take the fit of the snapshot for the target's shape. A view neither a mesh nor the interface shows is not drawn.
pub(crate) fn draw_mapped(
    gpu: &Gpu,
    (renderer, objects): (&mut Renderer, &GpuObjects),
    target: &Texture,
    (s, seen): (&Snapshot, &SeenItems),
    shown: &[ViewRect],
) -> Result<()> {
    let (items, item_layers) = (seen.items(), seen.layers());
    let mut views = s.stack.view_textures();
    for view in &mut views {
        view.stack.item_layers = item_layers;
        view.texture = view.texture.and_then(|t| objects.texture(t));
    }
    views.retain(|v| v.texture.is_some() || shown.iter().any(|r| r.name == v.name));
    renderer.render_views(gpu, target, &views, &s.light, items, s.clear)?;
    let (main, over) = crate::bars::cameras(s, (target.width(), target.height()));
    let stack = atlas_render::CameraStack {
        item_layers,
        cameras: &over,
        ..s.stack.view()
    };
    renderer.render_stack(gpu, target, (&main, &stack), &s.light, items, s.clear)?;
    renderer.lay_views(gpu, target, shown)
}

/// The format of the frames read back: RGBA8, sRGB encoded, as the Studio draws it.
#[cfg(feature = "project")]
const VIEW_FORMAT: atlas_rhi::TextureFormat = atlas_rhi::TextureFormat::Rgba8UnormSrgb; // fixed: the pixel format of the view frames

/// Draws the pictures of a run off screen on a graphics device (no window, no surface) and reads
/// the pixels back.
#[cfg(feature = "project")]
pub(crate) struct GpuFrames {
    gpu: std::sync::Arc<Gpu>,
    /// The GPU errors of every device of these frames.
    errors: atlas_rhi::GpuErrors,
    renderer: Renderer,
    /// The renderer's ids of the run's objects.
    objects: GpuObjects,
    /// The run's changes after a reload.
    changes: Changes,
    target: Option<atlas_rhi::Texture>,
    /// The draw items of the last picture, a buffer kept across frames.
    items: SeenItems,
    /// Where the interface shows view textures in the next pictures.
    shown: Vec<ViewRect>,
    /// How the renderer is made again on a new device.
    look: Look,
    /// Makes a new device after a loss, and the loss state ([`GpuFrames::recovering`]); `None`:
    /// a lost device is an error (a capture).
    recovery: Option<(OpenGpu, crate::window_recovery::Guard)>,
}

/// Opens a graphics device (`Gpu::headless` for the Studio's view).
#[cfg(feature = "project")]
type OpenGpu = fn() -> Result<Gpu>;

/// What a renderer of a run is made with: the settings, shading and contact shadows.
#[cfg(feature = "project")]
#[derive(Clone)]
struct Look {
    settings: atlas_render::RenderSettings,
    shading: Option<Shading>,
    contact: Option<ContactShadow>,
    behind: crate::pipelines::Behind,
}

#[cfg(feature = "project")]
impl Look {
    /// A renderer made with this look on `gpu`, with `uploads` uploaded, and its ids.
    fn renderer(
        &self,
        gpu: &Gpu,
        uploads: &atlas_scene_render::Uploads,
    ) -> Result<(Renderer, GpuObjects)> {
        let mut renderer = Renderer::with_settings(gpu, VIEW_FORMAT, &self.settings)?;
        look(&mut renderer, self.shading.as_ref(), self.contact);
        self.behind.begin(&mut renderer, gpu, self.settings.pending);
        let mut objects = GpuObjects::default();
        objects.apply(gpu, &mut renderer, uploads)?;
        self.behind.open(&renderer, gpu);
        Ok((renderer, objects))
    }
}

#[cfg(feature = "project")]
impl GpuFrames {
    /// `run` drawn on `gpu`: the renderer made with the run's render settings and set to its
    /// shading and contact shadows, and its meshes, textures and materials uploaded.
    pub(crate) fn of(run: &crate::ProjectRun, gpu: std::sync::Arc<Gpu>) -> Result<Self> {
        let look = Look {
            settings: run.render_settings(),
            shading: run.shading().copied(),
            contact: run.contact_shadow(),
            behind: run.meshes.pipelines.presenter(),
        };
        let changes = run.meshes.follow();
        let (renderer, objects) = look.renderer(&gpu, &run.meshes.all())?;
        Ok(Self {
            errors: gpu.errors(),
            gpu,
            renderer,
            objects,
            changes,
            target: None,
            items: SeenItems::default(),
            shown: Vec::new(),
            look,
            recovery: None,
        })
    }

    /// These frames survive a lost device (L-rhi-08): the frame of the loss is skipped (no
    /// pixels), `reload` asks the run's source for its scene again, and a later frame makes a
    /// device with `open` and the renderer again, within the budget of `atlas_rhi::DeviceRecovery`.
    #[cfg(any(test, feature = "window"))]
    pub(crate) fn recovering(
        mut self,
        open: OpenGpu,
        reload: crate::window_recovery::Reload,
    ) -> Self {
        self.recovery = Some((open, crate::window_recovery::Guard::new(reload)));
        self
    }

    /// The GPU errors of these frames.
    #[cfg(feature = "capture")]
    pub(crate) fn errors(&self) -> &atlas_rhi::GpuErrors {
        &self.errors
    }

    /// What the renderer of a capture has to tell, as lines of the run.
    #[cfg(feature = "capture")]
    pub(crate) fn warnings(&mut self) -> impl Iterator<Item = String> {
        warnings_of(&mut self.renderer)
    }

    /// How many times the device was made again.
    #[cfg(test)]
    pub(crate) fn recoveries(&self) -> u64 {
        self.recovery.as_ref().map_or(0, |(_, g)| g.recoveries())
    }

    /// The device in use.
    #[cfg(all(test, feature = "window"))]
    pub(crate) fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    /// Loses the device on purpose (`Gpu::inject_loss`).
    #[cfg(test)]
    pub(crate) fn inject_loss(&self) -> Result<()> {
        self.gpu.inject_loss()
    }

    /// The renderer the frames are drawn with.
    #[cfg(all(test, feature = "window"))]
    pub(crate) fn renderer(&self) -> &Renderer {
        &self.renderer
    }

    /// The pixels of the picture `s` at `size` (see [`crate::FrameRenderer::render`]); no
    /// pixels for a frame skipped while a lost device is made again.
    ///
    /// # Errors
    /// A failure of the graphics layer; with [`GpuFrames::recovering`], a lost device only
    /// when it cannot be made again (`ATL-RHI-0010`).
    pub(crate) fn draw(&mut self, s: &Snapshot, size: (u32, u32)) -> Result<Vec<u8>> {
        let Some((open, guard)) = self.recovery.as_mut() else {
            return self.draw_on(s, size);
        };
        let now = std::time::Instant::now();
        if guard.waiting() {
            let Some(uploads) = guard.due(now) else {
                return Ok(Vec::new());
            };
            let made = open().and_then(|mut gpu| {
                gpu.send_errors_to(&self.errors);
                let renderer = self.look.renderer(&gpu, &uploads)?;
                Ok((gpu, renderer))
            });
            match made {
                Ok((gpu, (renderer, objects))) => {
                    self.gpu = std::sync::Arc::new(gpu);
                    self.renderer = renderer;
                    self.objects = objects;
                    self.target = None;
                    guard.recovered();
                }
                Err(error) => {
                    guard.failed(now, &error)?;
                    return Ok(Vec::new());
                }
            }
        }
        match self.draw_on(s, size) {
            Ok(pixels) => Ok(pixels),
            Err(error) => {
                let Some((_, guard)) = self.recovery.as_mut() else {
                    return Err(error);
                };
                match crate::window_recovery::Guard::loss_of(&self.gpu, &error) {
                    Some(reason) => {
                        self.look.behind.close();
                        guard.lost(now, reason)?;
                        Ok(Vec::new())
                    }
                    None => Err(error),
                }
            }
        }
    }

    /// [`GpuFrames::draw`] on the current device.
    fn draw_on(&mut self, s: &Snapshot, size: (u32, u32)) -> Result<Vec<u8>> {
        self.gpu.check_device()?;
        let pair = (&mut self.objects, &self.changes);
        let scene = (s, &mut self.look.shading);
        if let Some(line) = follow(&self.gpu, &mut self.renderer, pair, scene) {
            match &self.recovery {
                Some((_, guard)) => guard.reload().warn(line),
                None => return Err(atlas_core::AtlasError::Internal(line)),
            }
        }
        if let Some((_, guard)) = &self.recovery {
            warnings_of(&mut self.renderer).for_each(|line| guard.reload().warn(line));
        }
        prepare(&mut self.renderer, &self.objects, s)?;
        let target = match self.target.take() {
            Some(t) if (t.width(), t.height()) == size => t,
            _ => self.gpu.create_texture(
                "view frame",
                size.0,
                size.1,
                VIEW_FORMAT,
                atlas_rhi::TextureUsage::RENDER_TARGET | atlas_rhi::TextureUsage::COPY_SRC,
            )?,
        };
        let of = (&mut self.renderer, &self.objects);
        self.items.fill(&self.gpu, of, s, size);
        let renderer = (&mut self.renderer, &self.objects);
        let picture = (s, &self.items);
        draw_mapped(&self.gpu, renderer, &target, picture, &self.shown)?;
        let pixels = self.gpu.read_texture(&target);
        self.target = Some(target);
        pixels
    }
}

#[cfg(feature = "project")]
impl crate::FrameRenderer for GpuFrames {
    fn render(&mut self, view: &crate::View, size: (u32, u32)) -> Result<Vec<u8>> {
        let pixels = self.draw(&view.snapshot, size);
        #[cfg(feature = "window")]
        if let Some((_, guard)) = &self.recovery {
            guard.reload().say(&self.errors);
        }
        pixels
    }

    fn show_views(&mut self, shown: Vec<ViewRect>) {
        self.shown = shown;
    }

    fn take_errors(&self) -> Vec<String> {
        let taken = self.errors.take();
        taken.iter().map(atlas_rhi::GpuError::text).collect()
    }

    fn check(&self) -> Result<()> {
        self.errors.check()
    }
}
