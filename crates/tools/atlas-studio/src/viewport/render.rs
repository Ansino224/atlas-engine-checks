//! The 3D pass of the viewport: the draw items rendered by `atlas-render` into a texture of the
//! view's size, only when the view model's generation or the size moved. The texture is sRGB,
//! so its bytes are what the software surface holds: the window composites it as it is, and the
//! screenshot path reads it back and copies it into the picture. Each texture draws with its
//! own sampler, from a mip chain (a texture over the device limit from the first level that
//! fits). A mesh or texture the renderer refuses (picture data of the wrong length, a mesh
//! that is not valid) is drawn as a marker and reported once as a problem ([`ViewportRenderer::take_problems`]); it never fails the pass.
//! A model part with a material draws with the standard PBR model (its textures uploaded first),
//! and the sun of the scene's look casts its shadow. The scene's point and spot lights are drawn
//! with it; more than the renderer's list holds is
//! reported as a problem of the frame (`ATL-RENDER-0013`). The camera's view options choose the
//! light ([`pass_light`]: lit or unlit) and whether the grid and the origin axes are drawn.
//! The items get their ids from `atlas-scene-render`'s [`DrawTable`], the table a run uses, and
//! [`GpuObjects`] uploads and frees them (RO-2): a scene holds the same GPU objects here and in a
//! run, and what the view no longer draws (a removed entity, another scene, a version a live
//! reload replaced) is freed at the end of the pass that stops drawing it (RO-1). A texture whose
//! decoded pixels the window released stays while the library holds it: the GPU has its only copy.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{AtlasError, Result};
use atlas_math::{Mat4, Transform, Vec3};
use atlas_render::{ContactShadow, DrawItem, Light, Outline, Renderer};
use atlas_rhi::{Gpu, Texture, TextureFormat, TextureUsage};
use atlas_scene_render::{DrawTable, GpuObjects, Ids, Part, Shading, Uploads};

use super::bridge::{Shape, ViewItem, MARKER_COLOR, MARKER_SIZE};
use super::camera::ShadingMode;
use super::gizmo::solids;
use super::grouping::entered_box;
use super::icons::selected_shapes;
use super::meshes::MeshLibrary;
use super::overlay::{drop_lines, grid_for, ground_lines, marks};
use super::state::{needs_draw, Drawn, ViewState};

/// The colour format of the viewport texture (sRGB, like the software surface).
pub const FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb; // fixed: the surface holds sRGB bytes
/// Samples per pixel of the 3D pass.
pub(crate) const SAMPLES: u32 = 4; // fixed: smooth edges at editor sizes
/// The clear colour, linear; the sky of the scene's look covers it.
pub(crate) const CLEAR: [f64; 4] = [0.014, 0.015, 0.018, 1.0]; // fixed: a dark neutral behind the scene
/// The length of the origin axes, metres.
const AXES: f64 = 1.0; // fixed: one metre
/// How much of its size a picture may be stretched by while a divider is dragged; past it the
/// view is drawn again.
const STRETCH: f64 = 0.25; // fixed: the shapes still read as themselves
/// The side of the target of the warm pass ([`ViewportRenderer::warm`]).
pub(crate) const WARM_SIDE: u32 = 64; // fixed: small; the view's own pass makes a target of its size

/// The items a pass could not upload: the entity and the coded error of each.
pub type Problems = Vec<(String, AtlasError)>;

/// The kind of an object of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Mesh,
    Texture,
    Material,
}

