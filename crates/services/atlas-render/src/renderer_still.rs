//! The instances of a frame on their way to the GPU, and the things that stay where they are
//! (SCL-2, [`crate::instance_blocks`]): their groups, their buffers and what a frame sends.

use atlas_core::Result;
use atlas_math::Real;
use atlas_rhi::{Buffer, BufferUsage, Gpu, Texture};

use super::{instance_buffer, GpuMesh, Renderer};
use crate::cull::Frustum;
use crate::instance_blocks::{InstanceWrites, BLOCK, OFFSET_BYTES};
use crate::instances::{MeshInfo, View, INSTANCE_BYTES};
use crate::plan::check_items;
use crate::{Camera, CameraStack, DrawItem};

/// The buffers of the still things.
pub(super) struct StillBuffers {
    pub(super) instances: Buffer,
    pub(super) offsets: Buffer,
    /// The blocks they hold.
    capacity: usize,
}

impl StillBuffers {
    /// Buffers for `capacity` blocks, and the zero offset of everything else.
    pub(super) fn new(gpu: &Gpu, capacity: usize) -> Self {
        let instances = vec![0; capacity * BLOCK * INSTANCE_BYTES];
        let offsets = vec![0; (capacity + 1) * OFFSET_BYTES];
        Self {
            instances: gpu.create_buffer_with("still instances", BufferUsage::VERTEX, &instances),
            offsets: gpu.create_buffer_with("block offsets", BufferUsage::STORAGE, &offsets),
            capacity,
        }
    }
}

/// What the instance runs need of a mesh.
fn mesh_info(mesh: &GpuMesh) -> MeshInfo {
    MeshInfo {
        double_sided: mesh.double_sided,
        alpha: mesh.alpha,
        centre: mesh.centre,
        radius: mesh.radius,
    }
}

impl Renderer {
    /// Gives the group `key` these things that stay where they are, in place of those it had:
    /// every frame from now on draws them with its own items, in every view, and sends nothing
    /// for them while they do not change, however the camera moves. `layers` are theirs, a bit
    /// each, as in [`CameraStack::item_layers`]; one past the end is on layer 0. Removing an
    /// object takes out the groups that draw with it.
    ///
    /// # Errors
    /// `ATL-RENDER-0003`, `ATL-RENDER-0011` or `ATL-RENDER-0015` for an item that names an
    /// unknown object: the group keeps what it had. An error of the graphics layer.
    pub fn set_still(
        &mut self,
        gpu: &Gpu,
        key: u64,
        items: &[DrawItem],
        layers: &[u32],
    ) -> Result<()> {
        check_items(items, &self.meshes, &self.textures, self.materials.all())?;
        let (meshes, skins) = (&self.meshes, &self.skins);
        // The palette of a skinned mesh moves its bounds.
        let info = |id: usize| meshes.get(id).filter(|_| !skins.has(id)).map(mesh_info);
        self.batch.still.set(key, items, layers, &info);
        let capacity = self.batch.still.capacity();
        if capacity != self.still.capacity {
            self.still = StillBuffers::new(gpu, capacity);
            let buffers = (&self.globals, &self.still.offsets);
            self.shadow_map.rebind(gpu, buffers)?;
            self.prepass.rebind(gpu, buffers)?;
            self.rebind_textures(gpu)?;
        }
        Ok(())
    }

    /// Takes the group `key` of still things out; `false` when there is none.
    pub fn remove_still(&mut self, key: u64) -> bool {
        self.batch.still.remove(key)
    }

    /// Whether the group `key` of still things is drawn.
    #[must_use]
    pub fn has_still(&self, key: u64) -> bool {
        self.batch.still.has(key)
    }

    /// What the last frame sent for its instances, its views and its stack of cameras included.
    #[must_use]
    pub fn last_writes(&self) -> InstanceWrites {
        self.writes[1]
    }

    /// Checks `items` and builds their camera-relative instance runs: the items on none of the
    /// `mask`'s layers are dropped, and so are those outside the camera's view of `target`,
    /// or kept for the shadow map only with `casters` while the sun's shadow is on.
    pub(super) fn build_instances(
        &mut self,
        target: &Texture,
        camera: &Camera,
        items: &[DrawItem],
        (stack, mask, casters): (&CameraStack<'_>, u32, bool),
    ) -> Result<()> {
        for of in [items, self.batch.still.samples()] {
            check_items(of, &self.meshes, &self.textures, self.materials.all())?;
        }
        let meshes = &self.meshes;
        let info = |mesh: usize| meshes.get(mesh).map_or(MeshInfo::UNKNOWN, mesh_info);
        let aspect = (f64::from(target.width()) / f64::from(target.height().max(1))) as Real;
        let frustum = Frustum::new(camera, aspect);
        let view = View {
            camera: camera.position,
            frustum: frustum.as_ref(),
            keep_casters: casters
                && self.shadow_map.works()
                && self.sun_shadow.is_some_and(|s| s.is_usable()),
            layers: (mask != u32::MAX).then_some((stack, mask)),
        };
        self.batch.build(items, view, &info);
        self.check_view_reads()
    }

    /// Sends the instances of the frame built last, and what changed of the still ones.
    pub(super) fn upload_instances(&mut self, gpu: &Gpu) {
        let all = self.batch.bytes();
        let count = u64::try_from(all.len() / INSTANCE_BYTES).unwrap_or(0);
        if count > self.instance_capacity {
            self.instance_capacity = count.next_power_of_two();
            self.instances = instance_buffer(gpu, self.instance_capacity);
        }
        if !all.is_empty() {
            gpu.write_buffer(&self.instances, 0, all);
        }
        let sent = self.batch.writes();
        let writes = &mut self.writes[0];
        writes.instances += sent.instances;
        writes.bytes += sent.bytes;
        let to = &self.still;
        self.batch.still.send(|at, bytes| {
            gpu.write_buffer(&to.instances, at as u64, bytes);
        });
        gpu.write_buffer(&to.offsets, 0, self.batch.offsets());
    }
}
