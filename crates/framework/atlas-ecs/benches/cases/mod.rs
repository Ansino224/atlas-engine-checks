//! Cases of the `ecs` bench that `tests/model.rs` also checks.

use std::ops::{AddAssign, Mul};

use atlas_core::Result;
use atlas_ecs::{World, CHUNK_CAPACITY};
use atlas_jobs::JobSystem;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pos<T = f64>(pub [T; 3]);
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vel<T = f64>(pub [T; 3]);
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mass(pub f64);

/// A number the update is measured with: `f64` or `f32`.
pub trait Number:
    Copy + AddAssign + Mul<Output = Self> + From<f32> + Into<f64> + Send + Sync + 'static
{
}
impl Number for f64 {}
impl Number for f32 {}

/// The numbers a moving entity is made of. `f64` and `f32` stand for both columns in that number.
pub trait Mover: 'static {
    type Place: Number + From<Self::Speed>;
    type Speed: Number;
}
impl Mover for f64 {
    type Place = f64;
    type Speed = f64;
}
impl Mover for f32 {
    type Place = f32;
    type Speed = f32;
}

/// A place in `f64` with its velocity in `f32` (MV-14).
pub struct VelF32;
impl Mover for VelF32 {
    type Place = f64;
    type Speed = f32;
}

/// The update of one chunk: position from velocity.
pub fn step<T: Number + From<V>, V: Number>(pos: &mut [Pos<T>], vel: &[Vel<V>], dt: T) {
    for (p, v) in pos.iter_mut().zip(vel) {
        for k in 0..3 {
            p.0[k] += T::from(v.0[k]) * dt;
        }
    }
}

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

/// The components of moving entity number `i`: each has a place of its own.
pub fn mover<M: Mover>(i: usize) -> (Pos<M::Place>, Vel<M::Speed>) {
    let place = [i as f32, 0.0, 0.0].map(<M::Place as From<f32>>::from);
    (Pos(place), Vel([1.0, 2.0, 3.0].map(M::Speed::from)))
}

/// `count` moving entities, spawned a million at a time so the list of new identifiers stays small.
pub fn movers<M: Mover>(count: usize) -> Result<World> {
    let mut world = World::new();
    for first in (0..count).step_by(1 << 20) {
        let round = first..count.min(first + (1 << 20));
        world.spawn_batch(round.map(mover::<M>))?;
    }
    Ok(world)
}

/// Bytes of the two columns of `count` moving entities: all that [`Plain`] needs.
pub fn column_bytes<M: Mover>(count: usize) -> usize {
    count * (size_of::<Pos<M::Place>>() + size_of::<Vel<M::Speed>>())
}

/// Bytes one step of `count` moving entities reads and writes ([`UPDATE_BYTES`] for `f64`).
pub fn step_bytes<M: Mover>(count: usize) -> usize {
    column_bytes::<M>(count) + count * size_of::<Pos<M::Place>>()
}

/// Bytes [`movers`] may need: the columns, and per entity 8 bytes of identifier and 17 of index
/// (generation, alive flag, location) in tables that may be twice as large as they must, and half a
/// kilobyte of bookkeeping per chunk.
pub fn movers_bytes<M: Mover>(count: usize) -> usize {
    column_bytes::<M>(count) + count * (8 + 2 * 17) + count.div_ceil(CHUNK_CAPACITY) * 512
}

/// The entities of [`movers`] in two plain arrays: the floor of the update, with no engine.
pub struct Plain<M: Mover> {
    pub pos: Vec<Pos<M::Place>>,
    pub vel: Vec<Vel<M::Speed>>,
}

/// What one job of the plain update gets: the places and the velocities of one chunk.
pub type PlainPart<'a, M> = (
    &'a mut [Pos<<M as Mover>::Place>],
    &'a [Vel<<M as Mover>::Speed>],
);

impl<M: Mover> Plain<M> {
    pub fn new(count: usize) -> Self {
        let (pos, vel) = (0..count).map(mover::<M>).unzip();
        Self { pos, vel }
    }

    /// The arrays cut as the ECS cuts them: one part for each chunk of entities.
    pub fn parts(&mut self) -> Vec<PlainPart<'_, M>> {
        self.pos
            .chunks_mut(CHUNK_CAPACITY)
            .zip(self.vel.chunks(CHUNK_CAPACITY))
            .collect()
    }
}

/// One step of the entities of [`movers`] on the threads of `jobs`.
pub fn move_world<M: Mover>(world: &mut World, jobs: &JobSystem, dt: M::Place) -> Result<()> {
    world.par_for_each_chunk::<(&mut Pos<M::Place>, &Vel<M::Speed>)>(jobs, |_, (p, v)| {
        step(p, v, dt);
    })
}

/// The same step over the parts of a [`Plain`].
pub fn move_plain<M: Mover>(parts: &mut [PlainPart<'_, M>], jobs: &JobSystem, dt: M::Place) {
    jobs.parallel_for_each_mut(parts, |(p, v)| step(p, v, dt));
}

/// Memory the large case leaves to the rest of the machine.
pub const SPARE_BYTES: u64 = 1 << 30;

/// Why a case that needs `needed` bytes is not run with `free` bytes of memory (`None`: unknown).
pub fn refusal(free: Option<u64>, needed: usize) -> Option<String> {
    let needed = needed as u64;
    let gb = |bytes: u64| bytes as f64 / 1e9;
    match free {
        Some(free) if free >= needed.saturating_add(SPARE_BYTES) => None,
        Some(free) => Some(format!(
            "not run: it needs {:.1} GB and {:.1} GB to spare, and {:.1} GB are free",
            gb(needed),
            gb(SPARE_BYTES),
            gb(free)
        )),
        None => Some("not run: the free memory is unknown".to_string()),
    }
}
