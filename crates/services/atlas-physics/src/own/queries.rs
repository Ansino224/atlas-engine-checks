//! Rays, sweeps and overlaps: what the trait asks of a world between two steps.
//!
//! The collision worlds of a step are of no use here: their shapes are larger by the margin, and
//! they have the places the step began with. So the queries keep a picture of their own, made by
//! the first one that asks after a step: every part of a body as it is, in three trees. A world
//! nobody asks pays nothing for it. Of the trees, that of the bodies that never move and that of
//! those that sleep stay from step to step while nothing in them changes, so what a picture costs
//! goes with what is awake.
//!
//! A body that a call moves, adds or removes after the picture is made is asked for by itself,
//! where it is now, until there are too many of those. One that wakes stays in the picture: it
//! has not moved.
//!
//! The trees only choose who is asked. The answer comes from the difference of two places, never
//! from a place, so it has the same bits far from the origin, and from the least of the answers
//! by distance and then by body, so it does not depend on the order of a tree.

use std::collections::BTreeSet;
use std::sync::{Mutex, OnceLock, PoisonError};

use atlas_collision::{sweep, BoxN, Bvh, Ray, Rotation, Shape as Round, Swept};
use atlas_core::Result;
use atlas_math::{Quat, Real, Vec3};

use super::bodies::slot_of;
use super::{invalid, turned, OwnBackend, SPARE};
use crate::{BodyId, BodyKind, QueryFilter, RayHit, Shape, ShapeHit};

/// The largest coordinate and size of a query. Past it products of three lengths leave the number
/// range (as in the Rapier backend).
// fixed: the cube of 1e50 is far inside f64, the fourth power of 1e8 inside f32
const MOST: Real = if Real::MANTISSA_DIGITS > f32::MANTISSA_DIGITS {
    1e50_f64 as Real
} else {
    1e8
};

/// How many bodies that changed are asked for by themselves before a new picture is made.
const LATE: usize = 64; // fixed: changes the time of a query and never its answer

/// How often the tree of what moves is refitted before it is built again.
const REFITS: u32 = 64; // fixed: as the collision world; changes only the time of a query

/// A part of a body where it is.
#[derive(Clone, Copy)]
struct Placed {
    body: u32,
    /// Its number, which is also its place in an order.
    part: u32,
    layers: u32,
    shape: Round<3>,
    turn: Rotation<3>,
    /// Half its size on each axis.
    half: Vec3,
    /// The centre of its body on the grid of places, and from there to its own.
    place: Vec3,
    away: Vec3,
}

impl Placed {
    /// Its centre from a point.
    fn from(&self, point: Vec3) -> Vec3 {
        (self.place - point) + self.away
    }

    /// A box with room for what rounding does to a place this far out.
    fn bounds(&self) -> BoxN<3> {
        let centre = self.place + self.away;
        let spare = SPARE + 8.0 * Real::EPSILON * centre.abs().max_element();
        let half = self.half + Vec3::splat(spare);
        BoxN::from_center_half(centre.to_array(), half.to_array())
    }
}

/// Parts and their tree, which knows them by their place in the list.
struct Tree {
    list: Vec<Placed>,
    boxes: Bvh<3>,
    refits: u32,
}

impl Default for Tree {
    fn default() -> Self {
        Self {
            list: Vec::new(),
            boxes: Bvh::build(&[]),
            refits: 0,
        }
    }
}

impl Tree {
    /// Takes these parts in place of those it had.
    fn fill(&mut self, parts: impl Iterator<Item = Placed>) {
        let mut count = 0;
        let mut same = true;
        for part in parts {
            if let Some(old) = self.list.get_mut(count) {
                same &= old.part == part.part;
                *old = part;
            } else {
                same = false;
                self.list.push(part);
            }
            count += 1;
        }
        same &= count == self.list.len();
        self.list.truncate(count);
        let list = &self.list;
        if same && self.refits < REFITS {
            self.boxes.refit(|index| list[index as usize].bounds());
            self.refits += 1;
        } else {
            let boxes = list.iter().map(Placed::bounds).zip(0..);
            self.boxes = Bvh::build(&boxes.collect::<Vec<_>>());
            self.refits = 0;
        }
    }
}

/// Every part of every body at one moment.
#[derive(Default)]
struct Picture {
    fixed: Tree,
    asleep: Tree,
    moving: Tree,
    /// A body that never moves was added, moved or removed since `fixed` was made.
    fixed_changed: bool,
    /// How many islands slept when `asleep` was made, and the last of them.
    islands: (usize, Option<u64>),
}

