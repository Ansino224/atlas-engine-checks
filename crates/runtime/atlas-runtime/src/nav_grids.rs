//! The navigation grids of a run (NAV-3): one per [`NavArea`] and size of agent, baked the first
//! time a follower needs it, and baked again where a static body changed; or one the project
//! made in code.
//!
//! Every grid is what a full bake of the present static bodies gives, so a run that loaded a
//! save or went back has the same grids. Its epoch is a hash of what is in it: a plan made at
//! another epoch is made again.

use std::collections::BTreeMap;

use atlas_core::{err, Result};
use atlas_ecs::{Entity, World};
use atlas_jobs::JobSystem;
use atlas_math::{Aabb, Real, Vec3};
use atlas_nav::errors::NO_WALK;
use atlas_nav::{bake, rebake, rebake_reach, BakeSettings, NavGrid};
use atlas_physics::{BodyDesc, BodyKind, ColliderDesc, Shape};
use atlas_scene::{LocalTransform, NavArea};

use crate::nav::{agent_settings, NavColliders};
use crate::physics::{character_mask, character_settings, CharacterController, Physics};
use crate::physics_desc::{active, enabled};
use crate::physics_frame::world_pose;

/// A grid and the hash of what is in it.
#[derive(Debug)]
pub(crate) struct Baked {
    pub(crate) grid: NavGrid,
    pub(crate) epoch: u64,
}

impl Baked {
    fn new(grid: NavGrid) -> Self {
        let epoch = grid.grid_hash();
        Self { grid, epoch }
    }
}

/// The box of a [`NavArea`] in the world and the side of its cells.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Area {
    bounds: Aabb,
    cell_size: Real,
}

impl Area {
    /// The areas of the scene, in entity order.
    pub(crate) fn all(world: &mut World) -> Result<Vec<Self>> {
        let mut found = Vec::new();
        world.for_each::<(&NavArea, &LocalTransform)>(|entity, (area, local)| {
            found.push((entity, area.size, area.cell_size, local.0));
        })?;
        found.retain(|(entity, ..)| enabled::<NavArea>(world, *entity));
        found.sort_unstable_by_key(|(entity, ..)| *entity);
        let area = |(entity, size, cell_size, local): &(Entity, Vec3, Real, _)| Self {
            bounds: Aabb::from_center_half(world_pose(world, *entity, local).0, *size * 0.5),
            cell_size: *cell_size,
        };
        Ok(found.iter().map(area).collect())
    }

    fn holds(&self, settings: &BakeSettings) -> bool {
        (settings.bounds, settings.cell_size) == (self.bounds, self.cell_size)
    }
}

/// The static bodies the grids were baked from.
#[derive(Debug)]
struct Ground {
    /// [`Physics::static_changes`] when they were read.
    version: u64,
    bodies: BTreeMap<Entity, BodyDesc>,
    /// All of them, made when an area is baked whole; a re-bake reads only those it reaches.
    world: Option<NavColliders>,
}

/// The grids of a run.
#[derive(Debug, Default)]
pub(crate) struct Grids {
    /// The project's own grid, in place of every area.
    given: Option<Baked>,
    baked: Vec<Baked>,
    ground: Option<Ground>,
}

impl Grids {
    pub(crate) fn give(&mut self, grid: Option<NavGrid>) {
        self.given = grid.map(Baked::new);
    }

    /// The grid `index` that [`Self::place`] gave.
    pub(crate) fn at(&self, index: usize) -> Option<&Baked> {
        self.given.as_ref().or_else(|| self.baked.get(index))
    }

    /// Drops the grids of the areas that are gone and bakes the others again where a static
    /// body of `physics` changed. Call it before [`Self::place`] in a tick.
    pub(crate) fn refresh(
        &mut self,
        physics: &Physics,
        jobs: &JobSystem,
        areas: &[Area],
    ) -> Result<()> {
        self.baked.retain(|baked| {
            let settings = baked.grid.bake_settings();
            settings.is_some_and(|s| areas.iter().any(|area| area.holds(s)))
        });
        let version = physics.static_changes();
        let fresh = self.ground.as_ref().is_some_and(|g| g.version == version);
        if self.given.is_some() || fresh {
            return Ok(());
        }
        let bodies = static_bodies(physics)?;
        let none = BTreeMap::new();
        let old = self.ground.as_ref().map_or(&none, |g| &g.bodies);
        let left = old.iter().filter(|(e, body)| bodies.get(e) != Some(body));
        let came = bodies.iter().filter(|(e, body)| old.get(e) != Some(body));
        let changed = left
            .chain(came)
            .map(|(_, body)| bounds_of(body))
            .reduce(|a, b| a.union(&b));
        if let Some(area) = changed {
            for baked in &mut self.baked {
                if let Some(reach) = rebake_reach(&baked.grid, area)? {
                    let near = NavColliders::touching(bodies.values(), reach)?;
                    rebake(jobs, &mut baked.grid, &near, area)?;
                    baked.epoch = baked.grid.grid_hash();
                }
            }
        }
        self.ground = Some(Ground {
            version,
            bodies,
            world: None,
        });
        Ok(())
    }

