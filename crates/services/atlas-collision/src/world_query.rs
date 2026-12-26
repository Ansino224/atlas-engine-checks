//! Queries of the collision world: rays (closest, all, with power, batched), the ball sweep
//! and overlaps with a box or a ball. Split from `world.rs` (2026-11-29) to keep both files under
//! the size limit; every query takes each collider's rotation into account.

use atlas_jobs::JobSystem;
use atlas_math::Real;
use atlas_spatial::{BoxN, Ray, RayHit};

use super::{CollisionWorld, QueryFilter, QUERY_GRAIN};
use crate::geometry::sub;
use crate::penetration::{Outcome, Penetration, PenetrationHit, SurfaceTable};
use crate::{sweep, Collider, Rotation, Shape, Swept};

impl<const D: usize> CollisionWorld<D> {
    /// Returns the closest collider the ray touches (the exact shape, not its box) before
    /// `max_t`; at equal distance, the one with the lowest identifier. The direction need not be
    /// unit length.
    #[must_use]
    pub fn raycast(
        &self,
        origin: [Real; D],
        dir: [Real; D],
        max_t: Real,
        filter: QueryFilter,
    ) -> Option<RayHit> {
        if !valid_ray(&origin, &dir, max_t) {
            return None;
        }
        let exact = |c: &Collider<D>, limit: Real| {
            if !filter.allows(c) {
                return None;
            }
            c.shape
                .ray_cast_posed(c.position, &c.rotation, origin, dir, limit)
        };
        if let Some(bvh) = self.fresh_accel() {
            // With an up-to-date structure, the box identifier is the position in the list.
            if let Some(list) = self.ray_list.get() {
                return bvh.raycast_places(origin, dir, max_t, |place, ray, limit| {
                    list[place].hit(&self.colliders, &(origin, dir), filter, ray, limit)
                });
            }
            return bvh
                .raycast_with(origin, dir, max_t, |slot, limit| {
                    exact(&self.colliders[slot as usize], limit)
                })
                .map(|hit| RayHit {
                    id: self.colliders[hit.id as usize].id,
                    t: hit.t,
                });
        }
        let ray = Ray::new(origin, dir);
        self.colliders
            .iter()
            .filter_map(|c| {
                let t = not_before_its_box(&ray, c, max_t, exact(c, max_t)?)?;
                Some(RayHit { id: c.id, t })
            })
            .min_by(|a, b| a.t.total_cmp(&b.t).then(a.id.cmp(&b.id)))
    }

    /// Appends to `out` **all** colliders the ray touches before `max_t`, sorted by distance and,
    /// at equal distance, by identifier (for material penetration).
    pub fn raycast_all(
        &self,
        origin: [Real; D],
        dir: [Real; D],
        max_t: Real,
        filter: QueryFilter,
        out: &mut Vec<RayHit>,
    ) {
        let mut slots = Vec::new();
        self.raycast_all_slots(origin, dir, max_t, filter, &mut slots);
        out.extend(slots.iter().map(|&(slot, t)| RayHit {
            id: self.colliders[slot].id,
            t,
        }));
    }

    /// [`CollisionWorld::raycast_all`] as `(position in the list, t)`, in the same order, so the
    /// callers reach each collider without looking its id up.
    fn raycast_all_slots(
        &self,
        origin: [Real; D],
        dir: [Real; D],
        max_t: Real,
        filter: QueryFilter,
        out: &mut Vec<(usize, Real)>,
    ) {
        if !valid_ray(&origin, &dir, max_t) {
            return;
        }
        let ray = Ray::new(origin, dir);
        let mut hit = |slot: usize| {
            let c = &self.colliders[slot];
            if !filter.allows(c) {
                return;
            }
            let t = c
                .shape
                .ray_cast_posed(c.position, &c.rotation, origin, dir, max_t)
                .and_then(|t| not_before_its_box(&ray, c, max_t, t));
            if let Some(t) = t {
                out.push((slot, t));
            }
        };
        if let Some(bvh) = self.fresh_accel() {
            // Returning `None` keeps the limit at `max_t`: the traversal visits all boxes.
            let _ = bvh.raycast_with(origin, dir, max_t, |slot, _| {
                hit(slot as usize);
                None
            });
        } else {
            (0..self.colliders.len()).for_each(hit);
        }
        let colliders = &self.colliders;
        out.sort_unstable_by(|a, b| {
            a.1.total_cmp(&b.1)
                .then(colliders[a.0].id.cmp(&colliders[b.0].id))
        });
    }

