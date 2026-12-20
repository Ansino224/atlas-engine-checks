//! The renderer without a graphics device. It accepts and rejects exactly what the GPU renderer
//! does (same checks, same error codes), culls and builds the same instance runs, plans the same
//! frame graph and reports the same [`FrameStats`], but draws nothing. Use it for headless tests,
//! servers, CI machines without a graphics adapter, and to measure the CPU side of a frame.

use atlas_core::Result;
use atlas_math::{Real, Vec3};
use atlas_rhi::TextureFormat;

use crate::aa::ResolvedAa;
use crate::backend::RenderBackend;
use crate::cull::Frustum;
use crate::instances::{Instances, MeshInfo, View};
use crate::mesh::{mesh_centre, mesh_radius};
use crate::plan::{check_items, check_texture, FrameStats, Layers, PlanCache, PostKey};
use crate::{Camera, DrawItem, Light, Material, MeshData};

/// A renderer that checks and counts instead of drawing.
pub struct NullRenderer {
    format: TextureFormat,
    /// The width over the height of the target it stands for: what the camera's view is culled
    /// with.
    aspect: Real,
    /// What the instance runs need of each mesh added.
    meshes: Vec<MeshInfo>,
    textures: usize,
    materials: usize,
    pending_line_vertices: u32,
    /// The anti-aliasing it plans frames with.
    aa: ResolvedAa,
    plan: PlanCache,
    /// The instance runs and bytes of the last frame (what the GPU renderer uploads).
    batch: Instances,
}

impl NullRenderer {
    /// Creates a null renderer for square frames in the colour format `format`.
    #[must_use]
    pub fn new(format: TextureFormat) -> Self {
        Self::with_size(format, 1, 1)
    }

    /// Creates a null renderer for `width` by `height` frames in the colour format `format`: it
    /// culls what a GPU target of that size would not show. A size of zero is taken as one.
    #[must_use]
    pub fn with_size(format: TextureFormat, width: u32, height: u32) -> Self {
        Self {
            format,
            aspect: Real::from(width.max(1)) / Real::from(height.max(1)),
            meshes: Vec::new(),
            textures: 0,
            materials: 0,
            pending_line_vertices: 0,
            aa: ResolvedAa::OFF,
            plan: PlanCache::default(),
            batch: Instances::default(),
        }
    }

    /// This renderer planning its frames with `aa` (from [`crate::aa::resolve_aa`]): its frame
    /// graph shows the technique the GPU renderer would run and the passes of the post chain.
    #[must_use]
    pub fn with_aa(mut self, aa: ResolvedAa) -> Self {
        self.aa = aa;
        self
    }

    /// The anti-aliasing it plans frames with.
    #[must_use]
    pub fn aa(&self) -> ResolvedAa {
        self.aa
    }
}

impl RenderBackend for NullRenderer {
    fn add_mesh(&mut self, mesh: &MeshData) -> Result<usize> {
        mesh.validate()?;
        self.meshes.push(MeshInfo {
            double_sided: mesh.double_sided,
            alpha: mesh.alpha,
            centre: mesh_centre(mesh),
            radius: mesh_radius(mesh),
        });
        Ok(self.meshes.len() - 1)
    }

    fn add_texture(&mut self, width: u32, height: u32, rgba: &[u8], _srgb: bool) -> Result<usize> {
        check_texture(width, height, rgba.len())?;
        self.textures += 1;
        Ok(self.textures - 1)
    }

    fn add_material(&mut self, material: &Material) -> Result<usize> {
        material.validate(self.textures)?;
        self.materials += 1;
        Ok(self.materials - 1)
    }

    fn debug_line(&mut self, _from: Vec3, _to: Vec3, _color: [f32; 4]) {
        self.pending_line_vertices += 2;
    }

    fn render(
        &mut self,
        camera: &Camera,
        _light: &Light,
        items: &[DrawItem],
        _clear: [f64; 4],
    ) -> Result<FrameStats> {
        check_items(items, self.meshes.len(), self.textures, self.materials)?;
        let meshes = &self.meshes;
        let info = |mesh: usize| meshes.get(mesh).copied().unwrap_or(MeshInfo::UNKNOWN);
        let frustum = Frustum::new(camera, self.aspect);
        let view = View {
            camera: camera.position,
            frustum: frustum.as_ref(),
            keep_casters: false,
        };
        self.batch.build(items, view, &info);
        let line_vertices = std::mem::take(&mut self.pending_line_vertices);
        self.plan.prepare(
            self.format,
            self.aa.samples,
            Layers {
                lines: line_vertices > 0,
                transparent: self.batch.runs().iter().any(|run| run.blend),
                ..Layers::default()
            },
            PostKey::of(&self.aa),
        )?;
        let (draw_calls, instances) = self.batch.stats();
        Ok(FrameStats {
            draw_calls,
            instances,
            line_vertices,
        })
    }

    fn frame_graph_json(&self) -> &str {
        self.plan.json()
    }
}

impl NullRenderer {
    /// The instance bytes the last frame built (what the GPU renderer would upload).
    #[cfg(test)]
    pub(crate) fn batch(&self) -> &Instances {
        &self.batch
    }
}
