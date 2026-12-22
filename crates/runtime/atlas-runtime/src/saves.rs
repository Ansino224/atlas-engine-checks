//! Saves in a project run (feature `saves`, on by default; save-games design slices 1 to 4).
//!
//! A run of a project folder keeps its slots in `<project>/.atlas/saves/` ([`SAVES_FOLDER`]), a
//! run of a pack in the user's data folder (`<user>/<project>/saves/`, see
//! [`Writes`](crate::Writes)), and a replay in a folder of its own (`replay_slots`); one
//! `atlas-save` file per slot with three generations, written for the game named by the
//! manifest. What a save holds is the list of sections of [`run_state`]: the world section
//! (every entity with its exact identifier, the persisted components of the run, the engine's
//! and the project's, every reflected type not marked `Derived`, the scene ids, the transforms
//! and the parent links), what the sound assets remember (with the feature `audio`), and the
//! two sections named below. A load rebuilds what is derived from the world
//! at once: the world matrices (propagation), the parts each entity draws (by scene id) and the
//! physics bodies (at their saved places, with the velocities, sleep and character states of the
//! section `physics`, `physics_state`), and the world generation rises so every
//! system that keeps state about the world reads it again. The game values of the scripts
//! ([`GameState`](crate::GameState)) are the section `game` (`game_state`), written only when the
//! run holds some; a save without it loads with none.
//!
//! Four ways in: [`ProjectRun::save_slot`] and the other calls between ticks; the
//! [`SaveRequests`] resource from a system; `save_slot`, `load_slot`, `delete_slot` and
//! `slot_exists` from `.as` and Lua scripts. A request made inside a tick is carried out right
//! after it, before the run's sound and interface steps, so a save captures the world on the
//! tick boundary; a request that fails is a diagnostic of the run. No system is added: a run
//! that never saves pays nothing per tick.

use std::any::Any;

use atlas_core::{AtlasError, Result};
use atlas_reflect::{Describe, Persistence, Reflect, TypeInfo, TypeRegistry, Value};
use atlas_save::{EntityRef, SaveFile, SaveSlots, SlotInfo};
use atlas_scene::{LocalTransform, Parent};

use crate::project::{ProjectRun, SceneId};
use crate::replay_slots::{self, SlotCopies, SlotReplay, SlotWatch};
use crate::run_state::{self, RunState};

/// Where a run of a project folder keeps its save slots, under the project folder.
pub const SAVES_FOLDER: &str = crate::content::PROJECT_SAVES; // fixed: next to the run's reports; a pack run writes to the user folder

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
    /// The slots the run reads and writes: its own, or those of its replay.
    pub(crate) slots: SaveSlots,
    pub(crate) types: TypeRegistry,
    pub(crate) refs: Vec<EntityRef>,
    /// What a recording and a replay follow of the slots.
    pub(crate) watch: SlotWatch,
    /// The copies of the last recording, until they are taken.
    pub(crate) copies: SlotCopies,
    /// The slots of the replay in progress.
    pub(crate) replay: Option<SlotReplay>,
    /// What a run of a project folder without an id says at its first save: an export of the
    /// project is refused until it has one.
    no_id: Option<atlas_core::Diagnostic>,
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

/// Adds the saves of a run to `sim`: its `slots`, the project's components (`registrars`) with the
/// scene id and the transform, the parent links and the [`SaveRequests`] resource. `no_id` is a
/// warning of the first save.
///
/// # Errors
/// A component name taken by two types.
pub(crate) fn add_saves(
    sim: &mut atlas_sim::Simulation,
    registrars: &[Registrar],
    slots: SaveSlots,
    no_id: Option<&AtlasError>,
) -> Result<()> {
    let mut types = TypeRegistry::new();
    for register in registrars {
        register(&mut types)?;
    }
    types.register_component::<SceneId>()?;
    types.register_component::<LocalTransform>()?;
    // The look of an entity made in a run is state (SPN-2). The scene's own entities do not
    // carry these components, and an empty column is not hashed, so a scene keeps its hash.
    types.register_component::<atlas_scene::Look>()?;
    types.register_component::<atlas_scene::Mesh>()?;
    types.register_component::<atlas_scene::Light>()?;
    sim.resources.insert(SaveService {
        slots,
        types,
        refs: vec![EntityRef::new::<Parent>("Parent", |p| p.0, Parent)],
        watch: SlotWatch::default(),
        copies: SlotCopies::default(),
        replay: None,
        no_id: no_id.map(|error| {
            let mut warning = error.to_diagnostic();
            warning.severity = atlas_core::Severity::Warning;
            warning
        }),
    });
    sim.resources.insert(SaveRequests::default());
    Ok(())
}

