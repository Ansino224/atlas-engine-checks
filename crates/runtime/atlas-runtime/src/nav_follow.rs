//! The path follower of a project run (NAV-3): an entity with a [`PathFollower`] walks to its
//! goal over the grid of the [`NavArea`](atlas_scene::NavArea) it stands in, moved by its
//! `CharacterController`.
//!
//! [`NAV_SYSTEM`] runs each tick between the physics step and the characters. It decides who
//! needs a plan (a new goal, another grid epoch, no progress), makes the plans on the job system
//! (a search and its string pulling; each depends on nothing but its grid and its two ends, so
//! the thread count changes no result) and steers: the velocity it wants for each follower goes
//! to the character system in place of the `move` action, so walls, steps and pushes work as for
//! a walk by input.
//!
//! **It never pushes for ever.** The grid knows only what never moves, and it can differ from
//! the controller in a rare place (L-nav-07). A follower that does not come two cells nearer
//! along its path in the time that takes and `repath_ticks` more plans again, from the middle
//! of its cell; after the third such plan without progress it stops, `blocked` (or `arrived`,
//! when all that was left is the last cell).
//!
//! What a walk needs is kept in the component [`PathWalk`] of the entity, which a save keeps:
//! a loaded run goes on as the saved one did. A run without a `PathFollower` at load has none
//! of this.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{err, AtlasError, Diagnostics, Resources, Result};
use atlas_ecs::{Entity, World};
use atlas_jobs::JobSystem;
use atlas_math::{Real, Vec3};
use atlas_nav::errors::NO_WALK;
use atlas_nav::{find_path, smooth_path, NavGrid, PathResult, QueryLimits, Scratch};
use atlas_scene::{PathFollower, PROPAGATE_SYSTEM};
use atlas_sim::{SimContext, System};

use crate::nav_grids::{slot, Area, Grids};
use crate::physics::{Physics, CHARACTER_SYSTEM, PHYSICS_SYSTEM};
use crate::physics_desc::enabled;

/// The name of the system that follows the paths.
pub const NAV_SYSTEM: &str = "nav.follow"; // fixed: a system name diagnostics and orders use

/// How many plans in a row may bring a follower nowhere after the first one.
const RETRIES: u32 = 3; // fixed: the third plan in vain ends the walk (PathFollower::repath_ticks)
/// The progress that counts, in cells. A new plan may start with a way back to the middle of the
/// cell and out again, at most 1.5 cells, which must not look like progress.
const PROGRESS: Real = 2.0; // fixed: above that detour, so a walk that only repeats it ends
/// How many cells round its own an agent or a goal beside a wall looks for an open one.
const REACH: u32 = 2; // fixed: the blocked rim of a wall is the agent's radius wide
/// Nearer than this is there, whatever the radius asked for (m).
const THERE: Real = 1e-3; // fixed: below any distance a game can see

/// The navigation of a run, a resource of its simulation when the scene has a [`PathFollower`]
/// at load: the grids of its areas and what the followers want.
#[derive(Debug, Default)]
pub struct Navigation {
    grids: Grids,
    /// Where each follower wants to go this tick, and how fast; the character system takes it.
    velocities: BTreeMap<Entity, Vec3>,
    /// One per chunk of plans made at once.
    scratches: Vec<Scratch>,
    /// The followers already named for not being able to walk.
    named: BTreeSet<Entity>,
}

/// The walk of a follower, kept beside its [`PathFollower`] by the run and by a save.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PathWalk {
    /// The goal it was planned for.
    goal: Vec3,
    /// The epoch of the grid it was planned on.
    epoch: u64,
    /// The corners left, the next one last; none once the walk ended.
    corners: Vec<Vec3>,
    /// The way that was left when it last got on.
    left: Real,
    /// The ticks since then.
    waited: u64,
    /// The plans made since then because it did not get on.
    tries: u32,
}
atlas_reflect::reflect!(PathWalk: Persisted {
    goal: Vec3,
    epoch: u64,
    corners: Vec<Vec3>,
    left: Real,
    waited: u64,
    tries: u32
});

/// A plan to make, and the corners it found (`None`: no way).
struct Plan {
    entity: Entity,
    grid: usize,
    at: Vec3,
    goal: Vec3,
    tries: u32,
    corners: Option<Vec<Vec3>>,
}

