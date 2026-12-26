//! Spawn and despawn of prefabs in a run (SPN-3, scene-prefabs-and-overrides section 11.4).
//!
//! - **Native:** the resource [`Spawns`] of a run whose project has prefabs: [`Spawns::spawn`]
//!   asks for a prefab at a [`Place`], [`Spawns::despawn`] for an entity, everything under it and
//!   the other roots of its spawn.
//!   The step [`SPAWN_SYSTEM`] carries the requests out in the order asked, after the project's
//!   systems and the scripts and before animation, physics and transform propagation, so what a
//!   system asks for appears in the tick that asked and a body made in a tick is stepped in it.
//! - **Identity:** the entities of a spawn take the scene ids `StableId::derive(prefix,
//!   "<prefab>/<n>/<id>")`, where `n` counts the spawns of the run ([`Spawns::counter`]); no
//!   thread, clock or load decides them, so they are the same at any thread count, in a replay
//!   and after a load. The counter is the section `spawns` of a save, written only above zero.
//! - **Cost:** a prefab is flattened once, at its first spawn, and kept.
//! - **Limit:** [`SPAWN_LIMIT`] spawns a tick; more are refused with `ATL-SCENE-0027`.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{err, AtlasError, Result};
use atlas_ecs::{Entity, World};
use atlas_math::{Quat, Transform, Vec3};
use atlas_reflect::reflect;
use atlas_scene::errors::{SPAWN_LIMIT as OVER_LIMIT, UNKNOWN_SPAWN};
use atlas_scene::{
    flatten, spawn_copy, spawn_flat_registered, Flat, FlattenLimits, LocalTransform, Parent,
    PrefabLibrary, Registry, PROPAGATE_SYSTEM,
};
use atlas_sim::{Simulation, System};

/// The name of the step of a tick that carries out the requests.
pub const SPAWN_SYSTEM: &str = "spawns"; // fixed: the system name of section 11.4
/// The most spawns a tick carries out; more are refused with `ATL-SCENE-0027`.
pub const SPAWN_LIMIT: usize = 4096; // fixed: scene-prefabs-and-overrides section 11.4
/// After the project's systems and scripts (priority 0), before animation and physics.
const SPAWN_PRIORITY: i32 = i32::MIN + 4; // fixed: above ANIM_PRIORITY, below every system of the project
/// Who asks, in the errors of native code.
const NATIVE: &str = "A system"; // fixed: the caller of `Spawns::spawn`
/// How many prefab names an unknown-prefab warning lists.
const NAMES_SHOWN: usize = 8; // fixed: enough to see a typo, short enough for a line

/// Where a prefab is spawned: a place and a rotation in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Where the prefab's origin goes.
    pub position: Vec3,
    /// The rotation of the prefab around its origin.
    pub rotation: Quat,
}

impl Place {
    /// `position`, not rotated.
    #[must_use]
    pub fn at(position: Vec3) -> Self {
        Self {
            position,
            rotation: Quat::IDENTITY,
        }
    }

    /// `local`, a root of the prefab, moved to this place.
    fn apply(&self, local: Transform) -> Transform {
        Transform {
            translation: self.position + self.rotation * local.translation,
            rotation: self.rotation * local.rotation,
            scale: local.scale,
        }
    }
}

/// On each other root of a spawn with several: the first entity the spawn made, by its two
/// numbers. It is a number and not an entity because it stays good when that entity is gone; a
/// load keeps the numbers of every entity, so a save keeps the link as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SpawnedWith {
    index: u32,
    generation: u32,
}
reflect!(SpawnedWith {
    index: u32,
    generation: u32
});

/// A request of a tick.
enum Request {
    Spawn(String, Place),
    Despawn(Entity),
}

