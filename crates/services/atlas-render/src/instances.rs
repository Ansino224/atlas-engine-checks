//! Draw items as GPU instance data: camera-relative model matrices, colours and normal
//! matrices, grouped into runs that share a mesh, a texture and a facing. Items of a blended
//! mesh are runs of one, after the others, farthest first.
//!
//! A frame's instances are built into one [`Instances`] value the renderer keeps: the items
//! outside the camera's view are dropped first ([`crate::cull`]), an index list is sorted by the
//! run key, and the bytes are written once, in run order, into a buffer reused every frame
//! (audit 2026-11-28, O1 and O13). A static scene's frame allocates nothing once the buffers have
//! grown to it. The things handed over as still are not among them: their runs are ranges of the
//! buffer of [`crate::instance_blocks`].

use atlas_math::{Mat4, Real, ToGpu, Vec3};

use crate::cull::{item_sphere, Frustum};
use crate::instance_blocks::{Bucket, InstanceBlocks, InstanceWrites, Piece};
use crate::{AlphaMode, CameraStack};

/// One mesh instance to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawItem {
    /// Mesh id returned by [`crate::Renderer::add_mesh`].
    pub mesh: usize,
    /// World matrix (`f64`, any affine matrix: shear from a non-uniform parent scale is kept;
    /// made camera-relative before reaching the GPU).
    pub matrix: Mat4,
    /// Linear RGBA colour multiplied with the texture and the lighting.
    pub color: [f32; 4],
    /// Texture id returned by [`crate::Renderer::add_texture`], or `None` for a plain colour.
    /// With a material it replaces the material's base-colour texture.
    pub texture: Option<usize>,
    /// Material id returned by [`crate::Renderer::add_material`]: the item is shaded with the
    /// standard PBR model (base colour times `color`). `None` draws it with the plain lit model,
    /// exactly as before materials existed.
    pub material: Option<usize>,
}

/// Floats of one instance: model matrix (16), colour (4) and normal matrix (3 columns of 4).
// fixed: GPU instance layout
pub(crate) const INSTANCE_FLOATS: usize = 32;
/// Bytes of one instance.
// fixed: GPU instance layout
pub(crate) const INSTANCE_BYTES: usize = INSTANCE_FLOATS * 4;

/// Which faces a run draws, and so which pipeline draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Facing {
    /// A single-sided mesh under a transform that keeps its winding: back faces are culled.
    Front,
    /// A single-sided mesh under a mirroring transform (negative determinant): its winding is
    /// reversed on screen, so front faces are culled.
    Mirrored,
    /// A double-sided mesh: nothing is culled.
    Both,
}

/// What the runs need to know of a mesh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MeshInfo {
    /// Drawn from both sides.
    pub(crate) double_sided: bool,
    /// Its alpha mode.
    pub(crate) alpha: AlphaMode,
    /// The centre of its bounds in its own frame: where a blended item is sorted from, and the
    /// centre of its bounding sphere.
    pub(crate) centre: Vec3,
    /// The distance from the centre to its farthest vertex: the radius of its bounding sphere.
    pub(crate) radius: Real,
}

impl MeshInfo {
    /// What an unknown mesh id is taken as (the checks refuse one before a frame is built).
    pub(crate) const UNKNOWN: Self = Self {
        double_sided: false,
        alpha: AlphaMode::Opaque,
        centre: Vec3::ZERO,
        radius: 0.0,
    };
}

/// Instances of one mesh drawn with one texture and one facing: a range of the instance buffer,
/// or of the buffer of the still ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Run {
    pub(crate) facing: Facing,
    /// Drawn blended, after the opaque runs, without writing depth.
    pub(crate) blend: bool,
    /// Outside the camera's view: drawn into the sun's shadow map only.
    pub(crate) shadow_only: bool,
    /// In the buffer of the blocks ([`InstanceBlocks`]).
    pub(crate) still: bool,
    pub(crate) mesh: usize,
    pub(crate) texture: Option<usize>,
    pub(crate) material: Option<usize>,
    /// The index of its first instance in the buffer.
    pub(crate) first: u32,
    /// Number of instances in the run.
    pub(crate) count: u32,
}

/// The run key of an opaque or masked item, then its index (the sort keeps the input order
/// inside a run): shadow-only runs after the drawn ones, then facing, mesh, texture, material.
type Key = (bool, Facing, usize, Option<usize>, Option<usize>, usize);