/// The renderer of one viewport.
pub struct ViewportRenderer {
    renderer: Renderer,
    target: Option<Texture>,
    /// The ids of the scene's meshes, textures and materials, as a run gives them (RO-2).
    table: DrawTable,
    /// The renderer's id of each id of the table; none for one the device refused.
    objects: GpuObjects,
    /// The ids of the table the renderer was given.
    held: Ids,
    /// The error of each object the device refused, until an item that uses it reports it.
    refused: BTreeMap<(Kind, usize), AtlasError>,
    problems: Problems,
    drawn: Option<Drawn>,
    passes: u64,
    lines: bool,
    /// Textures uploaded since the last [`ViewportRenderer::take_uploaded`].
    uploaded: Vec<String>,
    /// The library's count of removals when the table was last checked against it.
    removals: u64,
    /// The textures uploaded for what is not drawn yet ([`ViewState::ahead`]).
    ahead: BTreeSet<String>,
    /// The thread that drew the warm pass, once one was drawn.
    warmed: Option<std::thread::ThreadId>,
}

impl std::fmt::Debug for ViewportRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ViewportRenderer")
            .field("drawn", &self.drawn)
            .field("passes", &self.passes)
            .finish_non_exhaustive()
    }
}

impl ViewportRenderer {
    /// A renderer on this device.
    ///
    /// # Errors
    /// The graphics layer refuses the pipelines.
    pub fn new(gpu: &Gpu) -> Result<Self> {
        Ok(Self {
            renderer: Renderer::with_samples(gpu, FORMAT, SAMPLES)?,
            target: None,
            table: DrawTable::default(),
            objects: GpuObjects::default(),
            held: Ids::default(),
            refused: BTreeMap::new(),
            problems: Vec::new(),
            drawn: None,
            passes: 0,
            lines: true,
            uploaded: Vec::new(),
            removals: 0,
            ahead: BTreeSet::new(),
            warmed: None,
        })
    }

    /// Draws `view` (an empty one) once into a small target and forgets the pass: what the device
    /// does the first time it draws (its shaders, the targets of the scene) is done here, on the
    /// thread that calls, so the first pass of the viewport no longer pays it (L-studio-123). It
    /// counts as no pass, leaves no picture and reports nothing.
    ///
    /// # Errors
    /// The graphics layer refuses the target or the pass.
    pub fn warm(&mut self, gpu: &Gpu, view: &ViewState) -> Result<()> {
        let passes = self.passes;
        let drawn = self.draw(gpu, view, (WARM_SIDE, WARM_SIDE));
        (self.target, self.drawn, self.passes) = (None, None, passes);
        self.problems.clear();
        self.uploaded.clear();
        drawn?;
        self.warmed = Some(std::thread::current().id());
        Ok(())
    }

    /// The thread that drew the warm pass ([`ViewportRenderer::warm`]), once one was drawn.
    #[must_use]
    pub fn warmed_on(&self) -> Option<std::thread::ThreadId> {
        self.warmed
    }

    /// Draws only the solid pass (the models), with no grid, outline, axes or gizmo: the
    /// lines and thin triangles rasterise differently on each driver, so a reference compared
    /// across drivers leaves them out (they are checked as data in `overlay` and `gizmo`).
    #[must_use]
    pub fn solid_only(mut self) -> Self {
        self.lines = false;
        self
    }

    /// The texture of the last pass.
    #[must_use]
    pub fn texture(&self) -> Option<&Texture> {
        self.target.as_ref()
    }

    /// 3D passes drawn so far.
    #[must_use]
    pub fn passes(&self) -> u64 {
        self.passes
    }

    /// The items that could not be uploaded since the last call, by entity, with the error;
    /// each is drawn as a marker. A failed mesh or texture is reported once.
    pub fn take_problems(&mut self) -> Problems {
        std::mem::take(&mut self.problems)
    }

    /// The names of the textures uploaded since the last call: the window releases their
    /// decoded pixels ([`ViewState::release_pixels`]).
    pub fn take_uploaded(&mut self) -> Vec<String> {
        std::mem::take(&mut self.uploaded)
    }

    /// The renderer (GPU timings, statistics).
    pub fn renderer_mut(&mut self) -> &mut Renderer {
        &mut self.renderer
    }