/// What makes the entities of a prefab: the registry of the run's components and the library.
struct Maker {
    registry: Registry,
    /// The fields a spawned row keeps: `transform` and the registered components.
    names: Vec<&'static str>,
    library: PrefabLibrary,
    /// The prefab names, in order.
    known: Vec<String>,
    /// Each prefab flattened at its first spawn, its rows reduced to what is spawned.
    flats: BTreeMap<String, Flat>,
    /// The behaviour scripts of the run.
    #[cfg(any(feature = "ats", feature = "lua"))]
    scripts: crate::script_components::ScriptComponents,
    /// What the entities of each flattened prefab carry of them, by its row.
    #[cfg(any(feature = "ats", feature = "lua"))]
    carried: BTreeMap<String, Vec<(usize, atlas_script::Behaviours)>>,
    /// What the flattened prefabs set and no script takes, until the step of the spawns tells it.
    #[cfg(any(feature = "ats", feature = "lua"))]
    warnings: Vec<atlas_core::Diagnostic>,
}

impl Maker {
    /// The flattened `prefab`, flattened now if it is its first spawn.
    fn flat(&mut self, prefab: &str) -> Result<&Flat> {
        if !self.flats.contains_key(prefab) {
            let root = self
                .library
                .get(prefab)
                .ok_or_else(|| unknown(NATIVE, prefab, &self.known))?;
            let mut flat = flatten(root, &self.library, &FlattenLimits::default())?;
            #[cfg(any(feature = "ats", feature = "lua"))]
            {
                let mut carried = Vec::new();
                for (row, entity) in flat.entities.iter().enumerate() {
                    let id = format!("{prefab}/{}", entity.id.as_str());
                    let found = self
                        .scripts
                        .of_row(&id, &entity.fields, &mut self.warnings)?;
                    carried.extend(found.map(|found| (row, found)));
                }
                self.carried.insert(prefab.to_owned(), carried);
            }
            let names = &self.names;
            for entity in &mut flat.entities {
                entity
                    .fields
                    .retain(|(name, _)| name == "transform" || names.contains(&name.as_str()));
            }
            self.flats.insert(prefab.to_owned(), flat);
        }
        self.flats
            .get(prefab)
            .ok_or_else(|| AtlasError::Internal("a flattened prefab was lost".into()))
    }
}

/// `ATL-SCENE-0026`: `caller` asked for `prefab`, which `known` does not have.
pub(crate) fn unknown(caller: &str, prefab: &str, known: &[String]) -> AtlasError {
    let mut names: Vec<&str> = known.iter().take(NAMES_SHOWN).map(String::as_str).collect();
    if known.len() > NAMES_SHOWN {
        names.push("...");
    }
    let names = if names.is_empty() {
        "none".to_owned()
    } else {
        names.join(", ")
    };
    err!(
        UNKNOWN_SPAWN,
        caller = caller,
        prefab = prefab,
        known = names
    )
}

/// The spawns and despawns asked of a run, the counter of its spawns, and what makes them.
pub struct Spawns {
    requests: Vec<Request>,
    /// Spawns asked in the tick so far (queued and carried out at once).
    asked: usize,
    counter: u64,
    made: Vec<Entity>,
    maker: Maker,
}

impl std::fmt::Debug for Spawns {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Spawns")
            .field("requests", &self.requests.len())
            .field("counter", &self.counter)
            .finish_non_exhaustive()
    }
}

impl Spawns {
    /// The spawns of a run whose prefabs are `library` (their names `known`), whose components
    /// `registry` builds from the fields `names`.
    pub(crate) fn new(
        registry: Registry,
        names: Vec<&'static str>,
        library: PrefabLibrary,
        known: Vec<String>,
    ) -> Self {
        Self {
            requests: Vec::new(),
            asked: 0,
            counter: 0,
            made: Vec::new(),
            maker: Maker {
                registry,
                names,
                library,
                known,
                flats: BTreeMap::new(),
                #[cfg(any(feature = "ats", feature = "lua"))]
                scripts: crate::script_components::ScriptComponents::default(),
                #[cfg(any(feature = "ats", feature = "lua"))]
                carried: BTreeMap::new(),
                #[cfg(any(feature = "ats", feature = "lua"))]
                warnings: Vec::new(),
            },
        }
    }

    /// The same, whose entities carry the behaviour scripts `scripts`.
    #[cfg(any(feature = "ats", feature = "lua"))]
    pub(crate) fn with_scripts(
        mut self,
        scripts: crate::script_components::ScriptComponents,
    ) -> Self {
        self.maker.scripts = scripts;
        self
    }

