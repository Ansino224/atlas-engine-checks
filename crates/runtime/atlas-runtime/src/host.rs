//! `SimHost`: one engine simulation (`atlas_sim::Simulation`) behind the runtime's
//! [`Simulation`] trait, so every host (an `App` through [`SimModule`](crate::SimModule), the
//! simulation thread [`SimThread`](crate::SimThread), the runner, the Studio later) drives it the
//! same way: one fixed step per call, then the extract step.

use std::collections::{BTreeMap, BTreeSet};

use atlas_camera::{CameraState, Lens, ViewFit};
use atlas_core::{AtlasError, Result};
use atlas_math::Real;

use crate::{Extract, Simulation, Snapshot, SnapshotItem, SnapshotStack, WorldExtract};

/// The field of view given with an orthographic lens, which draws without one.
const ORTHO_FOV_Y: Real = std::f64::consts::FRAC_PI_3 as Real; // fixed: the default view of the runtime
/// The nearest plane the renderer is given.
const MIN_NEAR: Real = 1e-3; // fixed: a perspective near plane must be above 0

/// The camera the runtime draws through, a resource of the simulation: the camera system of a
/// project run sets it every tick (`None` while the scene has no camera). Without it, or while
/// it is `None`, the extract step's own camera is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ActiveCamera(pub Option<CameraState>);

/// The camera stack the runtime draws this tick, a resource of the simulation beside
/// [`ActiveCamera`]: the camera system sets it every tick (`None` while no camera has a
/// `CameraLayer`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ActiveStack {
    /// The cameras; the layers of the items are filled at the extract step.
    pub(crate) stack: SnapshotStack,
    /// The layers of the entities that name theirs, by [`entity_key`](crate::entity_key).
    pub(crate) layers: BTreeMap<u64, u32>,
    /// The key of the layered camera that took the place of the main one (`None`: there is one).
    pub(crate) base: Option<u64>,
}

/// The cameras a cut moved this tick (a teleport of what carries them), a resource of the
/// simulation beside [`ActiveCamera`]: the camera system sets it every tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct CutCameras {
    /// The key of the main camera.
    pub(crate) live: Option<u64>,
    /// The keys of the cameras that were moved.
    pub(crate) keys: BTreeSet<u64>,
}

/// The renderer's camera for a camera state: position, rotation and the lens, perspective or
/// orthographic.
#[must_use]
pub fn render_camera(state: &CameraState) -> atlas_render::Camera {
    let (fov_y, near, far, ortho_height) = match state.lens {
        Lens::Perspective { fov_y, near, far } => (fov_y, near, far, None),
        Lens::Orthographic { height, near, far } => (ORTHO_FOV_Y, near, far, Some(height)),
    };
    atlas_render::Camera {
        position: state.position,
        rotation: state.rotation,
        fov_y,
        near: near.max(MIN_NEAR),
        far,
        ortho_height,
    }
}

/// An `atlas_sim::Simulation` and its extract step, driven by a host. A step at a rate other than
/// the simulation's own is refused, so a host and its simulation can never tick at two rates.
pub struct SimHost<E = WorldExtract> {
    sim: atlas_sim::Simulation,
    extract: E,
}

impl<E: Extract> SimHost<E> {
    /// A host of `sim` that extracts with `extract`. Transform propagation belongs in `sim`
    /// as a system (`atlas_scene::add_propagation`), so the world matrices are current at the
    /// end of every tick.
    #[must_use]
    pub fn new(sim: atlas_sim::Simulation, extract: E) -> Self {
        Self { sim, extract }
    }

    /// The simulation.
    #[must_use]
    pub fn sim(&self) -> &atlas_sim::Simulation {
        &self.sim
    }

    /// The simulation, to change its world, systems or clock between ticks.
    pub fn sim_mut(&mut self) -> &mut atlas_sim::Simulation {
        &mut self.sim
    }

    /// Gives the simulation back.
    #[must_use]
    pub fn into_inner(self) -> atlas_sim::Simulation {
        self.sim
    }
}

impl<E: Extract> Simulation for SimHost<E> {
    /// Runs one tick of the simulation.
    ///
    /// # Errors
    /// `InvalidArgument` if `dt` is not the simulation's step (the host runs at another rate);
    /// nothing runs then. Otherwise the error of a system, as `atlas_sim::Simulation::step`.
    fn step(&mut self, dt: f64) -> Result<()> {
        let own = self.sim.step_seconds();
        if (dt - own).abs() > own * 1e-9 {
            return Err(AtlasError::InvalidArgument(format!(
                "the host steps {dt} s but the simulation's rate is one step of {own} s: \
                 give both the same rate"
            )));
        }
        atlas_profile::zone!("runtime.step", self.sim.step())
    }

    /// The extract step's snapshot, drawn through the [`ActiveCamera`] when the simulation has
    /// one, and the camera stack over it, with the simulation's [`ViewFit`].
    fn extract(&self) -> Snapshot {
        let mut snapshot = atlas_profile::zone!(
            "runtime.extract",
            self.extract.extract(self.sim.tick(), &self.sim.world)
        );
        if let Some(ActiveCamera(Some(state))) = self.sim.resources.get::<ActiveCamera>() {
            snapshot.camera = render_camera(state);
        }
        if let Some(fit) = self.sim.resources.get::<ViewFit>() {
            snapshot.fit = *fit;
        }
        if let Some(Some(active)) = self.sim.resources.get::<Option<ActiveStack>>() {
            let mut stack = active.stack.clone();
            let layers_of = |i: &SnapshotItem| active.layers.get(&i.key).copied().unwrap_or(1);
            stack.item_layers = snapshot.items().iter().map(layers_of).collect();
            snapshot.stack = stack;
        }
        if let Some(cut) = self.sim.resources.get::<CutCameras>() {
            let stack = self.sim.resources.get::<Option<ActiveStack>>();
            let base = stack.and_then(|s| s.as_ref()?.base).or(cut.live);
            snapshot.camera_cut = base.is_some_and(|key| cut.keys.contains(&key));
            snapshot.stack_cuts.clone_from(&cut.keys);
        }
        snapshot
    }
}
