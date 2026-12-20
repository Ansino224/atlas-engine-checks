//! Saves in a project run (feature `saves`, on by default; save-games design slices 1 to 4).
//!
//! A run of a project folder keeps its slots in `<project>/.atlas/saves/` ([`SAVES_FOLDER`]), a
//! run of a pack in the user's data folder (`<user>/<project>/saves/`, see
//! [`Writes`](crate::Writes)); one `atlas-save` file per slot with three generations, written for the game named by the manifest. What a save
//! holds is what the sound assets remember (with the feature `audio`) and the world section: every entity with its exact identifier, the persisted components
//! of the run (the engine's and the project's, every reflected type not marked `Derived`), the
//! scene ids, the transforms and the parent links. A load rebuilds what is derived from them
//! at once: the world matrices (propagation), the parts each entity draws (by scene id) and the
//! physics bodies (at their saved poses, at rest), and the world generation rises so every
//! system that keeps state about the world reads it again.
//!
//! Four ways in: [`ProjectRun::save_slot`] and the other calls between ticks; the
//! [`SaveRequests`] resource from a system; `save_slot`, `load_slot`, `delete_slot` and
//! `slot_exists` from `.as` and Lua scripts. A request made inside a tick is carried out right
//! after it, before the run's sound and interface steps, so a save captures the world on the
//! tick boundary; a request that fails is a diagnostic of the run. No system is added: a run
//! that never saves pays nothing per tick.

use std::any::Any;

use atlas_core::{err, AtlasError, Resources, Result};
use atlas_ecs::World;
use atlas_reflect::{Describe, Persistence, Reflect, TypeInfo, TypeRegistry, Value};
use atlas_save::errors::BAD_WORLD;
use atlas_save::{capture_world, restore_world, EntityRef, SaveFile, SaveSlots, SlotInfo};
use atlas_scene::{LocalTransform, Parent};

use crate::project::{ProjectRun, SceneId};
use crate::Drawable;

/// Where a run of a project folder keeps its save slots, under the project folder.
pub const SAVES_FOLDER: &str = crate::content::PROJECT_SAVES; // fixed: next to the run's reports; a pack run writes to the user folder
/// The section of a save that holds the world.
const WORLD_SECTION: &str = "world"; // fixed: the section name of the world
/// The section of a save that holds what the sound assets remember (AU-P5a).
#[cfg(feature = "audio")]
const SOUND_SECTION: &str = "sounds"; // fixed: the section name of the sound state

/// A save request, carried out at the end of the tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveRequest {
    /// Save the world to the slot.
    Save(String),
    /// Load the world of the slot.
    Load(String),
    /// Delete every file of the slot.
    Delete(String),
}

/// The save requests of a tick, a resource of the run's simulation
/// (`ctx.resources.get_mut::<SaveRequests>()`), carried out in order right after the tick.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SaveRequests(pub Vec<SaveRequest>);

impl SaveRequests {
    /// Asks to save the world to `slot`.
    pub fn save(&mut self, slot: &str) {
        self.0.push(SaveRequest::Save(slot.to_owned()));
    }

    /// Asks to load the world of `slot`.
    pub fn load(&mut self, slot: &str) {
        self.0.push(SaveRequest::Load(slot.to_owned()));
    }

    /// Asks to delete `slot`.
    pub fn delete(&mut self, slot: &str) {
        self.0.push(SaveRequest::Delete(slot.to_owned()));
    }
}

/// Registers one component type of the project in the registry of the run's saves.
pub(crate) type Registrar = fn(&mut TypeRegistry) -> Result<()>;

/// The [`Registrar`] of `T`.
pub(crate) fn registrar<T: Describe + Default>() -> Registrar {
    |types| types.register_component::<T>()
}

/// The saves of a run: its slots, the types a save keeps and the declared entity references.
pub(crate) struct SaveService {
    slots: SaveSlots,
    types: TypeRegistry,
    refs: Vec<EntityRef>,
}

/// The scene id is the identity of an entity in the run: saved as its text.
impl Reflect for SceneId {
    fn to_value(&self) -> Value {
        Value::Str(self.0.clone())
    }

