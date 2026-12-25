//! The loaded town as something to draw: every piece with a look is a cube of its size and
//! colour, placed by the world matrix that the hierarchy pass gives it. The camera orbits.

use atlas_core::Result;
use atlas_ecs::{Entity, JobSystem, World};
#[cfg(feature = "window")]
use atlas_render::MeshData;
use atlas_render::{Camera, Light};
use atlas_runtime::{Extract, Renderable, SimHost, Simulation as Drawable, Snapshot, WorldExtract};
#[cfg(test)]
use atlas_sim::Simulation;

use crate::load::{build, Look, HOUSE, RATE_HZ, TOWN};
use atlas_math::Vec3;

/// Colour of the background (linear).
const CLEAR: [f64; 4] = [0.02, 0.025, 0.04, 1.0]; // fixed: the look of the example
/// The camera turns about the town at this rate, radians per second (a turn in about two
/// minutes).
const ORBIT_RATE: f64 = 0.05; // fixed: the pace of the camera
/// Distance of the camera from the centre of the town on the ground, metres. With a 60 degree
/// field of view it keeps the whole grid (a sphere of about 60 m) in view.
const ORBIT_RADIUS: f64 = 120.0; // fixed: keeps the grid in view at the field of view of the camera
/// Height of the camera above the ground, metres.
const ORBIT_HEIGHT: f64 = 55.0; // fixed: the look of the example

/// The extract step of the town: the world with the camera on its orbit at the tick.
#[derive(Clone, Debug)]
pub struct Orbit(WorldExtract);

impl Extract for Orbit {
    fn extract(&self, tick: u64, world: &World, jobs: &JobSystem) -> Snapshot {
        let mut view = self.0.extract(tick, world, jobs);
        view.camera = orbit(tick);
        view
    }
}

/// The simulation of the town with the components that make it drawable, driven through
/// [`SimHost`] like every engine simulation.
pub struct TownSim {
    host: SimHost<Orbit>,
    sizes: Vec<[f64; 3]>,
}

impl TownSim {
    /// Loads the town on `threads` workers and makes every piece with a look drawable.
    ///
    /// # Errors
    /// If loading fails.
    pub fn new(threads: usize) -> Result<Self> {
        let mut sim = build(TOWN, HOUSE, threads)?;
        let sizes = make_drawable(&mut sim.world);
        let light = Light {
            direction: Vec3::new(-0.4, -1.0, -0.6),
            ambient: 0.3,
        };
        Ok(Self {
            host: SimHost::new(sim, Orbit(WorldExtract::new(orbit(0), light, CLEAR))),
            sizes,
        })
    }

    /// The size (metres) of each mesh the town draws: one mesh per size of piece, in the order
    /// of the `mesh` ids the drawable pieces carry; only the tests read it.
    #[cfg(test)]
    #[must_use]
    pub fn mesh_sizes(&self) -> &[[f64; 3]] {
        &self.sizes
    }

    /// The meshes to upload, one cube per size of piece.
    #[cfg(feature = "window")]
    #[must_use]
    pub fn meshes(&self) -> Vec<MeshData> {
        self.sizes
            .iter()
            .map(|s| MeshData::cuboid([half(s[0]), half(s[1]), half(s[2])]))
            .collect()
    }

    /// The simulation.
    #[cfg(test)]
    #[must_use]
    pub fn sim(&self) -> &Simulation {
        self.host.sim()
    }
}

/// Half of a size in metres, as the GPU mesh takes it.
#[cfg(feature = "window")]
#[expect(
    clippy::cast_possible_truncation,
    reason = "the GPU takes f32; sizes are a few metres"
)]
fn half(metres: f64) -> f32 {
    (metres * 0.5) as f32
}

/// The camera at tick `tick`: on a circle about the centre of the town, looking at it.
fn orbit(tick: u64) -> Camera {
    let angle = tick as f64 / f64::from(RATE_HZ) * ORBIT_RATE;
    Camera::looking_at(
        Vec3::new(
            angle.sin() * ORBIT_RADIUS,
            ORBIT_HEIGHT,
            angle.cos() * ORBIT_RADIUS,
        ),
        Vec3::ZERO,
        Vec3::Y,
    )
}

/// Gives every piece with a look a mesh (one per distinct size) and a colour; returns the sizes.
fn make_drawable(world: &mut World) -> Vec<[f64; 3]> {
    let pieces: Vec<(Entity, Look)> = world
        .iter_entities()
        .filter_map(|e| world.get::<Look>(e).map(|look| (e, look.clone())))
        .collect();
    let mut sizes: Vec<[f64; 3]> = Vec::new();
    for (entity, look) in pieces {
        let size = [look.sx, look.sy, look.sz];
        let known = sizes
            .iter()
            .position(|s| s.map(f64::to_bits) == size.map(f64::to_bits));
        let mesh = if let Some(index) = known {
            index
        } else {
            sizes.push(size);
            sizes.len() - 1
        };
        world.insert(
            entity,
            Renderable {
                mesh,
                color: [look.r as f32, look.g as f32, look.b as f32, 1.0],
            },
        );
    }
    sizes
}

impl Drawable for TownSim {
    fn step(&mut self, dt: f64) -> Result<()> {
        self.host.step(dt)
    }

    fn extract(&self) -> Snapshot {
        self.host.extract()
    }
}

#[cfg(test)]
#[path = "town_tests.rs"]
mod tests;
