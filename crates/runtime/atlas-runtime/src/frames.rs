//! The renderer side of a frame, one path for the window (`window`), the Studio's view
//! (`run_project_view`) and the pictures of a headless run (`capture`): how a renderer takes the
//! look, the uploads, the lights and the skin palettes of a run, and [`GpuFrames`], which draws
//! its views off screen and reads the pixels back.

use atlas_core::Result;
use atlas_render::{ContactShadow, Material, MeshData, Renderer};
use atlas_rhi::Gpu;
use atlas_scene_render::{Shading, TextureData};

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

/// Uploads the meshes, textures (each with its own sampler) and materials in order: their ids
/// are the ones the parts use.
pub(crate) fn upload(
    gpu: &Gpu,
    renderer: &mut Renderer,
    meshes: &[MeshData],
    textures: &[TextureData],
    materials: &[Material],
) -> Result<()> {
    for mesh in meshes {
        renderer.add_mesh(gpu, mesh)?;
    }
    for t in textures {
        renderer.add_texture_sampled(gpu, t.width, t.height, &t.rgba, t.srgb, t.sampler)?;
    }
    for m in materials {
        renderer.add_material(gpu, m)?;
    }
    Ok(())
}

/// Sets what `renderer` keeps between frames to the picture `s`: the local lights when they
/// changed and the poses of the skinned meshes (an unchanged palette is not skinned again).
pub(crate) fn prepare(renderer: &mut Renderer, s: &Snapshot) -> Result<()> {
    if renderer.lights() != s.lights.as_slice() {
        atlas_scene_render::apply_lights(renderer, &s.lights);
    }
    for (mesh, palette) in &s.skins {
        renderer.set_skin_palette(*mesh, palette)?;
    }
    Ok(())
}

/// The format of the frames read back: RGBA8, sRGB encoded, as the Studio draws it.
#[cfg(feature = "project")]
const VIEW_FORMAT: atlas_rhi::TextureFormat = atlas_rhi::TextureFormat::Rgba8UnormSrgb; // fixed: the pixel format of the view frames

/// Draws the pictures of a run off screen on a graphics device (no window, no surface) and reads
/// the pixels back.
#[cfg(feature = "project")]
pub(crate) struct GpuFrames {
    gpu: std::sync::Arc<Gpu>,
    renderer: Renderer,
    target: Option<atlas_rhi::Texture>,
    /// The draw items of the last picture, a buffer kept across frames.
    items: Vec<atlas_render::DrawItem>,
}

#[cfg(feature = "project")]
impl GpuFrames {
    /// `run` drawn on `gpu`: the renderer made with the run's render settings and set to its
    /// shading and contact shadows, and its meshes, textures and materials uploaded.
    pub(crate) fn of(run: &crate::ProjectRun, gpu: std::sync::Arc<Gpu>) -> Result<Self> {
        let mut renderer = Renderer::with_settings(&gpu, VIEW_FORMAT, &run.render_settings())?;
        look(&mut renderer, run.shading(), run.contact_shadow());
        let (meshes, textures) = run.uploads();
        upload(&gpu, &mut renderer, &meshes, &textures, &run.materials())?;
        Ok(Self {
            gpu,
            renderer,
            target: None,
            items: Vec::new(),
        })
    }

    /// The renderer the frames are drawn with.
    #[cfg(test)]
    pub(crate) fn renderer(&self) -> &Renderer {
        &self.renderer
    }

    /// The pixels of the picture `s` at `size` (see [`crate::FrameRenderer::render`]).
    pub(crate) fn draw(&mut self, s: &Snapshot, size: (u32, u32)) -> Result<Vec<u8>> {
        prepare(&mut self.renderer, s)?;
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
        s.fill_draw_items(&mut self.items);
        self.renderer.render(
            &self.gpu,
            &target,
            &s.camera,
            &s.light,
            &self.items,
            s.clear,
        )?;
        let pixels = self.gpu.read_texture(&target);
        self.target = Some(target);
        pixels
    }
}

#[cfg(feature = "project")]
impl crate::FrameRenderer for GpuFrames {
    fn render(&mut self, view: &crate::View, size: (u32, u32)) -> Result<Vec<u8>> {
        self.draw(&view.snapshot, size)
    }

    fn take_errors(&self) -> Vec<String> {
        self.gpu.take_errors()
    }
}