    fn apply(&mut self, value: &Value) -> Result<()> {
        match value {
            Value::Str(id) => {
                self.0.clone_from(id);
                Ok(())
            }
            other => Err(AtlasError::InvalidArgument(format!(
                "expected the text of a scene id, got {other:?}"
            ))),
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

impl Describe for SceneId {
    const PERSISTENCE: Persistence = Persistence::Persisted;

    fn type_info() -> TypeInfo {
        TypeInfo::new("SceneId", Vec::new())
    }
}

/// Adds the saves of a run to `sim`: the slots of `game` in the folder `saves`, the project's components
/// (`registrars`) with the scene id and the transform, the parent links and the
/// [`SaveRequests`] resource.
///
/// # Errors
/// A component name taken by two types.
pub(crate) fn add_saves(
    sim: &mut atlas_sim::Simulation,
    registrars: &[Registrar],
    saves: &std::path::Path,
    game: &str,
) -> Result<()> {
    let mut types = TypeRegistry::new();
    for register in registrars {
        register(&mut types)?;
    }
    types.register_component::<SceneId>()?;
    types.register_component::<LocalTransform>()?;
    sim.resources.insert(SaveService {
        slots: SaveSlots::new(saves.to_path_buf(), game),
        types,
        refs: vec![EntityRef::new::<Parent>("Parent", |p| p.0, Parent)],
    });
    sim.resources.insert(SaveRequests::default());
    Ok(())
}

fn no_saves() -> AtlasError {
    AtlasError::NotFound("the saves of the run".to_owned())
}

/// Carries out the requests of the tick that just ran, in order; a failure is a diagnostic.
pub(crate) fn after_tick(run: &mut ProjectRun) {
    let tick = run.ticks().saturating_sub(1);
    let sim = run.host.sim_mut();
    let Some(requests) = sim.resources.get_mut::<SaveRequests>() else {
        return;
    };
    for request in std::mem::take(&mut requests.0) {
        let done = match &request {
            SaveRequest::Save(slot) => save(&sim.world, &sim.resources, slot),
            SaveRequest::Load(slot) => load(&mut sim.world, &mut sim.resources, slot),
            SaveRequest::Delete(slot) => delete(&sim.resources, slot).map(|_| ()),
        };
        if let Err(error) = done {
            let diagnostic = error
                .to_diagnostic()
                .with_context("tick", tick.to_string())
                .with_subject(format!("save:{request:?}"));
            sim.diagnostics.report(diagnostic);
        }
    }
}

/// Seconds since 1970 for the header (0 when the clock is before it).
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn save(world: &World, resources: &Resources, slot: &str) -> Result<()> {
    let service = resources.get::<SaveService>().ok_or_else(no_saves)?;
    let mut file = SaveFile::new(service.slots.game(), slot)
        .with_time(now())
        .with_tick(world.tick());
    file.add_section(
        WORLD_SECTION,
        capture_world(world, &service.types, &service.refs)?,
    );
    #[cfg(feature = "audio")]
    if let Some(book) = resources.get::<atlas_audio::SoundBook>() {
        let state = crate::sound_state::sound_state_text(&book.memory())?;
        file.add_section(SOUND_SECTION, state.into_bytes());
    }
    service.slots.write(&file)
}

fn load(world: &mut World, resources: &mut Resources, slot: &str) -> Result<()> {
    let service = resources.get::<SaveService>().ok_or_else(no_saves)?;
    let loaded = service.slots.read(slot)?;
    let bytes = loaded
        .file
        .section(WORLD_SECTION)
        .ok_or_else(|| err!(BAD_WORLD, file = slot, reason = "it has no world section"))?;
    // A save of a run without sound has no such section: every asset starts again.
    #[cfg(feature = "audio")]
    let sounds = match loaded.file.section(SOUND_SECTION) {
        Some(bytes) => crate::sound_state::sound_state_of(slot, bytes)?,
        None => std::collections::BTreeMap::new(),
    };
    let mut restored = restore_world(slot, bytes, &service.types, &service.refs)?.world;
    carry_drawables(world, &mut restored)?;
    let _ = world.replace(restored);
    atlas_scene::propagate(world)?;
    #[cfg(feature = "physics")]
    if let Some(physics) = resources.get_mut::<crate::physics::Physics>() {
        let _refused = physics.rebuild(world)?;
    }
    #[cfg(feature = "audio")]
    if let Some(book) = resources.get_mut::<atlas_audio::SoundBook>() {
        book.restore(sounds);
    }
    Ok(())
}

fn delete(resources: &Resources, slot: &str) -> Result<bool> {
    resources
        .get::<SaveService>()
        .ok_or_else(no_saves)?
        .slots
        .delete(slot)
}

/// Gives each entity of `to` the parts its scene id draws in `from` (they were resolved from the
/// scene document at load and are not saved).
fn carry_drawables(from: &mut World, to: &mut World) -> Result<()> {
    let mut parts = std::collections::BTreeMap::new();
    from.for_each::<(&SceneId, &Drawable)>(|_, (id, drawable)| {
        parts.insert(id.0.clone(), drawable.clone());
    })?;
    let mut targets = Vec::new();
    to.for_each::<(&SceneId,)>(|entity, (id,)| {
        if let Some(drawable) = parts.remove(&id.0) {
            targets.push((entity, drawable));
        }
    })?;
    for (entity, drawable) in targets {
        to.insert(entity, drawable);
    }
    Ok(())
}

/// The saves of `.as` and Lua scripts in one tick: a request with a good slot name is taken and
/// waits until the script call ends well, then joins the tick's [`SaveRequests`].
#[cfg(any(feature = "scripts", feature = "lua"))]
pub(crate) struct ScriptSaves {
    slots: SaveSlots,
    asked: std::cell::RefCell<Vec<SaveRequest>>,
}

#[cfg(any(feature = "scripts", feature = "lua"))]
impl ScriptSaves {
    /// The saves of the run, or `None` when it has none.
    pub(crate) fn new(resources: &Resources) -> Option<Self> {
        resources.get::<SaveService>().map(|service| Self {
            slots: service.slots.clone(),
            asked: std::cell::RefCell::default(),
        })
    }

    /// Adds the requests of the calls that ended well to the tick's [`SaveRequests`].
    pub(crate) fn finish(self, resources: &mut Resources) {
        if let Some(requests) = resources.get_mut::<SaveRequests>() {
            requests.0.extend(self.asked.into_inner());
        }
    }
}

#[cfg(any(feature = "scripts", feature = "lua"))]
impl atlas_script_as::Saves for ScriptSaves {
    fn accepts(&self, slot: &str) -> bool {
        atlas_save::check_slot_name(slot).is_ok()
    }

    fn exists(&self, slot: &str) -> bool {
        self.slots.exists(slot)
    }

    fn send(&self, calls: Vec<atlas_script_as::SaveCall>) {
        use atlas_script_as::SaveCall;
        self.asked
            .borrow_mut()
            .extend(calls.into_iter().map(|call| match call {
                SaveCall::Save(slot) => SaveRequest::Save(slot),
                SaveCall::Load(slot) => SaveRequest::Load(slot),
                SaveCall::Delete(slot) => SaveRequest::Delete(slot),
            }));
    }
}

impl ProjectRun {
    /// Saves the world to `slot` now (between ticks).
    ///
    /// # Errors
    /// The errors of `atlas_save::SaveSlots::write` (`ATL-SAVE-0005`, `0006`, `0008`).
    pub fn save_slot(&self, slot: &str) -> Result<()> {
        let sim = self.host.sim();
        save(&sim.world, &sim.resources, slot)
    }

    /// Loads the world of `slot` now (between ticks), with its derived data rebuilt.
    ///
    /// # Errors
    /// `ATL-SAVE-0007` for an empty slot; the errors of reading the newest readable file
    /// (`ATL-SAVE-0001` to `0005`, `0009`) and of restoring its world (`ATL-SAVE-0010`).
    pub fn load_slot(&mut self, slot: &str) -> Result<()> {
        let sim = self.host.sim_mut();
        load(&mut sim.world, &mut sim.resources, slot)
    }

    /// The run's slots in name order, each with the header of its newest readable file.
    ///
    /// # Errors
    /// `ATL-SAVE-0008` when the folder cannot be listed.
    pub fn save_slots(&self) -> Result<Vec<SlotInfo>> {
        self.host
            .sim()
            .resources
            .get::<SaveService>()
            .ok_or_else(no_saves)?
            .slots
            .list()
    }

    /// Deletes every file of `slot`; `false` when it had none.
    ///
    /// # Errors
    /// `ATL-SAVE-0006` for a bad slot name; `ATL-SAVE-0008` when a file cannot be removed.
    pub fn delete_slot(&self, slot: &str) -> Result<bool> {
        delete(&self.host.sim().resources, slot)
    }

    /// The world hash (`atlas_replay::hash_world`) over the components a save keeps: equal
    /// before a save and after its load.
    #[must_use]
    pub fn world_hash(&self) -> u64 {
        let sim = self.host.sim();
        sim.resources.get::<SaveService>().map_or(0, |service| {
            atlas_replay::hash_world(&sim.world, &service.types)
        })
    }
}