impl Picture {
    fn trees(&self) -> [&Tree; 3] {
        [&self.fixed, &self.asleep, &self.moving]
    }

    /// A distance from a point that no part passes.
    fn reach(&self, from: Vec3) -> Real {
        let bounds = self
            .trees()
            .into_iter()
            .filter_map(|tree| tree.boxes.bounds());
        let far = bounds.map(|b| {
            let corner = |at| (Vec3::from_array(at) - from).abs();
            corner(b.min).max(corner(b.max)).element_sum()
        });
        far.fold(0.0, Real::max)
    }
}

/// What a world tells its queries as it changes. A space without queries keeps nothing.
pub(super) trait Asked: Default + Send + Sync {
    /// Notes the layers of a part of a body.
    fn on_layers(&mut self, part: u32, layers: u32);

    /// A call added, moved or removed a body.
    fn changed(&mut self, body: u32, kind: BodyKind);

    /// The bodies that are awake have moved.
    fn stepped(&mut self);
}

/// What the queries of three dimensions keep.
#[derive(Default)]
pub(super) struct Queries {
    picture: OnceLock<Picture>,
    /// The one before, to make the next of.
    old: Mutex<Picture>,
    /// The bodies whose part in the picture is not what they are now.
    late: BTreeSet<u32>,
    /// By the number of the part.
    layers: Vec<u32>,
}

impl Asked for Queries {
    fn on_layers(&mut self, part: u32, layers: u32) {
        let count = self.layers.len().max(part as usize + 1);
        self.layers.resize(count, 0);
        self.layers[part as usize] = layers;
    }

    fn changed(&mut self, body: u32, kind: BodyKind) {
        let fixed = kind == BodyKind::Static;
        if let Some(picture) = self.picture.get_mut() {
            picture.fixed_changed |= fixed;
            self.late.insert(body);
            if self.late.len() > LATE {
                self.stepped();
            }
        } else {
            let old = self.old.get_mut().unwrap_or_else(PoisonError::into_inner);
            old.fixed_changed |= fixed;
        }
    }

    fn stepped(&mut self) {
        if let Some(picture) = self.picture.take() {
            self.old = Mutex::new(picture);
        }
        self.late.clear();
    }
}

/// Whether every part of `v` is a number a query can work with (a `NaN` is not).
fn in_range(v: Vec3) -> bool {
    v.abs().cmple(Vec3::splat(MOST)).all()
}

/// The unit direction of a query.
///
/// # Errors
/// `ATL-PHYS-0002` for a place, a direction or a distance no query can work with.
pub(super) fn way(origin: Vec3, direction: Vec3, max_distance: Real) -> Result<Vec3> {
    if !in_range(origin) {
        return invalid("query origin");
    }
    if !in_range(direction) || direction.length_squared() == 0.0 {
        return invalid("query direction");
    }
    if max_distance.is_nan() || max_distance < 0.0 {
        return invalid("query distance");
    }
    Ok(direction.normalize())
}

/// The convex parts of a shape, each with the way to its centre, in world axes.
///
/// # Errors
/// `ATL-PHYS-0002` for a bad shape or a rotation that is none.
fn parts_of(shape: &Shape, rotation: Quat) -> Result<Vec<(Vec3, Round<3>)>> {
    shape.validate()?;
    if !(rotation.is_finite() && rotation.is_normalized()) {
        return invalid("query rotation");
    }
    let cube = |half: Vec3| Round::cuboid(half.to_array());
    let parts = match shape {
        Shape::Box { half_extents } => vec![(Vec3::ZERO, cube(*half_extents))],
        Shape::Sphere { radius } => vec![(Vec3::ZERO, Round::ball(*radius))],
        Shape::Capsule {
            half_height,
            radius,
        } => vec![(Vec3::ZERO, Round::capsule(*half_height, *radius))],
        Shape::Boxes(parts) => parts
            .iter()
            .map(|part| (part.center, cube(part.half_extents)))
            .collect(),
    };
    let sized = |(centre, part): &(Vec3, Round<3>)| {
        in_range(centre.abs() + Vec3::splat(part.max_half_extent()))
    };
    if !parts.iter().all(sized) {
        return invalid("query shape size");
    }
    let turned = parts.into_iter();
    Ok(turned
        .map(|(centre, part)| (rotation * centre, part))
        .collect())
}

/// Who a query sees.
#[derive(Clone, Copy)]
struct Seen {
    mask: u32,
    /// The slot of the body it never reports.
    but: Option<u32>,
}

impl Seen {
    fn sees(self, part: &Placed) -> bool {
        part.layers & self.mask != 0 && self.but != Some(part.body)
    }
}