pub(crate) fn no_saves() -> AtlasError {
    AtlasError::NotFound("the saves of the run".to_owned())
}

/// Reports that `request` failed at `tick`.
pub(crate) fn report(
    sim: &atlas_sim::Simulation,
    error: &AtlasError,
    tick: u64,
    request: &SaveRequest,
) {
    let diagnostic = error
        .to_diagnostic()
        .with_context("tick", tick.to_string())
        .with_subject(format!("save:{request:?}"));
    sim.diagnostics.report(diagnostic);
}

/// Carries out the requests of the tick that just ran, in order (a failure is a diagnostic), and
/// gives a recording what the tick found in the slots.
///
/// # Errors
/// The recorder refuses an event (never for the tick that just ran).
pub(crate) fn after_tick(run: &mut ProjectRun) -> Result<()> {
    let tick = run.ticks().saturating_sub(1);
    let sim = run.host.sim_mut();
    let Some(requests) = sim.resources.get_mut::<SaveRequests>() else {
        return Ok(());
    };
    for request in std::mem::take(&mut requests.0) {
        if let Err(error) = carry_out(sim, &request) {
            report(sim, &error, tick, &request);
        }
    }
    replay_slots::settle(run, tick)
}

/// Seconds since 1970 for the header (0 when the clock is before it).
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn save(sim: &atlas_sim::Simulation, slot: &str) -> Result<()> {
    let service = sim.resources.get::<SaveService>().ok_or_else(no_saves)?;
    let mut file = SaveFile::new(service.slots.game(), slot)
        .with_id(service.slots.id())
        .with_time(now())
        .with_tick(sim.world.tick());
    for (name, bytes) in RunState::capture(sim)?.into_sections() {
        file.add_section(name, bytes);
    }
    service.slots.write(&file)
}

/// Loads `slot` into the run; the warning names the parts of the run the save does not hold.
fn load(sim: &mut atlas_sim::Simulation, slot: &str) -> Result<Vec<atlas_core::Diagnostic>> {
    let service = sim.resources.get::<SaveService>().ok_or_else(no_saves)?;
    let loaded = service.slots.read(slot)?;
    run_state::restore(sim, slot, |name| loaded.file.section(name))
}

/// Carries out `request` now; whether a delete found a file (`true` for the others).
fn carry_out(sim: &mut atlas_sim::Simulation, request: &SaveRequest) -> Result<bool> {
    let service = sim.resources.get::<SaveService>().ok_or_else(no_saves)?;
    let watch = service.watch.clone();
    match request {
        SaveRequest::Save(slot) => {
            save(sim, slot)?;
            watch.wrote(slot);
            let service = sim.resources.get_mut::<SaveService>();
            // A replay repeats what the recorded run said.
            let first = service.filter(|s| s.replay.is_none());
            if let Some(warning) = first.and_then(|s| s.no_id.take()) {
                sim.diagnostics.report(warning);
            }
            Ok(true)
        }
        SaveRequest::Load(slot) => {
            watch.look(&service.slots, slot);
            for warning in load(sim, slot)? {
                sim.diagnostics.report(warning);
            }
            Ok(true)
        }
        SaveRequest::Delete(slot) => {
            let removed = service.slots.delete(slot)?;
            watch.wrote(slot);
            Ok(removed)
        }
    }
}

/// The saves of `.as` and Lua scripts in one tick: a request with a good slot name is taken and
/// waits until the script call ends well, then joins the tick's [`SaveRequests`]. A load of a
/// slot with no save is not taken: the call says `false` (the script can test it) and the run
/// logs `ATL-SAVE-0007` as a warning of the script's system (repeats merge into its count), so
/// it never pauses or ends the run.
#[cfg(any(feature = "scripts", feature = "lua"))]
pub(crate) struct ScriptSaves<'a> {
    slots: SaveSlots,
    watch: SlotWatch,
    asked: std::cell::RefCell<Vec<SaveRequest>>,
    diagnostics: &'a atlas_core::Diagnostics,
    system: &'a str,
}

