//! The spawns of one script system's run (SPN-4): the run's [`Spawns`], taken out of the
//! resources while the script runs, as the [`Spawner`] its `spawn` and `despawn` calls reach;
//! its `preload` calls go to the run's [`Preloads`](crate::Preloads) (L-runtime-72), and its
//! `change_scene` to its [`SceneChanges`](crate::SceneChanges) (APP-1).
//! The handle a call answers comes from a view of the world's next entities taken before the
//! script runs and again after each call that changed the world, so it needs no world while a
//! call runs (a Lua call cannot read it); a debug build checks every handle against the entity
//! made.

use std::cell::RefCell;

use atlas_core::{AtlasError, Diagnostics, Resources, Result};
use atlas_ecs::World;
use atlas_math::{Real, Vec3};
use atlas_script::{entity_id, SpawnCall, Spawner};
use atlas_sim::SimContext;

use crate::spawns::{despawn_tree, unknown, Place, Spawns};

/// The ids of the next entities of a world: those its freed slots give, in order, then the
/// index of the first new slot (a new slot has generation 0, so its id is its index).
fn view(world: &World) -> (Vec<i64>, i64) {
    let reused = world.reusable();
    let ids = (0..reused)
        .map(|n| entity_id(world.next_entity(n)))
        .collect();
    (ids, i64::from(world.next_entity(reused).index()))
}

/// The run's spawns while one script system runs. A run without prefabs has none: its scripts
/// remove entities all the same, and a spawn is one of an unknown prefab.
pub(crate) struct ScriptSpawns<'a> {
    spawns: RefCell<Option<Spawns>>,
    /// The prefabs to preload, taken out of the resources too (none in a run that draws nothing).
    preloads: RefCell<Option<crate::Preloads>>,
    /// The scenes of the run, taken out too.
    scenes: RefCell<Option<crate::SceneChanges>>,
    /// The script system, for the warnings.
    caller: String,
    diagnostics: &'a Diagnostics,
    tick: u64,
    view: RefCell<(Vec<i64>, i64)>,
}

impl<'a> ScriptSpawns<'a> {
    /// The spawns of the run of `ctx`, for the script system `system`; they go back with
    /// [`ScriptSpawns::put`].
    pub(crate) fn take(ctx: &mut SimContext<'a>, system: &str) -> Self {
        let spawns = ctx.resources.remove::<Spawns>();
        // Only a spawn asks for the next ids.
        let next = spawns.as_ref().map(|_| view(ctx.world));
        Self {
            spawns: RefCell::new(spawns),
            preloads: RefCell::new(ctx.resources.remove::<crate::Preloads>()),
            scenes: RefCell::new(ctx.resources.remove::<crate::SceneChanges>()),
            caller: format!("The script system `{system}`"),
            diagnostics: ctx.diagnostics,
            tick: ctx.tick,
            view: RefCell::new(next.unwrap_or_default()),
        }
    }

    /// Puts what was taken back in the run.
    pub(crate) fn put(self, resources: &mut Resources) {
        if let Some(spawns) = self.spawns.into_inner() {
            resources.insert(spawns);
        }
        if let Some(preloads) = self.preloads.into_inner() {
            resources.insert(preloads);
        }
        if let Some(scenes) = self.scenes.into_inner() {
            resources.insert(scenes);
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
        let size = match self.spawns.borrow_mut().as_mut() {
            Some(spawns) => {
                let checked = spawns.check(&self.caller, prefab, queued);
                checked.and_then(|()| spawns.size(prefab))
            }
            None => Err(unknown(&self.caller, prefab, &[])),
        };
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

    fn has_scene(&self, scene: &str) -> bool {
        let scenes = self.scenes.borrow();
        let Some(scenes) = scenes.as_ref() else {
            return false;
        };
        scenes
            .check(scene)
            .map_err(|error| self.report(&error))
            .is_ok()
    }

    fn change_scene(&self, scene: String) {
        if let Some(scenes) = self.scenes.borrow_mut().as_mut() {
            scenes.go_to(scene);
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
            // A run without spawns answered -1 and queued none.
            let Some(run) = run.as_mut() else {
                break;
            };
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
                    outcome = despawn_tree(world, index, generation);
                    if outcome.is_err() {
                        break;
                    }
                }
            }
        }
        if run.is_some() {
            *self.view.borrow_mut() = view(world);
        }
        outcome
    }
}