    /// Asks for `prefab` at `at`: it is made in the step [`SPAWN_SYSTEM`] of this tick, or of
    /// the next one when the asking system runs after it.
    ///
    /// # Errors
    /// `ATL-SCENE-0026` for a prefab the run does not have, `ATL-SCENE-0027` past
    /// [`SPAWN_LIMIT`] spawns in a tick; nothing is asked then.
    pub fn spawn(&mut self, prefab: &str, at: Place) -> Result<()> {
        self.check(NATIVE, prefab, 0)?;
        self.asked += 1;
        self.requests.push(Request::Spawn(prefab.to_owned(), at));
        Ok(())
    }

    /// Asks for `entity` and everything under it to go, in the order of the requests. For the
    /// first entity of a spawn (the one [`Spawns::made`] gives) everything that spawn made and
    /// that still lives goes, also when that entity is gone already.
    pub fn despawn(&mut self, entity: Entity) {
        self.requests.push(Request::Despawn(entity));
    }

    /// Whether the run has the prefab `prefab`.
    #[must_use]
    pub fn has(&self, prefab: &str) -> bool {
        self.maker.library.get(prefab).is_some()
    }

    /// The spawns carried out in the run so far (a load sets it to the save's).
    #[must_use]
    pub fn counter(&self) -> u64 {
        self.counter
    }

    /// The first entity of each spawn the last step carried out, in the order asked (a prefab
    /// without entities has none).
    #[must_use]
    pub fn made(&self) -> &[Entity] {
        &self.made
    }

    /// Refuses `prefab` when the run does not have it or the tick has had its spawns, with
    /// `queued` more asked and not yet counted.
    pub(crate) fn check(&self, caller: &str, prefab: &str, queued: usize) -> Result<()> {
        if !self.has(prefab) {
            return Err(unknown(caller, prefab, &self.maker.known));
        }
        if self.asked + queued >= SPAWN_LIMIT {
            return Err(err!(
                OVER_LIMIT,
                caller = caller,
                limit = SPAWN_LIMIT,
                prefab = prefab
            ));
        }
        Ok(())
    }

    /// How many entities a spawn of `prefab` makes (flattening it at its first spawn).
    ///
    /// # Errors
    /// The errors of flattening the prefab.
    #[cfg(any(feature = "ats", feature = "lua"))]
    pub(crate) fn size(&mut self, prefab: &str) -> Result<usize> {
        Ok(self.maker.flat(prefab)?.entities.len())
    }

    /// Counts a spawn carried out at once (from a script) against the limit of the tick.
    #[cfg(any(feature = "ats", feature = "lua"))]
    pub(crate) fn count_one(&mut self) {
        self.asked += 1;
    }

    /// Makes `prefab` at `at` now, after [`Spawns::check`]; gives its first entity.
    ///
    /// # Errors
    /// The errors of flattening and spawning the prefab (`ATL-SCENE-*`); nothing is made then.
    pub(crate) fn make(
        &mut self,
        world: &mut World,
        prefab: &str,
        at: Place,
    ) -> Result<Option<Entity>> {
        let key = format!("{prefab}/{}", self.counter);
        let copy = spawn_copy(self.maker.flat(prefab)?, &key)?;
        let made = spawn_flat_registered(world, &copy, &self.maker.registry)?;
        #[cfg(any(feature = "ats", feature = "lua"))]
        for (row, carried) in self.maker.carried.get(prefab).into_iter().flatten() {
            if let Some(&entity) = made.get(*row) {
                world.insert(entity, carried.clone());
            }
        }
        self.counter += 1;
        let first = made.first().copied();
        for &entity in &made {
            if world.get::<Parent>(entity).is_some() {
                continue;
            }
            match world.get_mut::<LocalTransform>(entity) {
                Some(local) => local.0 = at.apply(local.0),
                None => {
                    world.insert(entity, LocalTransform(at.apply(Transform::default())));
                }
            }
            if let Some(first) = first.filter(|first| *first != entity) {
                let (index, generation) = (first.index(), first.generation());
                world.insert(entity, SpawnedWith { index, generation });
            }
        }
        Ok(first)
    }

