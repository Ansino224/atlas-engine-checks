//! The seam between a game and a renderer: the calls a game makes to show a frame, without a
//! graphics device in the signature. [`GpuBackend`] draws on a graphics adapter; the
//! [`NullRenderer`](crate::NullRenderer) checks and counts. A scenario written against
//! [`RenderBackend`] runs on both, which is what keeps the service replaceable.

use atlas_core::Result;
use atlas_math::Vec3;
use atlas_rhi::{Gpu, Texture, TextureFormat, TextureUsage};

use crate::plan::FrameStats;
use crate::{Camera, DrawItem, Light, Material, MeshData, Renderer, SurfaceMaterial};

/// What a game needs from a renderer.
pub trait RenderBackend {
    /// Adds a mesh and returns its id for [`DrawItem::mesh`].
    ///
    /// # Errors
    /// `ATL-RENDER-0001` if the mesh is invalid.
    fn add_mesh(&mut self, mesh: &MeshData) -> Result<usize>;

    /// Adds an RGBA8 texture and returns its id for [`DrawItem::texture`].
    ///
    /// # Errors
    /// `ATL-RENDER-0012` for a size of zero or data of the wrong length.
    fn add_texture(&mut self, width: u32, height: u32, rgba: &[u8], srgb: bool) -> Result<usize>;

    /// Adds a standard PBR material and returns its id for [`DrawItem::material`].
    ///
    /// # Errors
    /// `ATL-RENDER-0014` if a value is outside its range or a texture id is unknown.
    fn add_material(&mut self, material: &Material) -> Result<usize>;

    /// Adds a material of a type with its own surface and returns its id for
    /// [`DrawItem::material`].
    ///
    /// # Errors
    /// `ATL-RENDER-0014` if it does not fit its type or a texture id is unknown; the errors of
    /// making the pipelines of the type.
    fn add_surface_material(&mut self, material: &SurfaceMaterial) -> Result<usize>;

    /// Frees a mesh: its id is refused from now on.
    ///
    /// # Errors
    /// `ATL-RENDER-0003` for an id that names no mesh.
    fn remove_mesh(&mut self, id: usize) -> Result<()>;

    /// Frees a texture: its id is refused from now on.
    ///
    /// # Errors
    /// `ATL-RENDER-0011` for an id that names no texture; `ATL-RENDER-0019` while a material
    /// samples it.
    fn remove_texture(&mut self, id: usize) -> Result<()>;

    /// Frees a material: its id is refused from now on.
    ///
    /// # Errors
    /// `ATL-RENDER-0015` for an id that names no material.
    fn remove_material(&mut self, id: usize) -> Result<()>;

    /// Gives the group `key` these things that stay where they are, in place of those it had:
    /// every frame from now on draws them with its own items, and sends nothing for them while
    /// they do not change, however the camera moves. `layers` are theirs, a bit each; one past
    /// the end is on layer 0. Removing an object takes out the groups that draw with it.
    ///
    /// # Errors
    /// Those of [`RenderBackend::render`] for the items; the group keeps what it had.
    fn set_still(&mut self, key: u64, items: &[DrawItem], layers: &[u32]) -> Result<()>;

    /// Takes the group `key` out; `false` when there is none.
    fn remove_still(&mut self, key: u64) -> bool;

    /// Queues a line for the next frame.
    fn debug_line(&mut self, from: Vec3, to: Vec3, color: [f32; 4]);

    /// Draws one frame and says what it drew.
    ///
    /// # Errors
    /// `ATL-RENDER-0003` for an unknown mesh, `ATL-RENDER-0011` for an unknown texture,
    /// `ATL-RENDER-0015` for an unknown material.
    fn render(
        &mut self,
        camera: &Camera,
        light: &Light,
        items: &[DrawItem],
        clear: [f64; 4],
    ) -> Result<FrameStats>;

    /// The compiled graph of the last frame, as JSON.
    fn frame_graph_json(&self) -> &str;
}

/// The GPU renderer with its own colour target, behind [`RenderBackend`].
pub struct GpuBackend<'g> {
    gpu: &'g Gpu,
    renderer: Renderer,
    target: Texture,
}

impl<'g> GpuBackend<'g> {
    /// Creates a renderer and a `width` by `height` target in `format` on `gpu`.
    ///
    /// # Errors
    /// The errors of creating the renderer and the target.
    pub fn new(gpu: &'g Gpu, width: u32, height: u32, format: TextureFormat) -> Result<Self> {
        let renderer = Renderer::new(gpu, format)?;
        let target = gpu.create_texture(
            "backend target",
            width,
            height,
            format,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )?;
        Ok(Self {
            gpu,
            renderer,
            target,
        })
    }

    /// The pixels of the last frame (RGBA, rows from the top).
    ///
    /// # Errors
    /// The errors of reading the texture back.
    pub fn pixels(&self) -> Result<Vec<u8>> {
        self.gpu.read_texture(&self.target)
    }

    /// The underlying renderer, for what the trait does not cover (grade, shaders, timings).
    pub fn renderer_mut(&mut self) -> &mut Renderer {
        &mut self.renderer
    }
}

impl RenderBackend for GpuBackend<'_> {
    fn add_mesh(&mut self, mesh: &MeshData) -> Result<usize> {
        self.renderer.add_mesh(self.gpu, mesh)
    }

    fn add_texture(&mut self, width: u32, height: u32, rgba: &[u8], srgb: bool) -> Result<usize> {
        self.renderer
            .add_texture(self.gpu, width, height, rgba, srgb)
    }

    fn add_material(&mut self, material: &Material) -> Result<usize> {
        self.renderer.add_material(self.gpu, material)
    }

    fn add_surface_material(&mut self, material: &SurfaceMaterial) -> Result<usize> {
        self.renderer.add_surface_material(self.gpu, material)
    }

    fn remove_mesh(&mut self, id: usize) -> Result<()> {
        self.renderer.remove_mesh(id)
    }

    fn remove_texture(&mut self, id: usize) -> Result<()> {
        self.renderer.remove_texture(id)
    }

    fn remove_material(&mut self, id: usize) -> Result<()> {
        self.renderer.remove_material(id)
    }

    fn set_still(&mut self, key: u64, items: &[DrawItem], layers: &[u32]) -> Result<()> {
        self.renderer.set_still(self.gpu, key, items, layers)
    }

    fn remove_still(&mut self, key: u64) -> bool {
        self.renderer.remove_still(key)
    }

    fn debug_line(&mut self, from: Vec3, to: Vec3, color: [f32; 4]) {
        self.renderer.debug_line(from, to, color);
    }

    fn render(
        &mut self,
        camera: &Camera,
        light: &Light,
        items: &[DrawItem],
        clear: [f64; 4],
    ) -> Result<FrameStats> {
        self.renderer
            .render(self.gpu, &self.target, camera, light, items, clear)?;
        Ok(self.renderer.last_stats())
    }

    fn frame_graph_json(&self) -> &str {
        self.renderer.frame_graph_json()
    }
}