/// The first of the answers so far, and the part that gave it.
struct First {
    hit: Swept<3>,
    /// To the centre of the part of the probe that met it.
    lever: Vec3,
    part: Placed,
}

impl First {
    /// Whether it comes before another: by distance, then the lower body, then the deeper in it.
    fn before(&self, other: &Self) -> bool {
        let distance = self.hit.t.total_cmp(&other.hit.t);
        distance
            .then(self.part.body.cmp(&other.part.body))
            .then(other.hit.depth.total_cmp(&self.hit.depth))
            .then(self.part.part.cmp(&other.part.part))
            .is_lt()
    }
}

impl OwnBackend {
    /// The parts of these bodies, but for one that is at no place.
    fn placed<'a>(&'a self, slots: &'a [u32]) -> impl Iterator<Item = Placed> + 'a {
        slots.iter().flat_map(|slot| self.parts_at(*slot))
    }

    fn parts_at(&self, body: u32) -> impl Iterator<Item = Placed> + '_ {
        let place = self.bodies.at(body).into_iter();
        place.flat_map(move |at| {
            let common = self.bodies.around(at);
            let (position, rotation) = (common.position[at.index], common.rotation[at.index]);
            let (shape, rest) = (common.shape[at.index], self.bodies.rest(at));
            let known = position.is_finite() && rest.is_finite() && rotation.is_finite();
            let parts = self.parts.of(body).filter(move |_| known);
            parts.map(move |(part, of)| {
                let (lever, turn) = of.pose(rotation);
                let turn = turned(turn);
                Placed {
                    body,
                    part,
                    layers: self.queries.layers[part as usize],
                    shape,
                    turn,
                    half: Vec3::from_array(shape.half_extents(&turn)),
                    place: position,
                    away: rest + lever,
                }
            })
        })
    }

    /// The picture of the world, made here if nobody has asked since the last step.
    fn picture(&self) -> &Picture {
        let queries = &self.queries;
        queries.picture.get_or_init(|| {
            let mut old = queries.old.lock().unwrap_or_else(PoisonError::into_inner);
            let mut picture = std::mem::take(&mut *old);
            let bodies = &self.bodies;
            if std::mem::take(&mut picture.fixed_changed) {
                picture.fixed.fill(self.placed(&bodies.fixed.slot));
            }
            // An island never has the number of another, so these two name them all.
            let list = &self.islands.list;
            let islands = (list.len(), list.last_key_value().map(|(id, _)| *id));
            if islands != picture.islands {
                picture.islands = islands;
                picture.asleep.fill(self.placed(&bodies.asleep.common.slot));
            }
            let awake = self.placed(&bodies.dynamic.common.slot);
            let driven = self.placed(&bodies.kinematic.common.slot);
            picture.moving.fill(awake.chain(driven));
            picture
        })
    }

    fn seen(&self, filter: QueryFilter) -> Seen {
        let known = filter
            .exclude
            .filter(|body| self.bodies.place(*body).is_ok());
        Seen {
            mask: filter.mask,
            but: known.map(slot_of),
        }
    }

    /// The parts of the picture whose box touches `area`.
    fn around(&self, area: &BoxN<3>, seen: Seen, mut ask: impl FnMut(&Placed)) {
        let mut found = Vec::new();
        for tree in self.picture().trees() {
            found.clear();
            tree.boxes.query_box(area, &mut found);
            let parts = found.iter().map(|index| &tree.list[*index as usize]);
            parts
                .filter(|part| seen.sees(part) && !self.queries.late.contains(&part.body))
                .for_each(&mut ask);
        }
    }

    /// The parts of the bodies that changed since the picture was made.
    fn latecomers(&self, seen: Seen) -> impl Iterator<Item = Placed> + '_ {
        let late = self.queries.late.iter();
        let parts = late.flat_map(|body| self.parts_at(*body));
        parts.filter(move |part| seen.sees(part))
    }

    pub(super) fn first_hit(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: Real,
        filter: QueryFilter,
    ) -> Result<Option<RayHit>> {
        let unit = way(origin, direction, max_distance)?;
        let seen = self.seen(filter);
        let mut first: Option<(Real, Placed)> = None;
        let mut ask = |part: &Placed, limit| {
            let at = part.from(origin).to_array();
            let t = part
                .shape
                .ray_cast_posed(at, &part.turn, [0.0; 3], unit.to_array(), limit)?;
            let before = |(best, of): &(Real, Placed)| {
                let name = |part: &Placed| (part.body, part.part);
                t.total_cmp(best).then(name(part).cmp(&name(of))).is_lt()
            };
            if first.as_ref().is_none_or(before) {
                first = Some((t, *part));
            }
            Some(t)
        };
        let late = &self.queries.late;
        let mut limit = max_distance;
        for tree in self.picture().trees() {
            let boxes = &tree.boxes;
            let hit =
                boxes.raycast_with(origin.to_array(), unit.to_array(), limit, |index, limit| {
                    let part = &tree.list[index as usize];
                    let asked = seen.sees(part) && !late.contains(&part.body);
                    asked.then(|| ask(part, limit)).flatten()
                });
            limit = hit.map_or(limit, |hit| hit.t);
        }
        for part in self.latecomers(seen) {
            ask(&part, limit);
        }
        Ok(first.map(|(distance, part)| {
            let from = unit * distance - part.from(origin);
            let normal = part.shape.normal_at(&part.turn, from.to_array());
            RayHit {
                body: self.bodies.id(part.body),
                distance,
                point: origin + unit * distance,
                normal: if distance > 0.0 {
                    Vec3::from_array(normal)
                } else {
                    Vec3::ZERO
                },
                surface_velocity: Vec3::ZERO,
            }
        }))
    }

    pub(super) fn first_met(
        &self,
        shape: &Shape,
        (position, rotation): (Vec3, Quat),
        unit: Vec3,
        max_distance: Real,
        filter: QueryFilter,
    ) -> Result<Option<ShapeHit>> {
        let parts = parts_of(shape, rotation)?;
        let (seen, turn) = (self.seen(filter), turned(rotation));
        let mut limit = max_distance.min(Real::MAX);
        let mut first: Option<First> = None;
        for (lever, shape) in parts {
            let from = position + lever;
            let half = Vec3::from_array(shape.half_extents(&turn));
            let area = |at: Vec3| BoxN::from_center_half(at.to_array(), half.to_array());
            let ray = Ray::new(from.to_array(), unit.to_array());
            let mut ask = |part: &Placed, limit: Real| {
                let mut bounds = part.bounds();
                for (i, h) in half.to_array().into_iter().enumerate() {
                    bounds.min[i] -= h;
                    bounds.max[i] += h;
                }
                ray.enter(&bounds, limit)?;
                let offset = (part.from(position) - lever).to_array();
                let (a, b) = ((&shape, &turn), (&part.shape, &part.turn));
                let hit = sweep(a, b, offset, unit.to_array(), limit)?;
                let part = *part;
                let new = First { hit, lever, part };
                if first.as_ref().is_none_or(|first| new.before(first)) {
                    first = Some(new);
                }
                Some(hit.t)
            };
            for part in self.latecomers(seen) {
                limit = ask(&part, limit).unwrap_or(limit);
            }
            // The box of a long way holds much that is not near it, so the way is asked piece by
            // piece, each twice as long as the one before, until one has the answer.
            let reach = self.picture().reach(from) + half.element_sum();
            let (mut start, mut long) = (0.0, 4.0 * half.max_element());
            loop {
                let end = limit.min(start + long);
                let piece = area(from + unit * start).union(&area(from + unit * end));
                self.around(&piece, seen, |part| {
                    limit = ask(part, limit).unwrap_or(limit);
                });
                if limit <= end || reach < end {
                    break;
                }
                (start, long) = (end, 2.0 * long);
            }
        }
        Ok(first.map(|First { hit, lever, part }| ShapeHit {
            body: self.bodies.id(part.body),
            distance: hit.t,
            point: position + (lever + Vec3::from_array(hit.point)),
            normal: Vec3::from_array(hit.normal),
            surface_velocity: Vec3::ZERO,
        }))
    }

    pub(super) fn touched(
        &self,
        shape: &Shape,
        (position, rotation): (Vec3, Quat),
        filter: QueryFilter,
    ) -> Result<Vec<BodyId>> {
        let parts = parts_of(shape, rotation)?;
        if !in_range(position) {
            return invalid("query origin");
        }
        let (seen, turn) = (self.seen(filter), turned(rotation));
        let mut found = Vec::new();
        for (lever, shape) in parts {
            let half = shape.half_extents(&turn);
            let area = BoxN::from_center_half((position + lever).to_array(), half);
            let mut ask = |part: &Placed| {
                let offset = (part.from(position) - lever).to_array();
                let (a, b) = ((&shape, &turn), (&part.shape, &part.turn));
                if sweep(a, b, offset, [0.0; 3], 0.0).is_some() {
                    found.push(self.bodies.id(part.body));
                }
            };
            self.around(&area, seen, &mut ask);
            self.latecomers(seen).for_each(|part| ask(&part));
        }
        found.sort_unstable();
        found.dedup();
        Ok(found)
    }
}