/// What the camera does to the items of a frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct View<'a> {
    /// The camera position: instance data is relative to it.
    pub(crate) camera: Vec3,
    /// The camera's view; `None` keeps every item.
    pub(crate) frustum: Option<&'a Frustum>,
    /// Keep the opaque and masked items outside the view as shadow-only runs (the sun's shadow
    /// is on: a caster outside the view can shade what is in it).
    pub(crate) keep_casters: bool,
    /// The layers of the items and the mask drawn: an item on none of the mask's layers is left
    /// out, its shadow too. `None` keeps every item.
    pub(crate) layers: Option<(&'a CameraStack<'a>, u32)>,
}

/// The instance runs and bytes of a frame, kept between frames so their buffers are reused.
#[derive(Debug, Default)]
pub(crate) struct Instances {
    opaque: Vec<Key>,
    blended: Vec<(Real, usize)>,
    runs: Vec<Run>,
    bytes: Vec<u8>,
    /// The things that stay where they are.
    pub(crate) still: InstanceBlocks,
    /// The offsets of their blocks in the last frame built.
    offsets: Vec<u8>,
    /// The layers of the last frame built.
    mask: u32,
    writes: InstanceWrites,
}

impl Run {
    /// What its draws have in common, and that it is not of the camera's view, first.
    fn key(&self) -> (bool, Bucket) {
        let bucket = (self.facing, self.mesh, self.texture, self.material);
        (self.shadow_only, bucket)
    }
}

/// The matrix that maps normals under the linear part with columns `a`, `b`, `c`, and the
/// sign of its determinant (`1` for zero). It is `|det|` times the inverse transpose, built
/// from the cofactors in `Real` (`f64` by default) so a flattened axis needs no inverse: the
/// columns are `sign * (b x c, c x a, a x b)`. Normals stay outward under a mirror. The
/// columns are scaled so the largest entry is 1 before they become `f32`, which keeps tiny and
/// huge scales in range; the shader normalises the result.
fn normal_matrix(a: Vec3, b: Vec3, c: Vec3) -> ([[f32; 3]; 3], f32) {
    let mirrored = is_mirrored(a, b, c);
    let sign: Real = if mirrored { -1.0 } else { 1.0 };
    let columns = [b.cross(c) * sign, c.cross(a) * sign, a.cross(b) * sign];
    let largest = columns
        .iter()
        .map(|v| v.abs().max_element())
        .fold(0.0, Real::max);
    let columns = if largest > 0.0 && largest.is_finite() {
        columns.map(|v| v / largest)
    } else {
        // Every axis is flat or not finite: nothing sensible to light, keep the normals as they
        // are.
        [Vec3::X, Vec3::Y, Vec3::Z]
    };
    let columns = columns.map(|v| v.to_gpu().to_array());
    (columns, if mirrored { -1.0 } else { 1.0 })
}

/// Whether the linear part with columns `a`, `b`, `c` mirrors (a negative determinant).
fn is_mirrored(a: Vec3, b: Vec3, c: Vec3) -> bool {
    a.dot(b.cross(c)) < 0.0
}

/// `matrix` with the camera at `camera` moved to the origin. The subtraction happens in `Real`,
/// so precision is lost only after the value is small.
#[inline]
pub(crate) fn relative(matrix: Mat4, camera: Vec3) -> Mat4 {
    let mut matrix = matrix;
    matrix.w_axis -= camera.extend(0.0);
    matrix
}

/// The facing of a mesh drawn under `matrix`.
#[inline]
pub(crate) fn facing(matrix: &Mat4, info: &MeshInfo) -> Facing {
    if info.double_sided {
        Facing::Both
    } else if is_mirrored(
        matrix.x_axis.truncate(),
        matrix.y_axis.truncate(),
        matrix.z_axis.truncate(),
    ) {
        Facing::Mirrored
    } else {
        Facing::Front
    }
}

/// The instance floats of `item` drawn under the camera-relative `matrix`.
pub(crate) fn instance_floats(
    item: &DrawItem,
    matrix: &Mat4,
    info: &MeshInfo,
) -> [f32; INSTANCE_FLOATS] {
    let (normal, sign) = normal_matrix(
        matrix.x_axis.truncate(),
        matrix.y_axis.truncate(),
        matrix.z_axis.truncate(),
    );
    // The alpha cutoff rides in the w of the second normal-matrix column (0 cuts nothing).
    let cutoff = match info.alpha {
        AlphaMode::Mask { cutoff } => cutoff,
        AlphaMode::Opaque | AlphaMode::Blend => 0.0,
    };
    let mut out = [0.0; INSTANCE_FLOATS];
    out[..16].copy_from_slice(&matrix.to_gpu().to_cols_array());
    out[16..20].copy_from_slice(&item.color);
    for (i, column) in normal.iter().enumerate() {
        let w = match i {
            0 => sign,
            1 => cutoff,
            _ => 0.0,
        };
        out[20 + i * 4..24 + i * 4].copy_from_slice(&[column[0], column[1], column[2], w]);
    }
    out
}