    /// Gives the renderer what the table holds now that it does not, and frees what the table
    /// no longer holds. Each object is uploaded on its own, so the error of each one the device
    /// refuses is kept for the first item that uses it.
    fn upload(&mut self, gpu: &Gpu, library: &MeshLibrary) {
        let changes = self.table.changes(&self.held, library);
        self.held = self.table.ids();
        let Uploads {
            meshes,
            textures,
            materials,
            gone,
            mut mips,
        } = changes;
        let freed = Uploads {
            gone,
            ..Uploads::default()
        };
        if let Err(error) = self.objects.apply(gpu, &mut self.renderer, &freed) {
            self.problems.push((String::new(), error));
        }
        for (id, mesh) in meshes {
            let one = Uploads {
                meshes: vec![(id, mesh)],
                ..Uploads::default()
            };
            self.apply_one(gpu, (Kind::Mesh, id), &one);
        }
        for (id, texture) in textures {
            let one = Uploads {
                textures: vec![(id, texture)],
                mips: mips.remove(&id).into_iter().map(|m| (id, m)).collect(),
                ..Uploads::default()
            };
            if self.apply_one(gpu, (Kind::Texture, id), &one) {
                self.uploaded
                    .extend(self.table.texture(id).map(str::to_owned));
            }
        }
        for (id, material) in materials {
            let one = Uploads {
                materials: vec![(id, material)],
                ..Uploads::default()
            };
            self.apply_one(gpu, (Kind::Material, id), &one);
        }
        let held = &self.held;
        self.refused.retain(|(kind, id), _| match kind {
            Kind::Mesh => held.meshes.contains(id),
            Kind::Texture => held.textures.contains(id),
            Kind::Material => held.materials.contains(id),
        });
    }

    /// Uploads one object; `false` (its error kept under `key`) when the device refused it.
    fn apply_one(&mut self, gpu: &Gpu, key: (Kind, usize), one: &Uploads) -> bool {
        match self.objects.apply(gpu, &mut self.renderer, one) {
            Ok(()) => true,
            Err(error) => {
                self.refused.insert(key, error);
                false
            }
        }
    }

    /// The renderer's id of object `key`, or the error of a refused one (the first time only).
    fn gpu_id(&mut self, key: (Kind, usize)) -> std::result::Result<usize, Option<AtlasError>> {
        let id = match key.0 {
            Kind::Mesh => self.objects.mesh(key.1),
            Kind::Texture => self.objects.texture(key.1),
            Kind::Material => self.objects.material(key.1),
        };
        id.ok_or_else(|| self.refused.remove(&key))
    }

    /// The draw item of a part, with the renderer's ids; a part with a refused mesh, texture or
    /// material (or a texture of its material) is a failure, with its error the first time.
    fn draw_item(
        &mut self,
        library: &MeshLibrary,
        part: &Part,
    ) -> std::result::Result<DrawItem, Option<AtlasError>> {
        let mesh = self.gpu_id((Kind::Mesh, part.mesh))?;
        let texture = match part.texture {
            Some(t) => Some(self.gpu_id((Kind::Texture, t))?),
            None => None,
        };
        let material = match part.material {
            Some(m) => {
                let name = self.table.material(m);
                let named = name.and_then(|name| library.material_textures(name));
                let named = named.unwrap_or_default().into_iter();
                let ids: Vec<usize> = named.filter_map(|t| self.table.texture_id_of(t)).collect();
                for t in ids {
                    self.gpu_id((Kind::Texture, t))?;
                }
                Some(self.gpu_id((Kind::Material, m))?)
            }
            None => None,
        };
        Ok(DrawItem {
            mesh,
            matrix: part.matrix,
            color: part.color,
            texture,
            material,
        })
    }