    /// The index of the grid the character `entity` standing at `at` plans on: the one of the
    /// first area it is in, for its size and collision layers (baked now when it is the first
    /// such agent there).
    ///
    /// # Errors
    /// `ATL-NAV-0005` outside every area; the errors of the bake for an area or an agent it
    /// refuses.
    pub(crate) fn place(
        &mut self,
        world: &World,
        physics: &Physics,
        jobs: &JobSystem,
        areas: &[Area],
        (entity, at): (Entity, Vec3),
    ) -> Result<usize> {
        if self.given.is_some() {
            return Ok(0);
        }
        let area = areas.iter().find(|area| area.bounds.contains_point(at));
        let character = active::<CharacterController>(world, entity);
        let (Some(area), Some(character), Some(ground)) = (area, character, &mut self.ground)
        else {
            let reason = "it is not inside a NavArea";
            return Err(err!(NO_WALK, entity = slot(entity), reason = reason));
        };
        let agent = character_settings(character);
        let settings = BakeSettings {
            layers: character_mask(world, entity, physics)?,
            ..agent_settings(area.bounds, area.cell_size, &agent)?
        };
        let known = |baked: &Baked| baked.grid.bake_settings() == Some(&settings);
        if let Some(index) = self.baked.iter().position(known) {
            return Ok(index);
        }
        let whole = match ground.world.take() {
            Some(whole) => whole,
            None => NavColliders::of_bodies(ground.bodies.values())?,
        };
        let grid = bake(jobs, ground.world.insert(whole), &settings)?;
        self.baked.push(Baked::new(grid));
        Ok(self.baked.len() - 1)
    }
}

/// The slot spelling of an entity, which a project run shows as its scene id.
pub(crate) fn slot(entity: Entity) -> String {
    format!("{}v{}", entity.index(), entity.generation())
}

/// The static bodies of `physics`, where they are now.
pub(crate) fn static_bodies(physics: &Physics) -> Result<BTreeMap<Entity, BodyDesc>> {
    let mut bodies = BTreeMap::new();
    for (entity, body, made) in physics.made_bodies() {
        if made.kind == BodyKind::Static {
            let now = physics.backend().body(body)?;
            let body = BodyDesc {
                position: now.position,
                rotation: now.rotation,
                ..made.clone()
            };
            bodies.insert(entity, body);
        }
    }
    Ok(bodies)
}

/// The colliders of `body`, each box of a compound apart, with a box of the world that holds it.
pub(crate) fn parts_of(body: &BodyDesc) -> impl Iterator<Item = (&ColliderDesc, Aabb)> {
    body.colliders.iter().flat_map(move |collider| {
        let count = match &collider.shape {
            Shape::Boxes(parts) => parts.len(),
            _ => 1,
        };
        let turn = body.rotation * collider.rotation;
        (0..count).map(move |k| {
            let (center, half) = match &collider.shape {
                Shape::Box { half_extents } => (Vec3::ZERO, *half_extents),
                Shape::Sphere { radius } => (Vec3::ZERO, Vec3::splat(*radius)),
                Shape::Capsule {
                    half_height,
                    radius,
                } => (
                    Vec3::ZERO,
                    Vec3::new(*radius, half_height + radius, *radius),
                ),
                Shape::Boxes(parts) => (parts[k].center, parts[k].half_extents),
            };
            let reach = (turn * Vec3::X).abs() * half.x
                + (turn * Vec3::Y).abs() * half.y
                + (turn * Vec3::Z).abs() * half.z;
            let at = body.position + body.rotation * collider.position + turn * center;
            (collider, Aabb::from_center_half(at, reach))
        })
    })
}

/// A box of the world that holds every collider of `body`.
pub(crate) fn bounds_of(body: &BodyDesc) -> Aabb {
    parts_of(body)
        .map(|(_, bounds)| bounds)
        .reduce(|a, b| a.union(&b))
        .unwrap_or(Aabb::new(body.position, body.position))
}

#[cfg(test)]
mod tests {
    use atlas_math::{Quat, Vec3};
    use atlas_physics::{BodyDesc, BodyKind, BoxPart, ColliderDesc, Shape};

    use super::bounds_of;

    #[test]
    fn the_bounds_of_a_body_hold_its_colliders_turned_and_moved() {
        let part = BoxPart {
            center: Vec3::new(3.0, 0.0, 0.0),
            half_extents: Vec3::new(1.0, 0.5, 0.25),
        };
        let mut first = ColliderDesc::new(Shape::Boxes(vec![part]));
        first.position = Vec3::new(0.0, 2.0, 0.0);
        let mut second = ColliderDesc::new(Shape::Capsule {
            half_height: 1.0,
            radius: 0.5,
        });
        second.position = Vec3::new(-1.0, 0.0, 0.0);
        let place = Vec3::new(10.0, 0.0, 0.0);
        let mut body = BodyDesc::with_colliders(BodyKind::Static, vec![first, second], place);
        // A quarter turn about y takes +x to -z.
        body.rotation = Quat::from_rotation_y(std::f64::consts::FRAC_PI_2);
        let bounds = bounds_of(&body);
        let near = |a: Vec3, b: Vec3| assert!((a - b).length() < 1e-6, "{bounds:?}");
        near(bounds.min, Vec3::new(9.5, -1.5, -4.0));
        near(bounds.max, Vec3::new(10.5, 2.5, 1.5));
    }
}