impl Instances {
    /// With the still things in blocks, or, where the vertex stage reads no storage buffer
    /// (`on` is false), drawn with those of the frame.
    pub(crate) fn with_blocks(on: bool) -> Self {
        let mut made = Self::default();
        made.still.set_off(!on);
        made
    }

    /// Builds the runs of `items` seen by `view`: the opaque and masked items grouped by
    /// facing, then mesh, then texture, then material (ascending), in input order inside a run,
    /// the shadow-only ones after them in the same order; then each blended item as a run of its
    /// own, farthest first (by the camera-relative centre of its mesh), ties in input order. An
    /// item whose bounding sphere is outside the view is dropped, or kept as shadow-only when
    /// `view.keep_casters` and it is not blended. The loose ones of the still things come after
    /// `items`; the runs of their blocks in the view stand among the opaque ones, by the same
    /// order. `info` tells what a mesh id needs.
    pub(crate) fn build(
        &mut self,
        items: &[DrawItem],
        view: View<'_>,
        info: &dyn Fn(usize) -> MeshInfo,
    ) {
        self.opaque.clear();
        self.blended.clear();
        let (loose, loose_layers) = self.still.loose();
        // One loop for both, so that it is compiled as one.
        for (part, theirs) in [(items, None), (loose, Some(loose_layers))] {
            let before = if theirs.is_some() { items.len() } else { 0 };
            for (index, item) in part.iter().enumerate() {
                if let Some((stack, mask)) = view.layers {
                    let layers = match theirs {
                        Some(layers) => layers.get(index).copied().unwrap_or(1),
                        None => stack.layers_of(index),
                    };
                    if layers & mask == 0 {
                        continue;
                    }
                }
                let index = before + index;
                let mesh = info(item.mesh);
                let matrix = relative(item.matrix, view.camera);
                let (centre, radius) = item_sphere(&matrix, &mesh);
                let seen = view.frustum.is_none_or(|f| f.sees(centre, radius));
                let blend = mesh.alpha == AlphaMode::Blend;
                if !seen && (blend || !view.keep_casters) {
                    continue;
                }
                if blend {
                    self.blended.push((centre.length_squared(), index));
                } else {
                    let f = facing(&matrix, &mesh);
                    self.opaque
                        .push((!seen, f, item.mesh, item.texture, item.material, index));
                }
            }
        }
        // Every key is unique (it ends with the index), so an unstable sort is the stable one.
        self.opaque.sort_unstable();
        self.blended
            .sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));

        let item_at = |index: usize| match index.checked_sub(items.len()) {
            Some(at) => &loose[at],
            None => &items[index],
        };
        self.runs.clear();
        self.bytes.clear();
        self.bytes
            .reserve((self.opaque.len() + self.blended.len()) * INSTANCE_BYTES);
        let mut written = 0_u32;
        for &(shadow_only, f, mesh, texture, material, index) in &self.opaque {
            let same = self.runs.last_mut().filter(|run| {
                (
                    run.shadow_only,
                    run.facing,
                    run.mesh,
                    run.texture,
                    run.material,
                ) == (shadow_only, f, mesh, texture, material)
            });
            match same {
                Some(run) => run.count += 1,
                None => self.runs.push(Run {
                    facing: f,
                    blend: false,
                    shadow_only,
                    still: false,
                    mesh,
                    texture,
                    material,
                    first: written,
                    count: 1,
                }),
            }
            write(&mut self.bytes, item_at(index), view.camera, &info(mesh));
            written = written.saturating_add(1);
        }
        self.mask = view.layers.map_or(u32::MAX, |(_, mask)| mask);
        still_runs(&self.still, &view, self.mask, &mut self.runs);
        for &(_, index) in &self.blended {
            let item = item_at(index);
            let mesh = info(item.mesh);
            self.runs.push(Run {
                facing: facing(&relative(item.matrix, view.camera), &mesh),
                blend: true,
                shadow_only: false,
                still: false,
                mesh: item.mesh,
                texture: item.texture,
                material: item.material,
                first: written,
                count: 1,
            });
            write(&mut self.bytes, item, view.camera, &mesh);
            written = written.saturating_add(1);
        }
        self.still.offsets(view.camera, &mut self.offsets);
        let still = self.still.waiting();
        self.writes = InstanceWrites {
            instances: self.bytes.len() / INSTANCE_BYTES + still.instances,
            bytes: self.bytes.len() + still.bytes + self.offsets.len(),
        };
    }

    /// What the last frame built sends to the GPU for its instances.
    pub(crate) fn writes(&self) -> InstanceWrites {
        self.writes
    }

    /// The offsets of the blocks from the camera of the last frame built.
    pub(crate) fn offsets(&self) -> &[u8] {
        &self.offsets
    }

    /// The layers the last frame built drew.
    pub(crate) fn mask(&self) -> u32 {
        self.mask
    }

    /// Whether the last frame built has something that casts a shadow.
    pub(crate) fn casts(&self) -> bool {
        self.runs.iter().any(|run| !run.blend) || self.still.any(self.mask)
    }

    /// The runs of the last frame built, in buffer order.
    pub(crate) fn runs(&self) -> &[Run] {
        &self.runs
    }

    /// The instance bytes of the last frame built, as the GPU instance buffer holds them.
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The draw calls and the instances the camera draws (shadow-only runs are not counted); the
    /// renderers count with [`crate::plan::FrameStats::of_runs`].
    #[cfg(test)]
    pub(crate) fn stats(&self) -> (usize, usize) {
        self.runs
            .iter()
            .filter(|run| !run.shadow_only)
            .fold((0, 0), |(calls, count), run| {
                (calls + 1, count + run.count as usize)
            })
    }

    /// The camera-relative model matrix of every instance of `run`, which is not a still one.
    pub(crate) fn matrices<'s>(&'s self, run: &Run) -> impl Iterator<Item = Mat4> + 's {
        let start = run.first as usize * INSTANCE_BYTES;
        let end = start + run.count as usize * INSTANCE_BYTES;
        self.bytes
            .get(start..end)
            .unwrap_or(&[])
            .chunks_exact(INSTANCE_BYTES)
            .map(|instance| {
                let mut cols: [Real; 16] = [0.0; 16];
                for (col, b) in cols.iter_mut().zip(instance.chunks_exact(4)) {
                    *col = Real::from(f32::from_ne_bytes([b[0], b[1], b[2], b[3]]));
                }
                Mat4::from_cols_array(&cols)
            })
    }

    /// The floats of the instances of `run`.
    #[cfg(test)]
    pub(crate) fn floats(&self, run: &Run) -> Vec<f32> {
        let start = run.first as usize * INSTANCE_BYTES;
        let end = start + run.count as usize * INSTANCE_BYTES;
        self.bytes[start..end]
            .chunks_exact(4)
            .map(|b| f32::from_ne_bytes([b[0], b[1], b[2], b[3]]))
            .collect()
    }
}

