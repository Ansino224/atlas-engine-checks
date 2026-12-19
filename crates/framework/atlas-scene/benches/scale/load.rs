//! The stages of loading a flat scene: parse, flatten (cold, empty library), spawn through the
//! registry, transform pass. Shared by `benches/flat.rs` and `tests/flat_scene.rs`; the scene
//! comes from `scale/flat.rs`, which the including file declares as `mod flat`.

use std::time::{Duration, Instant};

use atlas_core::Result;
use atlas_ecs::World;
use atlas_format::Limits;
use atlas_scene::{
    flatten, propagate, spawn_flat_registered, Flat, FlattenLimits, Prefab, PrefabLibrary, Registry,
};

/// The sizes of the gated benchmark: 1 000, 10 000 and 100 000 entities.
pub const BENCH_SIZES: [usize; 3] = [1_000, 10_000, 100_000]; // fixed: the first three scale steps
/// File name of the scene, for messages.
pub const SCENE_FILE: &str = "flat.scene.atl"; // fixed: a name for messages only

/// The format limits of the measurement: the default ones without the size bounds, so a scene
/// the default refuses (`ATL-FORMAT-0002` at 100 000 entities) can still be measured. The
/// strict default stays for untrusted text; a project scene is read with `Limits::project`
/// (AP-22).
#[must_use]
pub fn measurement_limits() -> Limits {
    Limits {
        max_bytes: usize::MAX,
        max_items: usize::MAX,
        ..Limits::default()
    }
}

/// Reads the scene text with `limits`.
///
/// # Errors
/// The format errors and those of [`Prefab::from_value`].
pub fn parse_scene(text: &str, limits: &Limits) -> Result<Prefab> {
    let document = atlas_format::parse(SCENE_FILE, text, limits)?;
    Prefab::from_value(SCENE_FILE, &document.value)
}

/// The message with which `limits` refuse `text`, or `None` when they read it.
#[must_use]
pub fn limit_refusal(text: &str, limits: &Limits) -> Option<String> {
    parse_scene(text, limits).err().map(|e| e.to_string())
}

/// Flattens a scene with no instances (an empty library, the default limits).
///
/// # Errors
/// The flatten errors.
pub fn flatten_scene(scene: &Prefab) -> Result<Flat> {
    flatten(scene, &PrefabLibrary::new(), &FlattenLimits::default())
}

/// Spawns the rows into a new world through the default registry.
///
/// # Errors
/// The spawn errors.
pub fn spawn(flat: &Flat) -> Result<World> {
    let mut world = World::new();
    spawn_flat_registered(&mut world, flat, &Registry::new())?;
    Ok(world)
}

/// The time of each stage of one load.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stages {
    /// Text generation (not part of a load; reported for context).
    pub generate: Duration,
    /// Parse with the measurement limits.
    pub parse: Duration,
    /// Cold flatten.
    pub flatten: Duration,
    /// Spawn through the registry.
    pub spawn: Duration,
    /// Transform pass.
    pub propagate: Duration,
}

impl Stages {
    /// Parse, flatten, spawn and transform pass: what a load costs.
    #[must_use]
    pub fn load(&self) -> Duration {
        self.parse + self.flatten + self.spawn + self.propagate
    }
}

/// Generates and loads the flat scene of `entities` entities once, timing each stage.
///
/// # Errors
/// The errors of a stage.
pub fn load_once(entities: usize, seed: u64) -> Result<(Stages, World)> {
    let mut stages = Stages::default();
    let start = Instant::now();
    let text = crate::flat::scene_text(entities, seed);
    stages.generate = start.elapsed();
    let start = Instant::now();
    let scene = parse_scene(&text, &measurement_limits())?;
    stages.parse = start.elapsed();
    drop(text);
    let start = Instant::now();
    let flat = flatten_scene(&scene)?;
    stages.flatten = start.elapsed();
    drop(scene);
    let start = Instant::now();
    let mut world = spawn(&flat)?;
    stages.spawn = start.elapsed();
    let start = Instant::now();
    propagate(&mut world)?;
    stages.propagate = start.elapsed();
    Ok((stages, world))
}
