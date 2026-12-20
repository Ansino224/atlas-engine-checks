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

use std::collections::BTreeMap;

use atlas_core::{AtlasError, Result};
use atlas_math::{Mat4, Transform, Vec3};
use atlas_render::{ContactShadow, DrawItem, Light, Outline, Renderer};
use atlas_rhi::{Gpu, Texture, TextureFormat, TextureUsage};
use atlas_scene_render::Shading;

use super::bridge::{Shape, MARKER_COLOR, MARKER_SIZE};
use super::camera::ShadingMode;
use super::gizmo::solids;
use super::icons::selected_shapes;
use super::overlay::{drop_lines, grid_for, ground_lines, marks};
use super::state::{needs_draw, Drawn, ViewState};

/// The colour format of the viewport texture (sRGB, like the software surface).
pub const FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb; // fixed: the surface holds sRGB bytes
/// Samples per pixel of the 3D pass.
const SAMPLES: u32 = 4; // fixed: smooth edges at editor sizes
/// The clear colour, linear; the sky of the scene's look covers it.
const CLEAR: [f64; 4] = [0.014, 0.015, 0.018, 1.0]; // fixed: a dark neutral behind the scene
/// The length of the origin axes, metres.
const AXES: f64 = 1.0; // fixed: one metre

/// What an upload gave: the GPU id, nothing to upload (skip the item), or a failure (draw a
/// marker); the error is there only the first time, so it is reported once.
type Upload = std::result::Result<Option<usize>, Option<AtlasError>>;

/// The items a pass could not upload: the entity and the coded error of each.
pub type Problems = Vec<(String, AtlasError)>;