    /// The draw items of the view: each item whose mesh, texture or material cannot be uploaded
    /// becomes a marker, and the first failure of each is kept as a problem of its entity. What
    /// the view no longer draws is freed after.
    fn view_items(&mut self, gpu: &Gpu, view: &ViewState) -> Vec<DrawItem> {
        let library = &view.meshes;
        if std::mem::replace(&mut self.removals, library.removals()) != library.removals() {
            self.table.forget_missing(library);
        }
        // The pictures of what is drawn when the last one is here (its budget a frame is spread).
        let ahead = view.ahead();
        for name in ahead {
            if self.table.stage_texture(library, name) {
                self.ahead.insert(name.clone());
            }
        }
        let mut resolved = Vec::new();
        for item in view.draw.items() {
            let part = self
                .table
                .resolve(library, std::slice::from_ref(item))
                .pop();
            resolved.extend(part.map(|p| (item, p)));
        }
        let (table, staged) = (&mut self.table, &mut self.ahead);
        staged.retain(|name| {
            let stays = ahead.contains(name);
            if !stays {
                table.unhold([name.as_str()]);
            }
            stays
        });
        self.upload(gpu, library);
        let mut items = Vec::new();
        let mut markers = Vec::new();
        for (item, part) in &resolved {
            match self.draw_item(library, part) {
                Ok(drawn) => items.push(drawn),
                Err(error) => {
                    if let Some(error) = error {
                        self.problems.push((item.entity.clone(), error));
                    }
                    markers.push(item.matrix * Mat4::from_scale(Vec3::splat(MARKER_SIZE)));
                }
            }
        }
        let mut kept: Vec<Part> = resolved.into_iter().map(|(_, part)| part).collect();
        if !markers.is_empty() {
            let marker = ViewItem {
                entity: String::new(),
                shape: Shape::Cuboid,
                matrix: Mat4::IDENTITY,
                color: MARKER_COLOR,
                texture: None,
                material: None,
            };
            if let Some(part) = self.table.resolve(library, &[marker]).pop() {
                self.upload(gpu, library);
                kept.push(part);
                if let Ok(mesh) = self.gpu_id((Kind::Mesh, part.mesh)) {
                    items.extend(markers.into_iter().map(|matrix| DrawItem {
                        mesh,
                        matrix,
                        color: MARKER_COLOR,
                        texture: None,
                        material: None,
                    }));
                }
            }
        }
        self.table.keep_used(library, &kept);
        self.upload(gpu, library);
        items
    }

    /// Queues the outline pass of the selection and the hover ([`marks`]): every mesh item of
    /// each marked entity (a group: of all its parts), the primary one last. An item whose mesh did not upload has none.
    fn outline(&mut self, view: &ViewState) {
        for m in marks(view) {
            for item in view.draw.with_under(&m.entity) {
                let part = self
                    .table
                    .resolve(&view.meshes, std::slice::from_ref(item))
                    .pop();
                let Some(mesh) = part.and_then(|p| self.objects.mesh(p.mesh)) else {
                    continue;
                };
                // The id came from this renderer, so it is known.
                let _ = self.renderer.outline(Outline {
                    mesh,
                    matrix: item.matrix,
                    color: m.mark.color(),
                    width: m.mark.width(),
                });
            }
        }
    }

