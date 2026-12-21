//! Skinned meshes (AN-5 of the animation design): each skinned mesh is one deformable copy whose
//! vertex buffer the renderer rewrites when its palette changes, before the frame's passes, so
//! every pipeline (plain lit, PBR, the shadow pass, MSAA and the post chain) draws it unchanged
//! and the shadow pass does not skin a second time.
//!
//! Two paths deform the vertices, chosen per renderer ([`SkinPath`]): on the CPU with
//! `atlas_anim::skin` (the reference), then one vertex upload per mesh; or on the GPU, with every
//! palette in one storage buffer written once per frame and one compute dispatch per mesh
//! (`skin.wgsl`, the same formulas in the same order). A mesh whose palette did not change since
//! the last frame is not skinned again.

use std::collections::BTreeMap;

use atlas_anim::{skin, SkinVertices, Skinned};
use atlas_core::{err, Result};
use atlas_math::{Real, Vec3};
use atlas_rhi::{
    BindGroup, BindLayout, Binding, Buffer, BufferUsage, ComputePipeline, Frame, Gpu, Resource,
    Stages,
};

use crate::errors::INVALID_MESH;
use crate::mesh::MeshData;
use crate::pass_off::PassesOff;
use crate::renderer::bytes;

const SHADER: &str = include_str!("skin.wgsl");
/// Vertices per workgroup of `skin.wgsl`.
const WORKGROUP: u32 = 64; // fixed: the shader's @workgroup_size
/// Floats of one palette matrix.
const MATRIX_FLOATS: usize = 16; // fixed: a 4 by 4 matrix

/// Where skinned meshes are deformed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SkinPath {
    /// On the CPU (`atlas_anim::skin`, the reference), then uploaded as vertices.
    Cpu,
    /// On the GPU: the palettes uploaded once per frame and a compute dispatch per mesh. The
    /// default: faster from one character up (`docs/limitations/targets.md`, AN-5 rows).
    #[default]
    Gpu,
}

/// What the last frame did for skinned meshes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SkinStats {
    /// Skinned meshes deformed (their palette changed since the frame before).
    pub meshes: usize,
    /// Their vertices.
    pub vertices: usize,
    /// Writes of the palette buffer (0 or 1 on the GPU path, 0 on the CPU path).
    pub palette_uploads: u32,
}

/// One skinned mesh ([`Skins::make`]): its rest vertices on the CPU and the GPU, and its palette.
pub(crate) struct SkinnedMesh {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    tangents: Vec<[f32; 4]>,
    uvs: Vec<[f32; 2]>,
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
    /// The palette matrices it needs (its largest joint plus one).
    joint_count: usize,
    /// Its first matrix in the shared palette.
    offset: usize,
    /// The rest vertices, interleaved as the vertex buffer holds them.
    rest: Buffer,
    /// Joints (`u32` each) and weights, 32 bytes per vertex.
    influences: Buffer,
    /// Its offset and vertex count for the shader.
    params: Buffer,
    /// The bind group of its dispatch, made against the current palette buffer.
    group: Option<BindGroup>,
    /// The centre and radius of its rest bounds.
    bounds: (Vec3, Real),
    /// Its palette changed since it was last skinned.
    dirty: bool,
    /// `params` has an older offset (a mesh before it was removed).
    moved: bool,
}

/// The compute side of the GPU path, made with the first palette: a view that only shows meshes
/// at rest never pays for it.
struct Compute {
    layout: BindLayout,
    pipeline: ComputePipeline,
}

impl Compute {
    fn new(gpu: &Gpu) -> Result<Self> {
        let layout = gpu.create_bind_layout(
            "atlas-render skin",
            &[
                Binding::storage(0, true),
                Binding::storage(1, true),
                Binding::storage(2, true),
                Binding::uniform(3).seen_by(Stages::COMPUTE),
                Binding::storage(4, false),
            ],
        )?;
        let shader = gpu.create_shader("atlas-render skin", SHADER)?;
        let pipeline =
            gpu.create_compute_pipeline("atlas-render skin", &shader, "skin", &[&layout])?;
        Ok(Self { layout, pipeline })
    }
}

/// The skinned meshes of a renderer, by mesh id.
#[derive(Default)]
pub(crate) struct Skins {
    /// Set with [`Skins::set_path`].
    pub(crate) path: SkinPath,
    /// The device refused the compute side: the CPU deforms every mesh.
    refused: bool,
    meshes: BTreeMap<usize, SkinnedMesh>,
    /// Every palette, `MATRIX_FLOATS` floats per matrix, each mesh at its offset.
    palette: Vec<f32>,
    /// The GPU copy of `palette`, and the matrices it holds.
    gpu_palette: Option<(Buffer, usize)>,
    compute: Option<Compute>,
    scratch: Skinned,
    pub(crate) stats: SkinStats,
}

