//! The camera components of a scene as data (design rendering/camera-system, M1): [`Camera`],
//! [`CameraFollow`] and [`CameraShake`]. A project run evaluates them (`atlas-runtime`'s camera
//! system); the Studio edits them. A scene gives every field of a component it uses.
//!
//! ```text
//! { id: "ent_camera1", transform: { position: [0.0, 3.0, 6.0] }, Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 1000.0, ortho_height: 0.0 },
//!   CameraFollow: { target: "ent_player1", offset: { x: 0.0, y: 3.0, z: 6.0 }, half_life: 0.15 } }
//! ```

use atlas_math::Vec3;

/// A camera of the scene. The camera with the highest `priority` is drawn through (the lower
/// scene id hash on a tie); `ortho_height` above 0 makes it orthographic.
#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    /// Higher is drawn first.
    pub priority: i64,
    /// Vertical field of view in degrees (perspective).
    pub fov_y: f64,
    /// Near plane distance.
    pub near: f64,
    /// Far plane distance.
    pub far: f64,
    /// Height of the view in world units; above 0 the lens is orthographic.
    pub ortho_height: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            priority: 0,
            fov_y: 60.0,
            near: 0.1,
            far: 1_000.0,
            ortho_height: 0.0,
        }
    }
}
atlas_reflect::reflect!(Camera: Persisted {
    priority: i64,
    fov_y: f64 [range(1.0, 179.0), step(0.5), unit("deg"), default(60.0)],
    near: f64 [range(0.0001, 1.0e6), step(0.01), unit("m"), default(0.1)],
    far: f64 [range(0.0001, 1.0e9), step(1.0), unit("m"), default(1_000.0)],
    ortho_height: f64 [range(0.0, 1.0e6), step(0.1), unit("m")]
});

/// The camera follows the entity whose scene id is `target`, standing at `offset` from it and
/// covering half the way to there every `half_life` seconds; it looks at the target.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraFollow {
    /// The scene id of the entity to follow.
    pub target: String,
    /// Where the camera stands, relative to the target.
    pub offset: Vec3,
    /// Seconds to cover half the way (0: rigid).
    pub half_life: f64,
}

impl Default for CameraFollow {
    fn default() -> Self {
        Self {
            target: String::new(),
            offset: Vec3::new(0.0, 3.0, 6.0),
            half_life: 0.15,
        }
    }
}
atlas_reflect::reflect!(CameraFollow: Persisted {
    target: String,
    offset: Vec3 [unit("m"), default(Vec3::new(0.0, 3.0, 6.0))],
    half_life: f64 [range(0.0, 60.0), step(0.01), unit("s"), default(0.15)]
});

/// A shake of the camera that starts at `start_tick` and fades over `ticks` ticks (a system
/// starts one by setting `start_tick` to the current tick).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CameraShake {
    /// The largest offset on each axis at the start.
    pub amplitude: f64,
    /// How many ticks it lasts.
    pub ticks: u64,
    /// The seed of its noise.
    pub seed: u64,
    /// The tick it starts at.
    pub start_tick: u64,
}
atlas_reflect::reflect!(CameraShake: Persisted {
    amplitude: f64 [range(0.0, 1.0e3), step(0.01), unit("m")],
    ticks: u64,
    seed: u64,
    start_tick: u64
});