    /// Draws the view at `size` physical pixels if the model or the size changed since the last
    /// pass; `true` when it drew. While the view says so ([`ViewState::stretches`]) the target
    /// keeps the size it has, within a quarter, and whoever shows it stretches it: a target of
    /// another size at each step of a drag costs more than a frame has (L-studio-126).
    ///
    /// # Errors
    /// The graphics layer failed (a view size the device refuses, a lost device). A mesh or
    /// texture the device refuses is not an error: see [`ViewportRenderer::take_problems`].
    pub fn draw(&mut self, gpu: &Gpu, view: &ViewState, size: (u32, u32)) -> Result<bool> {
        let held = self.target.as_ref().map(|t| (t.width(), t.height()));
        let held = held.filter(|held| view.stretches() && stretches_to(*held, size));
        let size = held.unwrap_or(size);
        if !needs_draw(self.drawn, view.generation(), size) {
            return Ok(false);
        }
        let fits = self
            .target
            .as_ref()
            .is_some_and(|t| (t.width(), t.height()) == size);
        if !fits {
            self.target = Some(gpu.create_texture(
                "viewport",
                size.0,
                size.1,
                FORMAT,
                TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED | TextureUsage::COPY_SRC,
            )?);
        }
        let items = self.view_items(gpu, view);
        let shown = view.shown_camera();
        if self.lines {
            for line in ground_lines(&shown)
                .into_iter()
                .chain(drop_lines(view))
                .chain(selected_shapes(view))
                .chain(entered_box(view))
            {
                self.renderer.debug_line(line.from, line.to, line.color);
            }
            self.outline(view);
            if shown.grid {
                self.renderer.debug_axes(&Transform::default(), AXES);
                self.renderer.set_grid(grid_for(&shown, view.gizmo().pivot));
            }
            for t in solids(&shown, view.gizmo(), f64::from(size.1)) {
                self.renderer.overlay_triangle(t.a, t.b, t.c, t.color);
            }
        }
        let camera = shown.to_camera();
        let Some(target) = self.target.as_ref() else {
            return Ok(false);
        };
        let look = pass_light(view);
        atlas_scene_render::apply(&mut self.renderer, look.shading.as_ref());
        self.renderer.set_contact_shadow(look.contact);
        self.renderer.set_ambient_occlusion(look.ao);
        let lights = if look.local { view.lights() } else { &[] };
        atlas_scene_render::apply_lights(&mut self.renderer, lights);
        self.renderer
            .render(gpu, target, &camera, &look.light, &items, CLEAR)?;
        let mut warnings = self.renderer.take_warnings();
        warnings.extend(self.renderer.take_light_warning());
        let of_no_entity = warnings.into_iter().map(|w| (String::new(), w));
        self.problems.extend(of_no_entity);
        self.drawn = Some((view.generation(), size.0, size.1));
        self.passes += 1;
        Ok(true)
    }

    /// Frees what the library of `view` no longer holds while no view is shown: a closed project
    /// leaves nothing on the GPU.
    pub fn release(&mut self, gpu: &Gpu, view: &ViewState) {
        if self.removals != view.meshes.removals() {
            self.view_items(gpu, view);
        }
    }

    /// Draws the view once into a target of its own at `size` with the solid pass alone (no
    /// grid, outline, axes or gizmo): the project's picture (`hub.md` section 11.2). The meshes
    /// and textures this renderer uploaded are used again (their decoded pixels may be gone);
    /// the viewport's own picture is left as it was. The GPU draws it after the call returns.
    ///
    /// # Errors
    /// The graphics layer refuses the target or the pass.
    pub fn draw_picture(
        &mut self,
        gpu: &Gpu,
        view: &ViewState,
        size: (u32, u32),
    ) -> Result<Texture> {
        let target = gpu.create_texture(
            "project picture",
            size.0,
            size.1,
            FORMAT,
            TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED | TextureUsage::COPY_SRC,
        )?;
        let items = self.view_items(gpu, view);
        let camera = view.shown_camera().to_camera();
        let look = pass_light(view);
        atlas_scene_render::apply(&mut self.renderer, look.shading.as_ref());
        self.renderer.set_contact_shadow(look.contact);
        self.renderer.set_ambient_occlusion(look.ao);
        let lights = if look.local { view.lights() } else { &[] };
        atlas_scene_render::apply_lights(&mut self.renderer, lights);
        self.renderer
            .render(gpu, &target, &camera, &look.light, &items, CLEAR)?;
        // The viewport's own pass reports a light it could not draw.
        let _ = self.renderer.take_light_warning();
        Ok(target)
    }

    /// Reads the last pass back as tightly packed RGBA rows.
    ///
    /// # Errors
    /// Nothing was drawn yet, or the copy failed.
    pub fn read(&self, gpu: &Gpu) -> Result<Vec<u8>> {
        match &self.target {
            Some(t) => gpu.read_texture(t),
            None => Err(atlas_core::err!(
                atlas_rhi::errors::READBACK_FAILED,
                reason = "the viewport has not drawn yet"
            )),
        }
    }
}