/// The rest vertex floats of `mesh` (position, normal, texture coordinates, tangent).
pub(crate) fn interleave(mesh: &MeshData) -> Vec<f32> {
    mesh.positions
        .iter()
        .zip(&mesh.normals)
        .enumerate()
        .flat_map(|(i, (p, n))| {
            let uv = mesh.uvs.get(i).copied().unwrap_or([0.0, 0.0]);
            let t = mesh.tangents.get(i).copied().unwrap_or([0.0; 4]);
            [
                p[0], p[1], p[2], n[0], n[1], n[2], uv[0], uv[1], t[0], t[1], t[2], t[3],
            ]
        })
        .collect()
}

/// The uniform block of a dispatch: the first matrix of the mesh and its vertices.
fn params(offset: usize, count: u32) -> Vec<u8> {
    [u32::try_from(offset).unwrap_or(u32::MAX), count, 0, 0]
        .iter()
        .flat_map(|v| v.to_ne_bytes())
        .collect()
}

/// The sphere around every point the blended vertices can reach: each matrix moves the rest
/// sphere `(centre, radius)` to a sphere whose radius is scaled by the matrix's Frobenius norm
/// (at least its largest stretch), and a blend of points lies in the hull of those spheres.
fn skinned_bounds(palette: &[[f32; 16]], (centre, radius): (Vec3, Real)) -> (Vec3, Real) {
    let moved: Vec<(Vec3, Real)> = palette
        .iter()
        .map(|m| {
            let m = m.map(Real::from);
            let c = Vec3::new(
                m[0] * centre.x + m[4] * centre.y + m[8] * centre.z + m[12],
                m[1] * centre.x + m[5] * centre.y + m[9] * centre.z + m[13],
                m[2] * centre.x + m[6] * centre.y + m[10] * centre.z + m[14],
            );
            let norm = [0, 1, 2, 4, 5, 6, 8, 9, 10]
                .iter()
                .map(|i| m[*i] * m[*i])
                .sum::<Real>()
                .sqrt();
            (c, radius * norm)
        })
        .collect();
    if moved.is_empty() {
        return (centre, radius);
    }
    #[expect(clippy::cast_precision_loss, reason = "a palette has few matrices")]
    let mid = moved.iter().fold(Vec3::ZERO, |s, (c, _)| s + *c) / moved.len() as Real;
    let reach = moved
        .iter()
        .map(|(c, r)| (*c - mid).length() + r)
        .fold(0.0, Real::max);
    (mid, reach)
}

impl Skins {
    /// Deforms on `path` from now on; on the CPU when the device refused the compute side.
    pub(crate) fn set_path(&mut self, path: SkinPath) {
        self.path = if self.refused { SkinPath::Cpu } else { path };
    }

    /// The skinned side of `mesh` (validated) on the GPU, for [`Skins::add`]; `None` without a
    /// skin.
    pub(crate) fn make(
        &self,
        gpu: &Gpu,
        mesh: &MeshData,
        bounds: (Vec3, Real),
    ) -> Option<SkinnedMesh> {
        let skin = mesh.skin.as_ref()?;
        let offset = self.palette.len() / MATRIX_FLOATS;
        let influences: Vec<u8> = skin
            .joints
            .iter()
            .zip(&skin.weights)
            .flat_map(|(j, w)| {
                let joints = j.map(|j| u32::from(j).to_ne_bytes());
                let weights = w.map(f32::to_ne_bytes);
                joints.into_iter().chain(weights).flatten()
            })
            .collect();
        let count = u32::try_from(mesh.positions.len()).unwrap_or(u32::MAX);
        let params = params(offset, count);
        Some(SkinnedMesh {
            positions: mesh.positions.clone(),
            normals: mesh.normals.clone(),
            tangents: mesh.tangents.clone(),
            uvs: mesh.uvs.clone(),
            joints: skin.joints.clone(),
            weights: skin.weights.clone(),
            joint_count: skin.joint_count().max(1),
            offset,
            rest: gpu.create_buffer_with(
                "skin rest",
                BufferUsage::STORAGE,
                &bytes(&interleave(mesh)),
            ),
            influences: gpu.create_buffer_with(
                "skin influences",
                BufferUsage::STORAGE,
                &influences,
            ),
            params: gpu.create_buffer_with("skin params", BufferUsage::UNIFORM, &params),
            group: None,
            bounds,
            dirty: false,
            moved: false,
        })
    }

