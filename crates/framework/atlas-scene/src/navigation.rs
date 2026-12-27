//! The navigation components of a scene as data (NAV-3): [`NavArea`] says where a run bakes a
//! grid, [`PathFollower`] walks an entity over it to a goal (`atlas-runtime`, feature `nav`);
//! the Studio edits them.
//!
//! ```text
//! { id: "ent_area1", transform: { position: [0.0, 2.0, 0.0] },
//!   NavArea: { size: { x: 40.0, y: 8.0, z: 40.0 } } }
//! { id: "ent_guard1", CharacterController: { .. },
//!   PathFollower: { goal: { x: 12.0, y: 0.0, z: -3.0 }, speed: 2.5 } }
//! ```

use atlas_math::{Real, Vec3};

/// A box of the world, centred on the entity (its rotation and scale do not count), whose ground
/// is baked into a grid the [`PathFollower`]s inside it plan on: the static bodies, for the size
/// of each agent, again where one of them changes. The ground is the first surface below the top
/// of the box, so a box that ends under a roof has the room.
#[derive(Clone, Debug, PartialEq)]
pub struct NavArea {
    /// The size of the box along the world's axes.
    pub size: Vec3,
    /// The side of a cell of the grid: small enough for the narrowest way, and no smaller (the
    /// bake costs about 10 microseconds a cell).
    pub cell_size: Real,
}

impl Default for NavArea {
    fn default() -> Self {
        Self {
            size: Vec3::new(20.0, 6.0, 20.0),
            cell_size: 0.5,
        }
    }
}
atlas_reflect::reflect!(NavArea: Persisted {
    size: Vec3 [unit("m"), default(Vec3::new(20.0, 6.0, 20.0))],
    cell_size: Real [range(0.01, 100.0), step(0.05), unit("m"), default(0.5)]
});

/// The entity walks to `goal` round what is in the way, moved by its `CharacterController` (and
/// not by the input), over the grid of the [`NavArea`] it stands in. A new `goal` is a new walk;
/// the run writes `arrived` and `blocked`, which a script reads.
#[derive(Clone, Debug, PartialEq)]
pub struct PathFollower {
    /// Where it goes, in the world; its height does not count. A goal against a wall ends at the
    /// nearest place the agent fits, at most two cells away.
    pub goal: Vec3,
    /// Its walking speed.
    pub speed: Real,
    /// How near the goal is there.
    pub arrive_radius: Real,
    /// How many ticks without getting on it waits before it plans again; after the third plan in
    /// vain it stops, `blocked`.
    pub repath_ticks: u64,
    /// It stands still; going on plans again, also for one that arrived or is blocked.
    pub paused: bool,
    /// Written by the run: it is at the goal.
    pub arrived: bool,
    /// Written by the run: it stopped before the goal, because no way leads there or it gained
    /// nothing. A new goal, a change of the grid or a pause makes it try again.
    pub blocked: bool,
}

impl Default for PathFollower {
    /// The speed of a `CharacterController`.
    fn default() -> Self {
        Self {
            goal: Vec3::ZERO,
            speed: 4.0,
            arrive_radius: 0.3,
            repath_ticks: 30,
            paused: false,
            arrived: false,
            blocked: false,
        }
    }
}
atlas_reflect::reflect!(PathFollower: Persisted {
    goal: Vec3 [unit("m"), default(Vec3::ZERO)],
    speed: Real [range(0.0, 1.0e4), step(0.1), unit("m/s"), default(4.0)],
    arrive_radius: Real [range(0.0, 1.0e3), step(0.05), unit("m"), default(0.3)],
    repath_ticks: u64 [default(30_u64)],
    paused: bool [default(false)],
    arrived: bool [default(false)],
    blocked: bool [default(false)]
});
