//! The heavy scene drawn off screen on a graphics device: no window and no surface. The renderer
//! takes the run as the window's presenter does, with public parts: the project's settings, the
//! look of the scene, its lights, and the uploads by the ids of the run's table.

use std::sync::Arc;
use std::time::{Duration, Instant};

use atlas_core::Result;
use atlas_render::{Camera, DrawItem, Light, Mips, Renderer};
use atlas_rhi::{Gpu, Texture, TextureFormat, TextureUsage};
use atlas_runtime::ProjectRun;
use atlas_scene_render::{GpuObjects, Ids, Uploads};

const FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;

/// The device the frames are drawn on.
pub struct Card(Gpu);

impl Card {
    /// Draws on `gpu`.
    pub fn new(gpu: Gpu) -> Self {
        Self(gpu)
    }

    /// Its adapter and graphics interface.
    pub fn name(&self) -> String {
        let info = self.0.adapter_info();
        format!("{}, {}", info.name, info.backend)
    }
}

/// How long the parts of a frame took.
#[derive(Clone, Copy, Debug, Default)]
pub struct Drawn {
    /// The call that draws: the processor side.
    pub call: Duration,
    /// The call and the pixels read back, which waits for the device.
    pub whole: Duration,
}

/// A renderer that follows one run.
pub struct Presenter<'c> {
    gpu: &'c Gpu,
    renderer: Renderer,
    objects: GpuObjects,
    /// The ids of the run's table that are uploaded.
    uploaded: Ids,
    target: Texture,
}

impl<'c> Presenter<'c> {
    /// The presenter of `run`, everything it holds uploaded, for frames of `size`.
    pub fn new(card: &'c Card, run: &ProjectRun, size: (u32, u32)) -> Result<Self> {
        let gpu = &card.0;
        let mut renderer = Renderer::with_settings(gpu, FORMAT, &run.render_settings())?;
        atlas_scene_render::apply(&mut renderer, run.shading());
        renderer.set_contact_shadow(run.contact_shadow());
        let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
        let mut presenter = Self {
            gpu,
            renderer,
            objects: GpuObjects::default(),
            uploaded: Ids::default(),
            target: gpu.create_texture("heavy frame", size.0, size.1, FORMAT, usage)?,
        };
        presenter.follow(run)?;
        Ok(presenter)
    }

    /// Uploads what the run's table was given since the last call and returns how long the
    /// uploads took. The copies and the mips are made outside the time, as the run's loads make
    /// them on their worker. The run removes nothing, so an id is a place in its lists.
    pub fn follow(&mut self, run: &ProjectRun) -> Result<Duration> {
        let now = run.draw_table().ids();
        if now == self.uploaded {
            return Ok(Duration::ZERO);
        }
        let (meshes, textures) = run.uploads();
        let mut uploads = Uploads::in_order(meshes, textures, run.materials());
        let had = &self.uploaded;
        uploads.meshes.retain(|(id, _)| !had.meshes.contains(id));
        uploads
            .textures
            .retain(|(id, _)| !had.textures.contains(id));
        uploads
            .materials
            .retain(|(id, _)| !had.materials.contains(id));
        for (id, t) in &uploads.textures {
            let mips = Mips::of(t.width, t.height, &t.rgba, t.srgb)?;
            uploads.mips.insert(*id, Arc::new(mips));
        }
        let at = Instant::now();
        self.objects.apply(self.gpu, &mut self.renderer, &uploads)?;
        let took = at.elapsed();
        self.uploaded = now;
        Ok(took)
    }

    /// One frame of `items` seen from `camera` with the lights of `run`.
    pub fn draw(
        &mut self,
        run: &ProjectRun,
        (camera, light): (&Camera, &Light),
        items: &[DrawItem],
    ) -> Result<Drawn> {
        let at = Instant::now();
        if self.renderer.lights() != run.lights() {
            atlas_scene_render::apply_lights(&mut self.renderer, run.lights());
        }
        let clear = [0.0, 0.0, 0.0, 1.0];
        self.renderer
            .render(self.gpu, &self.target, camera, light, items, clear)?;
        let call = at.elapsed();
        let _ = self.gpu.read_texture(&self.target)?;
        Ok(Drawn {
            call,
            whole: at.elapsed(),
        })
    }

    /// The code and the words of the renderer's warning of lights left out, once.
    pub fn light_warning(&mut self) -> Option<String> {
        self.renderer.take_light_warning().map(|w| w.to_string())
    }
}
