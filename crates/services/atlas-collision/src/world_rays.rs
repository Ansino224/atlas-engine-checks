//! What rays read of the colliders of a world, side by side in the order of its structure. A
//! collider lies in the list of the world, sorted by identifier, far from the ones near it in space:
//! with many of them, the wait for that memory is most of the time of a batch of rays (T-01). Here
//! the test of a candidate is one read of 64 bytes (3D, `f64`), box, filter and shape.

use std::sync::{Mutex, OnceLock, PoisonError};

use atlas_jobs::JobSystem;
use atlas_math::Real;
use atlas_spatial::{BoxN, Bvh, Ray};

use super::QueryFilter;
use crate::{Collider, Shape};

/// The list is made for a batch with a ray for this many colliders; for fewer it costs more than it
/// saves.
// fixed: the same measure as the records of the tree, which are made for the same rays
const COLLIDERS_PER_RAY: usize = 16;

/// How the shape of a [`Placed`] is tested.
#[derive(Clone, Copy, Debug)]
enum Form {
    /// A ball: its box is its radius on every axis.
    Ball,
    /// A box that is not turned: it is its own box.
    Box,
    /// Any other: the collider itself says, once the ray hits the box.
    Other,
}

/// A collider as rays see it.
#[derive(Clone, Copy, Debug)]
#[repr(align(64))]
pub(super) struct Placed<const D: usize> {
    position: [Real; D],
    /// The half extents of its box.
    half: [Real; D],
    layers: u32,
    /// Its identifier. The list of the world is sorted by it, so a tie is broken as by the place.
    id: u32,
    /// Its place in the list of the world.
    slot: u32,
    form: Form,
    sensor: bool,
}

impl<const D: usize> Placed<D> {
    fn new(slot: u32, c: &Collider<D>) -> Self {
        let form = match c.shape {
            Shape::Ball { .. } => Form::Ball,
            Shape::Box { .. } if c.rotation.is_identity() => Form::Box,
            _ => Form::Other,
        };
        Self {
            position: c.position,
            half: c.shape.half_extents(&c.rotation),
            layers: c.layers,
            id: c.id,
            slot,
            form,
            sensor: c.sensor,
        }
    }

    /// The whole test of the candidate: its identifier and where the ray `(origin, dir)`, prepared
    /// as `ray`, touches it within `limit`.
    #[inline]
    pub(super) fn hit(
        &self,
        colliders: &[Collider<D>],
        (origin, dir): &([Real; D], [Real; D]),
        filter: QueryFilter,
        ray: &Ray<D>,
        limit: Real,
    ) -> Option<(u32, Real)> {
        if !filter.sees(self.layers, self.sensor) {
            return None;
        }
        let bounds = || BoxN::from_center_half(self.position, self.half);
        let (t, entry) = match self.form {
            Form::Box => {
                let entry = ray.enter(&bounds(), limit)?;
                (entry, entry)
            }
            // Half of the rays that touch the box of a ball miss the ball: it is asked first.
            Form::Ball => {
                let radius = self.half[0];
                let ball = Shape::Ball { radius };
                let t = ball.ray_cast(self.position, *origin, *dir, limit)?;
                (t, ray.enter(&bounds(), limit)?)
            }
            Form::Other => {
                let entry = ray.enter(&bounds(), limit)?;
                let c = &colliders[self.slot as usize];
                let t = (c.shape).ray_cast_posed(c.position, &c.rotation, *origin, *dir, limit)?;
                (t, entry)
            }
        };
        Some((self.id, if t > entry { t } else { entry }))
    }
}

/// The list of a structure, made when a batch of rays is worth it: a world nobody casts many rays
/// against pays nothing for it, in a refit either.
#[derive(Debug, Default)]
pub(super) struct RayList<const D: usize> {
    list: OnceLock<Vec<Placed<D>>>,
    /// The memory of the list before the last change, to fill again.
    spare: Mutex<Vec<Placed<D>>>,
}

impl<const D: usize> RayList<D> {
    /// The colliders or the structure changed.
    pub(super) fn clear(&mut self) {
        if let Some(old) = self.list.take() {
            self.spare = Mutex::new(old);
        }
    }

    /// Makes the list for `rays` rays, if they are worth it.
    pub(super) fn prepare(
        &self,
        jobs: &JobSystem,
        rays: usize,
        bvh: &Bvh<D>,
        colliders: &[Collider<D>],
    ) {
        if self.list.get().is_some() || rays <= colliders.len() / COLLIDERS_PER_RAY {
            return;
        }
        let mut spare = self.spare.lock().unwrap_or_else(PoisonError::into_inner);
        let mut list = std::mem::take(&mut *spare);
        // Not filled inside the lock: a thread of the pool may be asking for it too.
        drop(spare);
        bvh.map_places(jobs, &mut list, |slot| {
            Placed::new(slot, &colliders[slot as usize])
        });
        let _ = self.list.set(list);
    }

    /// The list, if a batch has made it since the last change.
    pub(super) fn get(&self) -> Option<&[Placed<D>]> {
        self.list.get().map(Vec::as_slice)
    }
}