/// The renderer of one viewport.
pub struct ViewportRenderer {
    renderer: Renderer,
    target: Option<Texture>,
    /// GPU ids by shape and by texture name; `None` for one the device refused.
    meshes: BTreeMap<Shape, Option<usize>>,
    textures: BTreeMap<String, Option<usize>>,
    materials: BTreeMap<String, Option<usize>>,
    problems: Problems,
    drawn: Option<Drawn>,
    passes: u64,
    lines: bool,
    /// Textures uploaded since the last [`ViewportRenderer::take_uploaded`].
    uploaded: Vec<String>,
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
            meshes: BTreeMap::new(),
            textures: BTreeMap::new(),
            materials: BTreeMap::new(),
            problems: Vec::new(),
            drawn: None,
            passes: 0,
            lines: true,
            uploaded: Vec::new(),
        })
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

    fn mesh_id(&mut self, gpu: &Gpu, view: &ViewState, shape: &Shape) -> Upload {
        if let Some(id) = self.meshes.get(shape) {
            return id.map(Some).ok_or(None);
        }
        let Some(mesh) = view.meshes.mesh(shape) else {
            return Ok(None);
        };
        let uploaded = self.renderer.add_mesh(gpu, mesh);
        self.meshes
            .insert(shape.clone(), uploaded.as_ref().ok().copied());
        uploaded.map(Some).map_err(Some)
    }

    fn texture_id(&mut self, gpu: &Gpu, view: &ViewState, name: &str) -> Upload {
        if let Some(id) = self.textures.get(name) {
            return id.map(Some).ok_or(None);
        }
        let Some(t) = view.meshes.texture(name) else {
            return Ok(None);
        };
        let uploaded = self
            .renderer
            .add_texture_sampled(gpu, t.width, t.height, &t.rgba, t.srgb, t.sampler);
        self.textures
            .insert(name.to_owned(), uploaded.as_ref().ok().copied());
        if uploaded.is_ok() {
            self.uploaded.push(name.to_owned());
        }
        uploaded.map(Some).map_err(Some)
    }

    fn material_id(&mut self, gpu: &Gpu, view: &ViewState, name: &str) -> Upload {
        if let Some(id) = self.materials.get(name) {
            return id.map(Some).ok_or(None);
        }
        let Some(data) = view.meshes.material(name) else {
            return Ok(None);
        };
        let mut failed = None;
        let mut ids = BTreeMap::new();
        for texture in data.texture_names() {
            match self.texture_id(gpu, view, texture) {
                Ok(Some(id)) => {
                    ids.insert(texture.to_owned(), id);
                }
                Ok(None) => {}
                Err(error) => failed = failed.or(error),
            }
        }
        let material = data.resolve(&mut |t: &str| ids.get(t).copied());
        let uploaded = match failed {
            Some(error) => Err(error),
            None => self.renderer.add_material(gpu, &material),
        };
        self.materials
            .insert(name.to_owned(), uploaded.as_ref().ok().copied());
        uploaded.map(Some).map_err(Some)
    }

    /// The draw items of the view: each item whose mesh or texture cannot be uploaded becomes
    /// a marker, and the first failure of each is kept as a problem of its entity.
    fn view_items(&mut self, gpu: &Gpu, view: &ViewState) -> Vec<DrawItem> {
        let mut items = Vec::new();
        let mut markers = Vec::new();
        for item in view.draw.items() {
            let uploaded = match self.mesh_id(gpu, view, &item.shape) {
                Ok(Some(mesh)) => match &item.texture {
                    Some(name) => self.texture_id(gpu, view, name).map(|t| Some((mesh, t))),
                    None => Ok(Some((mesh, None))),
                },
                Ok(None) => Ok(None),
                Err(error) => Err(error),
            };
            let uploaded = match (uploaded, &item.material) {
                (Ok(Some((mesh, texture))), Some(name)) => self
                    .material_id(gpu, view, name)
                    .map(|m| Some((mesh, texture, m))),
                (Ok(Some((mesh, texture))), None) => Ok(Some((mesh, texture, None))),
                (Ok(None), _) => Ok(None),
                (Err(error), _) => Err(error),
            };
            match uploaded {
                Ok(Some((mesh, texture, material))) => items.push(DrawItem {
                    mesh,
                    matrix: item.matrix,
                    color: item.color,
                    texture,
                    material,
                }),
                Ok(None) => {}
                Err(error) => {
                    if let Some(error) = error {
                        self.problems.push((item.entity.clone(), error));
                    }
                    markers.push(item.matrix * Mat4::from_scale(Vec3::splat(MARKER_SIZE)));
                }
            }
        }
        if let Ok(Some(mesh)) = self.mesh_id(gpu, view, &Shape::Cuboid) {
            items.extend(markers.into_iter().map(|matrix| DrawItem {
                mesh,
                matrix,
                color: MARKER_COLOR,
                texture: None,
                material: None,
            }));
        }
        items
    }

    /// Queues the outline pass of the selection and the hover ([`marks`]): every mesh item of
    /// each marked entity, the primary one last. An item whose mesh did not upload has none.
    fn outline(&mut self, gpu: &Gpu, view: &ViewState) {
        for m in marks(view) {
            for item in view.draw.of(&m.entity) {
                let Ok(Some(mesh)) = self.mesh_id(gpu, view, &item.shape) else {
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
    /// pass; `true` when it drew.
    ///
    /// # Errors
    /// The graphics layer failed (a view size the device refuses, a lost device). A mesh or
    /// texture the device refuses is not an error: see [`ViewportRenderer::take_problems`].
    pub fn draw(&mut self, gpu: &Gpu, view: &ViewState, size: (u32, u32)) -> Result<bool> {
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
            {
                self.renderer.debug_line(line.from, line.to, line.color);
            }
            self.outline(gpu, view);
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
        let lights = if look.local { view.lights() } else { &[] };
        atlas_scene_render::apply_lights(&mut self.renderer, lights);
        self.renderer
            .render(gpu, target, &camera, &look.light, &items, CLEAR)?;
        if let Some(warning) = self.renderer.take_light_warning() {
            self.problems.push((String::new(), warning));
        }
        self.drawn = Some((view.generation(), size.0, size.1));
        self.passes += 1;
        Ok(true)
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

/// What a pass lights the scene with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PassLight {
    /// The look (sky, sun colour, fog, grade, shadow); `None` draws without any of them.
    pub shading: Option<Shading>,
    /// The sun's contact shadows (the project's `render.shadow.contact.*`); `None` draws none.
    pub contact: Option<ContactShadow>,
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
                light: shading.light,
                local: true,
            }
        }
        ShadingMode::Unlit => PassLight {
            shading: None,
            contact: None,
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
/// entity and coded error, for a command-line message.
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
    Ok((pixels, r.take_problems()))
}

/// One message per refused item: the entity, then the coded error with its fix line.
#[must_use]
pub fn problem_lines(problems: &[(String, AtlasError)]) -> Vec<String> {
    problems
        .iter()
        .map(|(entity, error)| format!("{entity}: {}", coded_message(error)))
        .collect()
}
