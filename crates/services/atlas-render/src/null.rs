//! The renderer without a graphics device. It accepts and rejects exactly what the GPU renderer
//! does (same checks, same error codes), culls and builds the same instance runs, plans the same
//! frame graph and reports the same [`FrameStats`], but draws nothing. Use it for headless tests,
//! servers, CI machines without a graphics adapter, and to measure the CPU side of a frame.

use atlas_core::{err, Result};
use atlas_math::{Real, Vec3};
use atlas_rhi::TextureFormat;

use crate::aa::ResolvedAa;
use crate::backend::RenderBackend;
use crate::cull::Frustum;
use crate::errors::{TEXTURE_IN_USE, UNKNOWN_MATERIAL, UNKNOWN_MESH, UNKNOWN_TEXTURE};
use crate::instance_blocks::InstanceWrites;
use crate::instances::{Instances, MeshInfo, View};
use crate::mesh::{mesh_centre, mesh_radius};
use crate::plan::{check_items, check_texture, FrameStats, Layers, PlanCache, PostKey};
use crate::{Camera, DrawItem, Light, Material, MeshData, Slots, SurfaceMaterial};

/// A renderer that checks and counts instead of drawing.
pub struct NullRenderer {
    format: TextureFormat,
    /// The width over the height of the target it stands for: what the camera's view is culled
    /// with.
    aspect: Real,
    /// What the instance runs need of each mesh, and its index count (its triangles, three
    /// indices each).
    meshes: Slots<(MeshInfo, u32)>,
    textures: Slots<()>,
    /// The textures each material samples.
    materials: Slots<Vec<Option<usize>>>,
    pending_line_vertices: u32,
    /// The anti-aliasing it plans frames with.
    aa: ResolvedAa,
    plan: PlanCache,
    /// The instance runs and bytes of the last frame (what the GPU renderer uploads).
    batch: Instances,
    writes: InstanceWrites,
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
            aspect: (f64::from(width.max(1)) / f64::from(height.max(1))) as Real,
            meshes: Slots::default(),
            textures: Slots::default(),
            materials: Slots::default(),
            pending_line_vertices: 0,
            aa: ResolvedAa::OFF,
            plan: PlanCache::default(),
            batch: Instances::default(),
            writes: InstanceWrites::default(),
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

    /// What the last frame would have sent for its instances.
    #[must_use]
    pub fn last_writes(&self) -> InstanceWrites {
        self.writes
    }
}

impl RenderBackend for NullRenderer {
    fn add_mesh(&mut self, mesh: &MeshData) -> Result<usize> {
        mesh.validate()?;
        let info = MeshInfo {
            double_sided: mesh.double_sided,
            alpha: mesh.alpha,
            centre: mesh_centre(mesh),
            radius: mesh_radius(mesh),
        };
        let indices = u32::try_from(mesh.indices.len()).unwrap_or(u32::MAX);
        Ok(self.meshes.insert((info, indices)))
    }

    fn add_texture(&mut self, width: u32, height: u32, rgba: &[u8], _srgb: bool) -> Result<usize> {
        check_texture(width, height, rgba.len())?;
        Ok(self.textures.insert(()))
    }

    fn add_material(&mut self, material: &Material) -> Result<usize> {
        material.validate(&|id| self.textures.contains(id))?;
        Ok(self.materials.insert(material.textures().to_vec()))
    }

    fn add_surface_material(&mut self, material: &SurfaceMaterial) -> Result<usize> {
        material.validate(&|id| self.textures.contains(id))?;
        Ok(self.materials.insert(material.textures.clone()))
    }

    fn remove_mesh(&mut self, id: usize) -> Result<()> {
        match self.meshes.remove(id) {
            Some(_) => {
                self.batch.still.forget(|item| item.mesh == id);
                Ok(())
            }
            None => Err(err!(UNKNOWN_MESH, mesh = id, count = self.meshes.len())),
        }
    }

    fn remove_texture(&mut self, id: usize) -> Result<()> {
        if !self.textures.contains(id) {
            let count = self.textures.len();
            return Err(err!(UNKNOWN_TEXTURE, texture = id, count = count));
        }
        let mut users = self.materials.iter();
        if let Some((material, _)) = users.find(|(_, slots)| slots.contains(&Some(id))) {
            return Err(err!(TEXTURE_IN_USE, texture = id, material = material));
        }
        self.textures.remove(id);
        self.batch.still.forget(|item| item.texture == Some(id));
        Ok(())
    }

    fn remove_material(&mut self, id: usize) -> Result<()> {
        let count = self.materials.len();
        match self.materials.remove(id) {
            Some(_) => {
                self.batch.still.forget(|item| item.material == Some(id));
                Ok(())
            }
            None => Err(err!(UNKNOWN_MATERIAL, material = id, count = count)),
        }
    }

    fn set_still(&mut self, key: u64, items: &[DrawItem], layers: &[u32]) -> Result<()> {
        check_items(items, &self.meshes, &self.textures, &self.materials)?;
        let meshes = &self.meshes;
        let info = |mesh: usize| meshes.get(mesh).map(|m| m.0);
        self.batch.still.set(key, items, layers, &info);
        Ok(())
    }

    fn remove_still(&mut self, key: u64) -> bool {
        self.batch.still.remove(key)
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
        for of in [items, self.batch.still.samples()] {
            check_items(of, &self.meshes, &self.textures, &self.materials)?;
        }
        let meshes = &self.meshes;
        let info = |mesh: usize| meshes.get(mesh).map_or(MeshInfo::UNKNOWN, |m| m.0);
        let frustum = Frustum::new(camera, self.aspect);
        let view = View {
            camera: camera.position,
            frustum: frustum.as_ref(),
            keep_casters: false,
            layers: None,
        };
        self.batch.build(items, view, &info);
        self.writes = self.batch.writes();
        self.batch.still.send(|_, _| {});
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
        Ok(FrameStats::of_runs(self.batch.runs(), line_vertices, |m| {
            meshes.get(m).map_or(0, |mesh| mesh.1)
        }))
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