#[cfg(any(feature = "scripts", feature = "lua"))]
impl<'a> ScriptSaves<'a> {
    /// The saves of the run for the script system `system`, or `None` when the run has none.
    pub(crate) fn new(
        resources: &atlas_core::Resources,
        diagnostics: &'a atlas_core::Diagnostics,
        system: &'a str,
    ) -> Option<Self> {
        resources.get::<SaveService>().map(|service| Self {
            slots: service.slots.clone(),
            watch: service.watch.clone(),
            asked: std::cell::RefCell::default(),
            diagnostics,
            system,
        })
    }

    /// Adds the requests of the calls that ended well to the tick's [`SaveRequests`].
    pub(crate) fn finish(self, resources: &mut atlas_core::Resources) {
        if let Some(requests) = resources.get_mut::<SaveRequests>() {
            requests.0.extend(self.asked.into_inner());
        }
    }
}

#[cfg(any(feature = "scripts", feature = "lua"))]
impl atlas_script_as::Saves for ScriptSaves<'_> {
    fn takes(&self, call: &atlas_script_as::SaveCall) -> bool {
        use atlas_script_as::SaveCall;
        let (SaveCall::Save(slot) | SaveCall::Load(slot) | SaveCall::Delete(slot)) = call;
        if atlas_save::check_slot_name(slot).is_err() {
            return false;
        }
        if matches!(call, SaveCall::Load(_)) && !self.exists(slot) {
            let mut diagnostic =
                atlas_core::err!(atlas_save::errors::NO_SAVE, slot = slot).to_diagnostic();
            diagnostic.severity = atlas_core::Severity::Warning;
            self.diagnostics.report(
                diagnostic
                    .with_context("system", self.system.to_owned())
                    .with_subject(format!("save:{slot}")),
            );
            return false;
        }
        true
    }

    fn exists(&self, slot: &str) -> bool {
        self.watch.look(&self.slots, slot);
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
    /// The errors of `atlas_save::SaveSlots::write` (`ATL-SAVE-0005`, `0006`, `0008`, `0009`).
    pub fn save_slot(&mut self, slot: &str) -> Result<()> {
        self.slot_call(&SaveRequest::Save(slot.to_owned()))
            .map(|_| ())
    }

    /// Carries out `request` between ticks; a recording in progress keeps one that did its work
    /// as an event of the next tick, and the replay makes it there.
    pub(crate) fn slot_call(&mut self, request: &SaveRequest) -> Result<bool> {
        let tick = self.ticks();
        let done = carry_out(self.host.sim_mut(), request);
        replay_slots::settle(self, tick)?;
        let done = done?;
        // A loaded world is drawn and lit at once, its made entities too.
        if matches!(request, SaveRequest::Load(_)) {
            self.resolve_looks()?;
        }
        replay_slots::record_call(self, tick, request)?;
        Ok(done)
    }

    /// Loads the world of `slot` now (between ticks), with its derived data rebuilt.
    ///
    /// # Errors
    /// `ATL-SAVE-0007` for an empty slot; the errors of reading the newest readable file
    /// (`ATL-SAVE-0001` to `0005`, `0009`) and of restoring its world (`ATL-SAVE-0010`).
    pub fn load_slot(&mut self, slot: &str) -> Result<()> {
        self.slot_call(&SaveRequest::Load(slot.to_owned()))
            .map(|_| ())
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
    pub fn delete_slot(&mut self, slot: &str) -> Result<bool> {
        self.slot_call(&SaveRequest::Delete(slot.to_owned()))
    }

    /// The world hash (`atlas_replay::hash_world`) over the components a save keeps, with the
    /// game values of the scripts folded in (an empty state adds nothing): equal before a save
    /// and after its load. Only the chunks that changed since the last call are hashed
    /// (`atlas_replay::HashCache`); a debug build compares the value with the full hash.
    ///
    /// # Errors
    /// `ATL-CORE-0007` in a debug build, when a component changed without a change tick.
    pub fn world_hash(&mut self) -> Result<u64> {
        let sim = self.host.sim();
        let world = match sim.resources.get::<SaveService>() {
            None => 0,
            Some(service) => {
                if cfg!(debug_assertions) {
                    self.hashes
                        .hash_compared_on(sim.jobs(), &sim.world, &service.types)?
                } else {
                    self.hashes.hash_on(sim.jobs(), &sim.world, &service.types)
                }
            }
        };
        #[cfg(any(feature = "scripts", feature = "lua"))]
        let world = crate::game_state::fold_hash(world, sim.resources.get::<crate::GameState>());
        Ok(world)
    }
}
