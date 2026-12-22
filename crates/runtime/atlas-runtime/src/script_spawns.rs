//! The spawns of one script system's run (SPN-4): the run's [`Spawns`], taken out of the
//! resources while the script runs, as the [`Spawner`] its `spawn` and `despawn` calls reach;
//! its `preload` calls go to the run's [`Preloads`](crate::Preloads) (L-runtime-72).
//! The handle a call answers comes from a view of the world's next entities taken before the
//! script runs and again after each call that changed the world, so it needs no world while a
//! call runs (a Lua call cannot read it); a debug build checks every handle against the entity
//! made.

use std::cell::RefCell;

use atlas_core::{AtlasError, Diagnostics, Resources, Result};
use atlas_ecs::World;
use atlas_math::{Real, Vec3};
use atlas_script_as::{entity_id, SpawnCall, Spawner};
use atlas_sim::SimContext;

use crate::spawns::{despawn_tree, Place, Spawns};

/// The ids of the next entities of a world: those its freed slots give, in order, then the
/// index of the first new slot (a new slot has generation 0, so its id is its index).
fn view(world: &World) -> (Vec<i64>, i64) {
    let reused = world.reusable();
    let ids = (0..reused)
        .map(|n| entity_id(world.next_entity(n)))
        .collect();
    (ids, i64::from(world.next_entity(reused).index()))
}

/// The run's spawns while one script system runs.
pub(crate) struct ScriptSpawns<'a> {
    spawns: RefCell<Spawns>,
    /// The prefabs to preload, taken out of the resources too (none in a run that draws nothing).
    preloads: RefCell<Option<crate::Preloads>>,
    /// The script system, for the warnings.
    caller: String,
    diagnostics: &'a Diagnostics,
    tick: u64,
    view: RefCell<(Vec<i64>, i64)>,
}

impl<'a> ScriptSpawns<'a> {
    /// The spawns of the run of `ctx` (none in a run without prefabs), for the script system
    /// `system`; they go back with [`ScriptSpawns::put`].
    pub(crate) fn take(ctx: &mut SimContext<'a>, system: &str) -> Option<Self> {
        let spawns = ctx.resources.remove::<Spawns>()?;
        Some(Self {
            spawns: RefCell::new(spawns),
            preloads: RefCell::new(ctx.resources.remove::<crate::Preloads>()),
            caller: format!("The script system `{system}`"),
            diagnostics: ctx.diagnostics,
            tick: ctx.tick,
            view: RefCell::new(view(ctx.world)),
        })
    }

    /// Puts the spawns taken (if any) back in the run.
    pub(crate) fn put(taken: Option<Self>, resources: &mut Resources) {
        if let Some(taken) = taken {
            resources.insert(taken.spawns.into_inner());
            if let Some(preloads) = taken.preloads.into_inner() {
                resources.insert(preloads);
            }
        }
    }

    fn report(&self, error: &AtlasError) {
        let diagnostic = error
            .to_diagnostic()
            .with_context("tick", self.tick.to_string())
            .with_subject(format!("system:{}", self.caller));
        self.diagnostics.report(diagnostic);
    }
}

impl Spawner for ScriptSpawns<'_> {
    fn size(&self, prefab: &str, queued: usize) -> Option<usize> {
        let checked = self.spawns.borrow().check(&self.caller, prefab, queued);
        let size = checked.and_then(|()| self.spawns.borrow_mut().size(prefab));
        size.map_err(|error| self.report(&error)).ok()
    }

    fn next_id(&self, nth: usize) -> i64 {
        let view = self.view.borrow();
        if let Some(id) = view.0.get(nth) {
            return *id;
        }
        let fresh = i64::try_from(nth - view.0.len()).unwrap_or(i64::MAX);
        view.1.saturating_add(fresh)
    }

    fn preload(&self, prefab: &str) {
        if let Some(preloads) = self.preloads.borrow_mut().as_mut() {
            preloads.preload(prefab);
        }
    }

    fn carry_out(
        &self,
        world: &mut World,
        spawns: Vec<SpawnCall>,
        despawns: Vec<i64>,
    ) -> Result<()> {
        let mut run = self.spawns.borrow_mut();
        let mut outcome = Ok(());
        for call in spawns {
            run.count_one();
            let [x, y, z] = call.position;
            match run.make(
                world,
                &call.prefab,
                Place::at(Vec3::new(x as Real, y as Real, z as Real)),
            ) {
                Ok(made) => {
                    let id = made.map_or(-1, entity_id);
                    if cfg!(debug_assertions) && id != call.handle {
                        outcome = Err(AtlasError::Internal(format!(
                            "the spawn of `{}` made {id}, not the handle {} it answered",
                            call.prefab, call.handle
                        )));
                        break;
                    }
                }
                Err(error) => {
                    outcome = Err(error);
                    break;
                }
            }
        }
        if outcome.is_ok() {
            for id in despawns {
                let (index, generation) = (id & i64::from(u32::MAX), id >> 32);
                let parts = (u32::try_from(index), u32::try_from(generation));
                if let (Ok(index), Ok(generation)) = parts {
                    if let Some(entity) = world.live_entity(index, generation) {
                        outcome = despawn_tree(world, entity);
                        if outcome.is_err() {
                            break;
                        }
                    }
                }
            }
        }
        *self.view.borrow_mut() = view(world);
        outcome
    }
}