/// What a follower does this tick.
enum Next {
    /// It stands: its walk ended.
    Stand,
    /// It goes on along its walk.
    Walk,
    /// It needs a plan, after so many in vain.
    Plan(u32),
    /// Its walk ends here, at the goal or before it.
    End { arrived: bool },
}

impl Navigation {
    /// Every follower plans on `grid` (built from the project's own data) in place of the
    /// [`NavArea`](atlas_scene::NavArea)s of the scene; `None` goes back to the areas. The
    /// followers plan again when the grid is not the one they know.
    pub fn set_grid(&mut self, grid: Option<NavGrid>) {
        self.grids.give(grid);
    }

    /// The grid `entity` plans on and where it stands.
    fn stand(
        &mut self,
        world: &World,
        physics: Option<&Physics>,
        jobs: &JobSystem,
        areas: &[Area],
        entity: Entity,
    ) -> Result<(usize, Vec3)> {
        let character = physics.and_then(|p| Some((p, p.character(entity)?.position)));
        let Some((physics, at)) = character else {
            let reason = "it has no CharacterController";
            return Err(err!(NO_WALK, entity = slot(entity), reason = reason));
        };
        let place = (entity, at);
        Ok((self.grids.place(world, physics, jobs, areas, place)?, at))
    }

    /// Names `entity` once for an error that keeps it from walking.
    fn name(&mut self, diagnostics: &Diagnostics, entity: Entity, error: &AtlasError) {
        if !self.named.insert(entity) {
            return;
        }
        let at = slot(entity);
        let subject = format!("entity:{at}");
        let mut diagnostic = error.to_diagnostic();
        if diagnostic.code != NO_WALK.code {
            diagnostic = err!(NO_WALK, entity = at, reason = error).to_diagnostic();
        }
        diagnostics.report(diagnostic.with_subject(subject));
    }

    /// One tick of every follower of `world`.
    fn run(
        &mut self,
        world: &mut World,
        physics: Option<&Physics>,
        (jobs, diagnostics): (&JobSystem, &Diagnostics),
        dt: Real,
    ) -> Result<()> {
        let mut followers = Vec::new();
        world.for_each::<(&PathFollower,)>(|entity, (follower,)| {
            followers.push((entity, follower.paused));
        })?;
        followers.retain(|(entity, _)| enabled::<PathFollower>(world, *entity));
        followers.sort_unstable();
        let areas = Area::all(world)?;
        if let Some(physics) = physics {
            self.grids.refresh(physics, jobs, &areas)?;
        }
        let (mut plans, mut walking) = (Vec::new(), Vec::new());
        for (entity, paused) in followers {
            // Standing still is what a follower wants unless it is told to walk below.
            self.velocities.insert(entity, Vec3::ZERO);
            if paused {
                world.remove::<PathWalk>(entity);
                set_state(world, entity, false, false);
                continue;
            }
            let (grid, at) = match self.stand(world, physics, jobs, &areas, entity) {
                Ok(found) => found,
                Err(error) => {
                    self.name(diagnostics, entity, &error);
                    world.remove::<PathWalk>(entity);
                    set_state(world, entity, false, true);
                    continue;
                }
            };
            self.named.remove(&entity);
            let (Some(baked), Some(follower)) =
                (self.grids.at(grid), world.get::<PathFollower>(entity))
            else {
                continue;
            };
            let size = baked.grid.cell_size();
            let walk = world.get::<PathWalk>(entity);
            match next(follower, walk, baked.epoch, (at, size, dt)) {
                Next::Stand => {}
                Next::Walk => walking.push((entity, at, size)),
                Next::End { arrived } => end(world, entity, arrived),
                Next::Plan(tries) => {
                    walking.push((entity, at, size));
                    plans.push(Plan {
                        entity,
                        grid,
                        at,
                        goal: follower.goal,
                        tries,
                        corners: None,
                    });
                }
            }
        }
        self.make(jobs, &mut plans);
        self.keep(world, plans);
        for (entity, at, size) in walking {
            if let Some(velocity) = steer(world, entity, at, size, dt) {
                self.velocities.insert(entity, velocity);
            }
        }
        Ok(())
    }