    /// Keeps `mesh` as the skinned mesh `id`, in the bind pose until a palette is set.
    pub(crate) fn add(&mut self, id: usize, mesh: SkinnedMesh) {
        for _ in 0..mesh.joint_count {
            self.palette.extend_from_slice(&atlas_anim::IDENTITY_MATRIX);
        }
        self.meshes.insert(id, mesh);
    }

    /// Forgets mesh `id` and closes the gap its palette leaves; nothing for one without a skin.
    pub(crate) fn remove(&mut self, id: usize) {
        let Some(gone) = self.meshes.remove(&id) else {
            return;
        };
        let start = gone.offset * MATRIX_FLOATS;
        self.palette
            .drain(start..start + gone.joint_count * MATRIX_FLOATS);
        for mesh in self.meshes.values_mut().filter(|m| m.offset > gone.offset) {
            mesh.offset -= gone.joint_count;
            // Its vertices stay as they are; the next palette is read from the new place.
            mesh.moved = true;
        }
    }

    /// Whether the compute pipeline was made.
    #[cfg(test)]
    pub(crate) fn has_pipeline(&self) -> bool {
        self.compute.is_some()
    }

    /// The matrices of every palette.
    #[cfg(test)]
    pub(crate) fn matrices(&self) -> usize {
        self.palette.len() / MATRIX_FLOATS
    }

    /// Whether `id` is a skinned mesh.
    pub(crate) fn has(&self, id: usize) -> bool {
        self.meshes.contains_key(&id)
    }

    /// Sets the palette of skinned mesh `id` and returns the sphere its vertices can reach.
    ///
    /// # Errors
    /// `ATL-RENDER-0001` when `id` is not skinned, the palette is shorter than its joints need
    /// or holds a value that is not finite.
    pub(crate) fn set_palette(&mut self, id: usize, palette: &[[f32; 16]]) -> Result<(Vec3, Real)> {
        let invalid = |reason: String| err!(INVALID_MESH, reason = reason);
        let mesh = self
            .meshes
            .get_mut(&id)
            .ok_or_else(|| invalid(format!("mesh {id} has no skin to set a palette for")))?;
        if palette.len() < mesh.joint_count {
            return Err(invalid(format!(
                "mesh {id} names {} joints, but the palette has {} matrices",
                mesh.joint_count,
                palette.len()
            )));
        }
        if !palette.iter().flatten().all(|v| v.is_finite()) {
            return Err(invalid(format!(
                "a palette value of mesh {id} is not finite"
            )));
        }
        let start = mesh.offset * MATRIX_FLOATS;
        let used = &palette[..mesh.joint_count];
        if let Some(slots) = self
            .palette
            .get_mut(start..start + used.len() * MATRIX_FLOATS)
        {
            // The same palette again (a presenter sets it every frame) skins nothing.
            for (slot, value) in slots.iter_mut().zip(used.iter().flatten()) {
                if slot.to_bits() != value.to_bits() {
                    *slot = *value;
                    mesh.dirty = true;
                }
            }
        }
        Ok(skinned_bounds(used, mesh.bounds))
    }