    /// Sends a ray that carries `power` through the world and reports what it did at each
    /// collider (see [`crate::penetration`]): a collider whose surface costs less than the
    /// power left is crossed and its cost is paid, the first one that costs as much or more stops
    /// the ray inside it, at the depth the remaining power reaches. A surface that costs nothing
    /// is always crossed, even by a ray with no power left. The thickness crossed is the distance
    /// inside the collider along the ray, limited to `max_t`; the hits come in order along the
    /// ray, ties by identifier, so the result is the same for any structure and thread count.
    /// A ray that is not valid or has no hits gives an empty path with the power unchanged.
    #[must_use]
    pub fn raycast_penetrating(
        &self,
        origin: [Real; D],
        dir: [Real; D],
        max_t: Real,
        power: Real,
        filter: QueryFilter,
        surfaces: &SurfaceTable,
    ) -> Penetration {
        let mut power = power.max(0.0);
        let mut path = Penetration {
            hits: Vec::new(),
            power_left: power,
        };
        let mut candidates = Vec::new();
        self.raycast_all_slots(origin, dir, max_t, filter, &mut candidates);
        let speed = dir.iter().map(|d| d * d).sum::<Real>().sqrt();
        for (slot, _) in candidates {
            let collider = &self.colliders[slot];
            let Some((enter, exit)) = collider.shape.ray_span_posed(
                collider.position,
                &collider.rotation,
                origin,
                dir,
                max_t,
            ) else {
                continue;
            };
            let exit = exit.clamp(enter, max_t.max(enter));
            let thickness = (exit - enter) * speed;
            let surface = surfaces.surface(collider.material);
            let cost = surface.cost(thickness);
            let free = !surface.impenetrable && cost == 0.0;
            let power_in = power;
            let outcome = if free || power > cost {
                power -= if free { 0.0 } else { cost };
                Outcome::Passed
            } else {
                let paid_to_enter = surface.entry_loss.max(0.0);
                let depth = if surface.impenetrable || surface.loss_per_unit <= 0.0 {
                    0.0
                } else {
                    (power - paid_to_enter).max(0.0) / surface.loss_per_unit
                };
                power = 0.0;
                Outcome::Stopped { depth }
            };
            path.hits.push(PenetrationHit {
                id: collider.id,
                t_enter: enter,
                t_exit: exit,
                power_in,
                power_out: power,
                outcome,
            });
            if matches!(outcome, Outcome::Stopped { .. }) {
                break;
            }
        }
        path.power_left = power;
        path
    }

    /// Returns the first collider touched by a ball of `radius` travelling from `origin` in the
    /// direction `dir` before `max_t` (`t` in units of `dir`); at equal distance, the one with
    /// the lowest identifier.
    #[must_use]
    pub fn shape_cast_ball(
        &self,
        origin: [Real; D],
        dir: [Real; D],
        radius: Real,
        max_t: Real,
        filter: QueryFilter,
    ) -> Option<RayHit> {
        if !valid_ray(&origin, &dir, max_t) || !radius.is_finite() {
            return None;
        }
        let radius = radius.abs();
        self.first_on_the_way(origin, [radius; D], dir, max_t, filter, |c| {
            let (at, turn) = (c.position, &c.rotation);
            let t = (c.shape).sweep_ball_posed(at, turn, origin, dir, radius, max_t)?;
            Some((t, ()))
        })
        .map(|(id, t, ())| RayHit { id, t })
    }

    /// Returns the first collider that `shape` meets on its way from `origin` along `dir`, turned
    /// as it is and not turning, before `max_t` (in units of `dir`), and how ([`sweep`]); at equal
    /// distance, the one with the lowest identifier.
    #[must_use]
    pub fn shape_cast(
        &self,
        shape: (&Shape<D>, &Rotation<D>),
        origin: [Real; D],
        dir: [Real; D],
        max_t: Real,
        filter: QueryFilter,
    ) -> Option<(u32, Swept<D>)> {
        if !valid_ray(&origin, &dir, max_t) {
            return None;
        }
        let half = shape.0.half_extents(shape.1);
        self.first_on_the_way(origin, half, dir, max_t, filter, |c| {
            let offset = sub(&c.position, &origin);
            let hit = sweep(shape, (&c.shape, &c.rotation), offset, dir, max_t)?;
            Some((hit.t, hit))
        })
        .map(|(id, _, hit)| (id, hit))
    }