    /// Finds the corners of `plans`, some at once on `jobs`.
    fn make(&mut self, jobs: &JobSystem, plans: &mut [Plan]) {
        let chunks = jobs.threads().min(plans.len()).max(1);
        if self.scratches.len() < chunks {
            self.scratches.resize_with(chunks, Scratch::new);
        }
        let grids = &self.grids;
        let size = plans.len().div_ceil(chunks).max(1);
        let scratches = self.scratches.iter_mut();
        let mut work: Vec<_> = scratches.zip(plans.chunks_mut(size)).collect();
        jobs.parallel_for_each_mut(&mut work, |(scratch, plans)| {
            for one in plans.iter_mut() {
                let ends = (one.at, one.goal);
                let grid = grids.at(one.grid).map(|baked| &baked.grid);
                one.corners = grid.and_then(|g| corners(g, ends, one.tries > 0, scratch));
            }
        });
    }

    /// Makes each of `plans` the walk of its entity.
    fn keep(&self, world: &mut World, plans: Vec<Plan>) {
        for plan in plans {
            let blocked = plan.corners.is_none();
            let corners = plan.corners.unwrap_or_default();
            let walk = PathWalk {
                goal: plan.goal,
                epoch: self.grids.at(plan.grid).map_or(0, |baked| baked.epoch),
                left: length(plan.at, &corners),
                corners,
                waited: 0,
                tries: plan.tries,
            };
            world.insert(plan.entity, walk);
            set_state(world, plan.entity, false, blocked);
        }
    }
}

/// What `follower`, with its `walk`, does at `at` on a grid of cells of `size` at `epoch`, in a
/// tick of `dt` seconds.
fn next(
    follower: &PathFollower,
    walk: Option<&PathWalk>,
    epoch: u64,
    (at, size, dt): (Vec3, Real, Real),
) -> Next {
    // One that arrived stays there when the ground changes.
    let known =
        |walk: &&PathWalk| walk.goal == follower.goal && (walk.epoch == epoch || follower.arrived);
    let Some(walk) = walk.filter(known) else {
        return Next::Plan(0);
    };
    let Some(last) = walk.corners.first() else {
        return Next::Stand;
    };
    // At no speed this is no limit: it is not stuck, it was told to stand.
    let patience = PROGRESS * size / (follower.speed.max(0.0) * dt);
    if walk.waited as Real <= follower.repath_ticks as Real + patience {
        return Next::Walk;
    }
    // It does not get on. In the last cell that is as near as it can come.
    let arrived = walk.corners.len() == 1 && way(at, *last).length() < size;
    if arrived || walk.tries == RETRIES {
        return Next::End { arrived };
    }
    Next::Plan(walk.tries + 1)
}

/// The vector from `a` to `b` seen from above.
fn way(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(b.x - a.x, 0.0, b.z - a.z)
}

/// The length of the way from `at` through `corners` (the next one last).
fn length(at: Vec3, corners: &[Vec3]) -> Real {
    let mut from = at;
    corners.iter().rev().fold(0.0, |sum, &corner| {
        let leg = way(from, corner).length();
        from = corner;
        sum + leg
    })
}

/// The corners of the way from `at` to `goal`, the next one last, or `None` when there is none.
/// It ends at the goal itself, or at the centre of the open cell nearest to it. A first plan
/// goes straight to the first corner; one after a stall (`again`) starts and ends with the
/// centres of the cells, the lines the grid was checked on.
fn corners(
    grid: &NavGrid,
    (at, goal): (Vec3, Vec3),
    again: bool,
    scratch: &mut Scratch,
) -> Option<Vec<Vec3>> {
    let from = grid.nearest_open(at, REACH)?;
    let to = grid.nearest_open(goal, REACH)?;
    let found = find_path(grid, from, to, &QueryLimits::default(), scratch);
    // Both cells are in the grid, and a cell outside it is the one error of a query.
    let Ok(PathResult::Found(path)) = found else {
        return None;
    };
    let cells = smooth_path(grid, &path);
    let mut corners: Vec<Vec3> = cells.iter().filter_map(|c| grid.ground_at(*c)).collect();
    if grid.cell_of(goal) == Some(to) {
        if !again {
            corners.pop();
        }
        corners.push(Vec3::new(goal.x, grid.ground_at(to)?.y, goal.z));
    }
    corners.reverse();
    if !again && cells.len() > 1 {
        corners.pop();
    }
    Some(corners)
}

/// Writes how the walk of `entity` stands, when that is new.
fn set_state(world: &mut World, entity: Entity, arrived: bool, blocked: bool) {
    let now = world.get::<PathFollower>(entity);
    if now.is_some_and(|f| (f.arrived, f.blocked) != (arrived, blocked)) {
        if let Some(follower) = world.get_mut::<PathFollower>(entity) {
            follower.arrived = arrived;
            follower.blocked = blocked;
        }
    }
}