/// Puts the runs of the blocks `view` sees among the opaque `runs`: the shadow-only ones stay
/// last, and what is drawn alike is together.
fn still_runs(still: &InstanceBlocks, view: &View<'_>, mask: u32, runs: &mut Vec<Run>) {
    let moving = runs.len();
    let at = |anchor: Vec3, centre: Vec3| (anchor - view.camera) + centre;
    let sees = |anchor, (centre, radius)| {
        view.frustum
            .is_none_or(|f| f.sees(at(anchor, centre), radius))
    };
    let holds = |anchor, (centre, radius)| {
        view.frustum
            .is_none_or(|f| f.holds(at(anchor, centre), radius))
    };
    still.walk(mask, &sees, &holds, &mut |piece: Piece| {
        let (facing, mesh, texture, material) = piece.bucket;
        let run = Run {
            facing,
            blend: false,
            shadow_only: false,
            still: true,
            mesh,
            texture,
            material,
            first: piece.first,
            count: piece.count,
        };
        let last = runs.get_mut(moving..).and_then(<[Run]>::last_mut);
        match last.filter(|l| l.key() == run.key() && l.first + l.count == run.first) {
            Some(last) => last.count += run.count,
            None => runs.push(run),
        }
    });
    if runs.len() > moving {
        runs.sort_by_key(Run::key);
    }
}

/// The runs of `items` seen from `camera` with nothing culled, each with its floats.
#[cfg(test)]
pub(crate) fn runs_of(
    items: &[DrawItem],
    camera: Vec3,
    info: &dyn Fn(usize) -> MeshInfo,
) -> Vec<(Run, Vec<f32>)> {
    let mut batch = Instances::default();
    let view = View {
        camera,
        frustum: None,
        keep_casters: false,
        layers: None,
    };
    batch.build(items, view, info);
    batch
        .runs()
        .iter()
        .map(|run| (*run, batch.floats(run)))
        .collect()
}

/// Appends the instance bytes of `item` seen from `camera` to `bytes`.
pub(crate) fn write(bytes: &mut Vec<u8>, item: &DrawItem, camera: Vec3, info: &MeshInfo) {
    let floats = instance_floats(item, &relative(item.matrix, camera), info);
    let mut out = [0_u8; INSTANCE_BYTES];
    for (slot, value) in out.chunks_exact_mut(4).zip(floats) {
        slot.copy_from_slice(&value.to_ne_bytes());
    }
    bytes.extend_from_slice(&out);
}
