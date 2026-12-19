//! Cases of the `ecs` bench that `tests/model.rs` also checks.

use atlas_core::Result;
use atlas_ecs::{World, CHUNK_CAPACITY};
use atlas_jobs::JobSystem;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pos(pub [f64; 3]);
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vel(pub [f64; 3]);
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mass(pub f64);

/// The three components of entity number `i` (target T-72).
pub fn body(i: usize) -> (Pos, Vel, Mass) {
    (
        Pos([i as f64, 0.0, 0.0]),
        Vel([1.0, 2.0, 3.0]),
        Mass(i as f64),
    )
}

/// `count` entities through `World::spawn_batch`, which takes any iterator.
pub fn spawn_batch(count: usize) -> Result<World> {
    let mut world = World::new();
    world.spawn_batch((0..count).map(body))?;
    Ok(world)
}

/// The same world through `World::spawn_bulk`; building its list of bundles is part of the cost.
pub fn spawn_bulk(count: usize) -> Result<World> {
    let mut world = World::new();
    world.spawn_bulk((0..count).map(body).collect())?;
    Ok(world)
}

/// The sum of the third component, to see that a spawned world holds it.
pub fn total_mass(world: &mut World) -> Result<u64> {
    let mut sum = 0;
    world.for_each::<(&Mass,)>(|_, (mass,)| sum += mass.0 as u64)?;
    Ok(sum)
}

/// Bytes that `Pos += Vel * dt` moves between memory and the processor for one entity: it reads
/// both columns and writes one back.
pub const UPDATE_BYTES: usize = 2 * size_of::<Pos>() + size_of::<Vel>();

/// A copy that moves, half read and half written, as many bytes as the update of `count` entities:
/// the bandwidth figure of audit AP-18 (target T-70). It touches more memory than the update does.
pub struct CopyCase {
    pub from: Vec<f64>,
    pub to: Vec<f64>,
}

impl CopyCase {
    pub fn new(count: usize) -> Self {
        let words = count * UPDATE_BYTES / size_of::<f64>() / 2;
        Self {
            from: (0..words).map(|i| i as f64).collect(),
            to: vec![-1.0; words],
        }
    }

    /// Bytes read and bytes written by one [`copy`].
    pub fn bytes(&self) -> usize {
        size_of_val(self.from.as_slice()) + size_of_val(self.to.as_slice())
    }

    /// The copy cut as the ECS cuts the update: one part for each chunk of entities.
    pub fn parts(&mut self) -> Vec<(&mut [f64], &[f64])> {
        let words = CHUNK_CAPACITY * UPDATE_BYTES / size_of::<f64>() / 2;
        self.to
            .chunks_mut(words)
            .zip(self.from.chunks(words))
            .collect()
    }
}

/// Copies every part on the threads of `jobs`.
pub fn copy(jobs: &JobSystem, parts: &mut [(&mut [f64], &[f64])]) {
    jobs.parallel_for_each_mut(parts, |(to, from)| to.copy_from_slice(from));
}