    /// Puts the counter of a save in place, with no request waiting, as at the start of a run.
    #[cfg(feature = "saves")]
    pub(crate) fn restore(&mut self, counter: u64) {
        self.counter = counter;
        self.requests.clear();
        self.made.clear();
        self.asked = 0;
    }

    /// Carries out the requests of the tick in order, and starts the count of the next tick.
    ///
    /// # Errors
    /// The first spawn that fails; the requests after it are dropped.
    pub(crate) fn carry_out(&mut self, world: &mut World) -> Result<()> {
        self.made.clear();
        self.asked = 0;
        for request in std::mem::take(&mut self.requests) {
            match request {
                Request::Spawn(prefab, at) => {
                    if let Some(first) = self.make(world, &prefab, at)? {
                        self.made.push(first);
                    }
                }
                Request::Despawn(entity) => {
                    despawn_tree(world, entity.index(), entity.generation())?;
                }
            }
        }
        Ok(())
    }

    /// A world with one copy of each prefab that builds, for what the run must decide at load
    /// from its prefabs (a body turns physics on, the materials its colliders name).
    #[cfg(feature = "physics")]
    pub(crate) fn sample_world(&mut self) -> World {
        for name in self.maker.known.clone() {
            // A prefab that does not flatten is refused at its spawn, not at load.
            let _refused = self.maker.flat(&name);
        }
        let mut world = World::new();
        for flat in self.maker.flats.values() {
            let _refused = spawn_flat_registered(&mut world, flat, &self.maker.registry);
        }
        world
    }
}

/// Removes the entity of these two numbers, every entity under it (by `Parent`) and, for each
/// one that was the first of a spawn, the other roots of that spawn with what is under them. The
/// entity itself goes first and the rest in entity order, so the slots are freed in the same
/// order in every run. When it is gone already, the other roots of its spawn go all the same.
///
/// # Errors
/// A failed query.
pub(crate) fn despawn_tree(world: &mut World, index: u32, generation: u32) -> Result<()> {
    let numbers = |entity: Entity| (entity.index(), entity.generation());
    let mut follow: BTreeMap<(u32, u32), Vec<Entity>> = BTreeMap::new();
    world.for_each::<(&SpawnedWith,)>(|entity, (with,)| {
        let first = (with.index, with.generation);
        follow.entry(first).or_default().push(entity);
    })?;
    let named = world.live_entity(index, generation);
    if named.is_none() && !follow.contains_key(&(index, generation)) {
        return Ok(());
    }
    world.for_each::<(&Parent,)>(|entity, (parent,)| {
        follow.entry(numbers(parent.0)).or_default().push(entity);
    })?;
    // Each once: an entity may follow two others, and parents may make a loop.
    let mut going = BTreeSet::new();
    let mut stack = vec![(index, generation)];
    while let Some(at) = stack.pop() {
        for &entity in follow.get(&at).into_iter().flatten() {
            if going.insert(entity) {
                stack.push(numbers(entity));
            }
        }
    }
    if let Some(named) = named {
        world.despawn(named);
    }
    for entity in going {
        world.despawn(entity);
    }
    Ok(())
}

/// Puts `spawns` in the run of `sim` with the step that carries out its requests.
pub(crate) fn add_spawns(sim: &mut Simulation, spawns: Spawns) {
    sim.resources.insert(spawns);
    sim.add(
        System::new(SPAWN_SYSTEM, |ctx| {
            match ctx.resources.get_mut::<Spawns>() {
                Some(spawns) => {
                    let done = spawns.carry_out(ctx.world);
                    #[cfg(any(feature = "ats", feature = "lua"))]
                    for warning in spawns.maker.warnings.drain(..) {
                        ctx.diagnostics.report(warning);
                    }
                    done
                }
                None => Ok(()),
            }
        })
        .before(PROPAGATE_SYSTEM)
        .priority(SPAWN_PRIORITY),
    );
}

#[cfg(test)]
#[path = "spawns_tests.rs"]
mod tests;

#[cfg(test)]
#[cfg(all(feature = "ats", feature = "lua"))]
#[path = "script_spawn_tests.rs"]
mod script_tests;

#[cfg(test)]
#[cfg(all(feature = "ats", feature = "lua"))]
#[path = "script_preload_tests.rs"]
mod script_preload_tests;