/// Whether a picture of the size `from` may be shown at `to`.
fn stretches_to(from: (u32, u32), to: (u32, u32)) -> bool {
    let near = |from: u32, to: u32| {
        let (from, to) = (f64::from(from), f64::from(to));
        to > 0.0 && (to - from).abs() <= from * STRETCH
    };
    near(from.0, to.0) && near(from.1, to.1)
}

/// What a pass lights the scene with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PassLight {
    /// The look (sky, sun colour, fog, grade, shadow); `None` draws without any of them.
    pub shading: Option<Shading>,
    /// The sun's contact shadows (the project's `render.shadow.contact.*`); `None` draws none.
    pub contact: Option<ContactShadow>,
    /// The ambient occlusion (the project's `render.post.ao`).
    pub ao: atlas_render::AoMode,
    /// The sun's direction and the ambient share.
    pub light: Light,
    /// Whether the scene's point and spot lights are drawn.
    pub local: bool,
}

/// The light of the view's shading mode: lit, the scene's look with its lights; unlit, no look,
/// no light and a full ambient, so a surface shows its base colour (the plain model exactly; a
/// standard material adds its ambient reflection and emission).
#[must_use]
pub fn pass_light(view: &ViewState) -> PassLight {
    match view.camera().shading {
        ShadingMode::Lit => {
            let mut shading = view.shading();
            shading.lighting.sky = view.camera().sky;
            PassLight {
                shading: Some(shading),
                contact: view.contact_shadow(),
                ao: view.ambient_occlusion(),
                light: shading.light,
                local: true,
            }
        }
        ShadingMode::Unlit => PassLight {
            shading: None,
            contact: None,
            ao: atlas_render::AoMode::Off,
            light: Light {
                direction: Vec3::NEG_Y,
                ambient: 1.0,
            },
            local: false,
        },
    }
}

/// The text of a coded error with its first fix line, for a command-line message.
#[must_use]
pub fn coded_message(error: &AtlasError) -> String {
    let d = error.to_diagnostic();
    match d.hints.first() {
        Some(fix) => format!("{}: {}\nfix: {fix}", d.code, d.message),
        None => format!("{}: {}", d.code, d.message),
    }
}

/// Draws the view once on a device with no window and returns the RGBA pixels.
///
/// # Errors
/// No graphics adapter (`ATL-RHI-0001`), or the pass failed.
pub fn render_offscreen(gpu: &Gpu, view: &ViewState, size: (u32, u32)) -> Result<Vec<u8>> {
    render_offscreen_reporting(gpu, view, size).map(|(pixels, _)| pixels)
}

/// As [`render_offscreen`], with the items the device refused (each is drawn as a marker) by
/// entity and coded error, then the GPU errors with no entity, for a command-line message.
///
/// # Errors
/// As [`render_offscreen`].
pub fn render_offscreen_reporting(
    gpu: &Gpu,
    view: &ViewState,
    size: (u32, u32),
) -> Result<(Vec<u8>, Problems)> {
    let mut r = ViewportRenderer::new(gpu)?;
    r.draw(gpu, view, size)?;
    let pixels = r.read(gpu)?;
    let mut problems = r.take_problems();
    let errors = gpu.errors().take();
    problems.extend(errors.iter().map(|e| (String::new(), e.error())));
    Ok((pixels, problems))
}

/// One message per refused item: the entity when there is one, then the coded error with its fix
/// line.
#[must_use]
pub fn problem_lines(problems: &[(String, AtlasError)]) -> Vec<String> {
    problems
        .iter()
        .map(|(entity, error)| match entity.as_str() {
            "" => coded_message(error),
            entity => format!("{entity}: {}", coded_message(error)),
        })
        .collect()
}