/// Ends the walk of `entity`.
fn end(world: &mut World, entity: Entity, arrived: bool) {
    if let Some(walk) = world.get_mut::<PathWalk>(entity) {
        walk.corners.clear();
    }
    set_state(world, entity, arrived, !arrived);
}

/// The velocity that takes `entity` from `at` along its walk in a tick of `dt` seconds over a
/// grid of cells of `size`, or `None` when it stands.
fn steer(world: &mut World, entity: Entity, at: Vec3, size: Real, dt: Real) -> Option<Vec3> {
    let follower = world.get::<PathFollower>(entity)?;
    // `max` also takes a speed or a radius that is not a number for the other value.
    let speed = follower.speed.max(0.0);
    let radius = follower.arrive_radius.max(THERE);
    let walk = world.get_mut::<PathWalk>(entity)?;
    let mut corner = *walk.corners.last()?;
    while walk.corners.len() > 1 && way(at, corner).length() <= speed * dt {
        walk.corners.pop();
        corner = *walk.corners.last()?;
    }
    let to = way(at, corner);
    let far = to.length();
    if walk.corners.len() == 1 && far <= radius {
        end(world, entity, true);
        return None;
    }
    let left = length(at, &walk.corners);
    if left <= walk.left - PROGRESS * size {
        (walk.left, walk.waited, walk.tries) = (left, 0, 0);
    } else {
        walk.waited += 1;
    }
    // Not past the corner, so the last one is met exactly.
    Some(to * (speed.min(far / dt) / far))
}

/// The velocity each follower wants this tick.
pub(crate) fn velocities(resources: &mut Resources) -> BTreeMap<Entity, Vec3> {
    resources
        .get_mut::<Navigation>()
        .map(|navigation| std::mem::take(&mut navigation.velocities))
        .unwrap_or_default()
}

fn follow(ctx: &mut SimContext<'_>) -> Result<()> {
    let Some(mut navigation) = ctx.resources.remove::<Navigation>() else {
        return Ok(());
    };
    let physics = ctx.resources.get::<Physics>();
    let tools = (ctx.jobs, ctx.diagnostics);
    let done = navigation.run(ctx.world, physics, tools, ctx.dt as Real);
    ctx.resources.insert(navigation);
    done
}

/// Adds the [`Navigation`] resource and [`NAV_SYSTEM`] to `sim` when its world holds a
/// [`PathFollower`].
///
/// # Errors
/// A failed query of the world.
pub(crate) fn add_nav(sim: &mut atlas_sim::Simulation) -> Result<()> {
    let mut any = false;
    sim.world.for_each::<(&PathFollower,)>(|_, _| any = true)?;
    if any {
        sim.resources.insert(Navigation::default());
        sim.add(
            System::new(NAV_SYSTEM, follow)
                .in_group(crate::project::WORLD_GROUP)
                .after(PHYSICS_SYSTEM)
                .before(CHARACTER_SYSTEM)
                .before(PROPAGATE_SYSTEM),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use atlas_ecs::World;
    use atlas_jobs::JobSystem;
    use atlas_math::Vec3;
    use atlas_nav::NavGrid;

    use super::{Navigation, PathFollower, Plan};

    #[test]
    fn a_plan_after_a_stall_goes_by_the_middles_of_the_cells() {
        let grid = NavGrid::from_cells(Vec3::ZERO, 1.0, 5, 1, vec![1; 5]).unwrap();
        let mut navigation = Navigation::default();
        navigation.set_grid(Some(grid));
        let entity = World::default().spawn((PathFollower::default(),)).unwrap();
        let goal = Vec3::new(4.2, 0.0, 0.3);
        let mut plans = [0, 1].map(|tries| Plan {
            entity,
            grid: 0,
            at: Vec3::new(0.9, 1.0, 0.8),
            goal,
            tries,
            corners: None,
        });
        navigation.make(&JobSystem::new(1).unwrap(), &mut plans);
        let middle = |x| Vec3::new(x, 0.0, 0.5);
        assert_eq!(plans[0].corners, Some(vec![goal]), "straight there");
        let by_cells = vec![goal, middle(4.5), middle(0.5)];
        assert_eq!(plans[1].corners, Some(by_cells));
    }
}