    /// The collider with the least `t` that `exact` gives among those the box of these half
    /// extents may touch on its way; at equal `t`, the one with the lowest identifier.
    fn first_on_the_way<T>(
        &self,
        origin: [Real; D],
        half: [Real; D],
        dir: [Real; D],
        max_t: Real,
        filter: QueryFilter,
        exact: impl Fn(&Collider<D>) -> Option<(Real, T)>,
    ) -> Option<(u32, Real, T)> {
        let mut best: Option<(u32, Real, T)> = None;
        let mut consider = |c: &Collider<D>| {
            if !filter.allows(c) {
                return;
            }
            let Some((t, more)) = exact(c) else { return };
            let first = |b: &(u32, Real, T)| t.total_cmp(&b.1).then(c.id.cmp(&b.0)).is_lt();
            if best.as_ref().is_none_or(first) {
                best = Some((c.id, t, more));
            }
        };
        let mut end = origin;
        for i in 0..D {
            end[i] = dir[i] * max_t + origin[i];
        }
        let swept = BoxN::from_center_half(origin, half).union(&BoxN::from_center_half(end, half));
        match self.fresh_accel() {
            Some(bvh) if max_t.is_finite() => {
                let mut candidates = Vec::new();
                bvh.query_box(&swept, &mut candidates);
                for slot in candidates {
                    consider(&self.colliders[slot as usize]);
                }
            }
            _ => self.colliders.iter().for_each(consider),
        }
        best
    }

    /// Casts many rays `(origin, direction)` spread across the threads; result `i` corresponds
    /// to ray `i`.
    #[must_use]
    pub fn raycast_batch(
        &self,
        jobs: &JobSystem,
        rays: &[([Real; D], [Real; D])],
        max_t: Real,
        filter: QueryFilter,
    ) -> Vec<Option<RayHit>> {
        self.prepare_rays(jobs, rays.len());
        jobs.parallel_map(rays, QUERY_GRAIN, |_, (origin, dir)| {
            self.raycast(*origin, *dir, max_t, filter)
        })
    }

    fn prepare_rays(&self, jobs: &JobSystem, rays: usize) {
        if let Some(bvh) = self.fresh_accel() {
            bvh.prepare_rays(jobs, rays);
            self.ray_list.prepare(jobs, rays, bvh, &self.colliders);
        }
    }

    /// [`CollisionWorld::raycast_batch`] into a list that is kept from one call to the next:
    /// `out` ends with one entry per ray, and a list that was as long before allocates nothing.
    pub fn raycast_batch_into(
        &self,
        jobs: &JobSystem,
        rays: &[([Real; D], [Real; D])],
        max_t: Real,
        filter: QueryFilter,
        out: &mut Vec<Option<RayHit>>,
    ) {
        self.prepare_rays(jobs, rays.len());
        out.resize(rays.len(), None);
        jobs.parallel_map_into(rays, out, QUERY_GRAIN, |_, (origin, dir)| {
            self.raycast(*origin, *dir, max_t, filter)
        });
    }

    /// Appends to `out`, sorted by identifier, the colliders whose shape touches the box.
    pub fn overlap_box(&self, b: &BoxN<D>, filter: QueryFilter, out: &mut Vec<u32>) {
        if !b.min.iter().chain(b.max.iter()).all(|x| x.is_finite()) {
            return;
        }
        self.overlap(b, filter, out, |c| {
            c.shape.overlaps_box_posed(c.position, &c.rotation, b)
        });
    }

    /// Appends to `out`, sorted by identifier, the colliders whose shape touches the ball.
    pub fn overlap_ball(
        &self,
        center: [Real; D],
        radius: Real,
        filter: QueryFilter,
        out: &mut Vec<u32>,
    ) {
        if !radius.is_finite() || !center.iter().all(|c| c.is_finite()) {
            return;
        }
        let b = BoxN::from_center_half(center, [radius; D]);
        self.overlap(&b, filter, out, |c| {
            c.shape
                .overlaps_ball_posed(c.position, &c.rotation, center, radius)
        });
    }

    fn overlap(
        &self,
        area: &BoxN<D>,
        filter: QueryFilter,
        out: &mut Vec<u32>,
        exact: impl Fn(&Collider<D>) -> bool,
    ) {
        let mut found = Vec::new();
        let mut consider = |c: &Collider<D>| {
            if filter.allows(c) && exact(c) {
                found.push(c.id);
            }
        };
        if let Some(bvh) = self.fresh_accel() {
            let mut candidates = Vec::new();
            bvh.query_box(area, &mut candidates);
            for slot in candidates {
                consider(&self.colliders[slot as usize]);
            }
        } else {
            self.colliders.iter().for_each(consider);
        }
        found.sort_unstable();
        out.extend(found);
    }
}

/// `t`, the distance to the shape of `c`, unless rounding put it before the box that holds the
/// shape or outside it: the structure reads the box first, so the answer without it does too.
fn not_before_its_box<const D: usize>(
    ray: &Ray<D>,
    c: &Collider<D>,
    max_t: Real,
    t: Real,
) -> Option<Real> {
    ray.enter(&c.aabb(), max_t).map(|entry| t.max(entry))
}

/// A ray is valid if origin and direction are finite and `max_t` is not NaN (it may be infinite).
fn valid_ray<const D: usize>(origin: &[Real; D], dir: &[Real; D], max_t: Real) -> bool {
    origin.iter().chain(dir.iter()).all(|x| x.is_finite()) && !max_t.is_nan()
}