    /// Deforms the meshes whose palette changed: on the CPU path into `vertices(id)` now; on
    /// the GPU path the palette is uploaded and the bind groups made, the dispatches recorded by
    /// [`Skins::dispatch`].
    pub(crate) fn prepare<'v>(
        &mut self,
        gpu: &Gpu,
        vertices: &dyn Fn(usize) -> Option<&'v Buffer>,
        off: &mut PassesOff,
    ) -> Result<()> {
        self.stats = SkinStats::default();
        let dirty = self.meshes.values().filter(|m| m.dirty);
        let (count, vertex_total) = dirty.fold((0, 0), |(c, v), m| (c + 1, v + m.positions.len()));
        if count == 0 {
            return Ok(());
        }
        self.stats.meshes = count;
        self.stats.vertices = vertex_total;
        // Made with the first palette: a mesh at rest needs no pipeline. One the device refuses
        // leaves the CPU path, from this frame on.
        if self.path == SkinPath::Gpu && self.compute.is_none() && !self.refused {
            self.compute = off.optional("the skinning on the GPU", Compute::new(gpu))?;
            self.refused = self.compute.is_none();
            self.set_path(self.path);
        }
        match self.path {
            SkinPath::Cpu => self.skin_on_cpu(gpu, vertices),
            SkinPath::Gpu => self.upload_palette(gpu, vertices),
        }
    }

    fn skin_on_cpu<'v>(
        &mut self,
        gpu: &Gpu,
        vertices: &dyn Fn(usize) -> Option<&'v Buffer>,
    ) -> Result<()> {
        let mut floats = Vec::new();
        for (id, mesh) in self.meshes.iter_mut().filter(|(_, m)| m.dirty) {
            let start = mesh.offset * MATRIX_FLOATS;
            let palette: Vec<[f32; 16]> = self
                .palette
                .get(start..start + mesh.joint_count * MATRIX_FLOATS)
                .unwrap_or(&[])
                .chunks_exact(MATRIX_FLOATS)
                .map(|m| std::array::from_fn(|i| m[i]))
                .collect();
            let source = SkinVertices {
                positions: &mesh.positions,
                normals: &mesh.normals,
                tangents: &mesh.tangents,
                joints: &mesh.joints,
                weights: &mesh.weights,
            };
            skin(&source, &palette, &mut self.scratch)?;
            floats.clear();
            let out = &self.scratch;
            for (i, (p, n)) in out.positions.iter().zip(&out.normals).enumerate() {
                let uv = mesh.uvs.get(i).copied().unwrap_or([0.0, 0.0]);
                let t = out.tangents.get(i).copied().unwrap_or([0.0; 4]);
                floats.extend_from_slice(&[
                    p[0], p[1], p[2], n[0], n[1], n[2], uv[0], uv[1], t[0], t[1], t[2], t[3],
                ]);
            }
            if let Some(buffer) = vertices(*id) {
                gpu.write_buffer(buffer, 0, &bytes(&floats));
            }
            mesh.dirty = false;
        }
        Ok(())
    }

    fn upload_palette<'v>(
        &mut self,
        gpu: &Gpu,
        vertices: &dyn Fn(usize) -> Option<&'v Buffer>,
    ) -> Result<()> {
        let matrices = self.palette.len() / MATRIX_FLOATS;
        let fits = self
            .gpu_palette
            .as_ref()
            .is_some_and(|(_, n)| *n >= matrices);
        if !fits {
            let capacity = matrices.next_power_of_two();
            let mut data = self.palette.clone();
            data.resize(capacity * MATRIX_FLOATS, 0.0);
            self.gpu_palette = Some((
                gpu.create_buffer_with("skin palette", BufferUsage::STORAGE, &bytes(&data)),
                capacity,
            ));
            // Every bind group named the old buffer.
            for mesh in self.meshes.values_mut() {
                mesh.group = None;
            }
        } else if let Some((buffer, _)) = &self.gpu_palette {
            gpu.write_buffer(buffer, 0, &bytes(&self.palette));
        }
        self.stats.palette_uploads = 1;
        let (Some((palette, _)), Some(compute)) = (&self.gpu_palette, &self.compute) else {
            return Ok(());
        };
        for (id, mesh) in self.meshes.iter_mut().filter(|(_, m)| m.dirty) {
            if std::mem::take(&mut mesh.moved) {
                let count = u32::try_from(mesh.positions.len()).unwrap_or(u32::MAX);
                gpu.write_buffer(&mesh.params, 0, &params(mesh.offset, count));
            }
            if mesh.group.is_some() {
                continue;
            }
            let Some(output) = vertices(*id) else {
                continue;
            };
            mesh.group = Some(gpu.create_bind_group_for(
                &compute.layout,
                &[
                    Resource::Buffer(&mesh.rest),
                    Resource::Buffer(&mesh.influences),
                    Resource::Buffer(palette),
                    Resource::Buffer(&mesh.params),
                    Resource::Buffer(output),
                ],
            )?);
        }
        Ok(())
    }

    /// Records the dispatches of the meshes [`Skins::prepare`] left to the GPU path, before the
    /// frame's passes read their vertices.
    pub(crate) fn dispatch(&mut self, frame: &mut Frame) {
        let Some(compute) = &self.compute else {
            return;
        };
        if self.path != SkinPath::Gpu || !self.meshes.values().any(|m| m.dirty) {
            return;
        }
        let mut pass = frame.compute_pass();
        pass.set_pipeline(&compute.pipeline);
        for mesh in self.meshes.values_mut().filter(|m| m.dirty) {
            if let Some(group) = &mesh.group {
                pass.set_bind_group(0, group);
                let count = u32::try_from(mesh.positions.len()).unwrap_or(u32::MAX);
                pass.dispatch(count.div_ceil(WORKGROUP), 1, 1);
                mesh.dirty = false;
            }
        }
    }
}
