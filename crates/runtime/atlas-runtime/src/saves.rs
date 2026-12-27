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
//! at once: the world matrices (propagation), the parts each entity draws
//! (by its look or its scene id, `ProjectRun::resolve_looks`) and the
//! physics bodies (at their saved places, with the velocities, sleep and character states of the
//! section `physics`, `physics_state`), and the world generation rises so every
//! system that keeps state about the world reads it again. The game values of the scripts
//! ([`GameState`](crate::GameState)) are the section `game` (`game_state`), written only when the
//! run holds some; a save without it loads with none.
//!
//! A save of a save kind (`saves.atl`, `chosen_state`) holds only what the kind lists.
//!
//! Four ways in: [`ProjectRun::save_slot`] and the other calls between ticks; the
//! [`SaveRequests`] resource from a system; `save_slot`, `save_slot_as`, `load_slot`,
//! `delete_slot`, `slot_exists` and `run_from_save` from `.as` and Lua scripts. A request made
//! inside a tick is carried out right after it, before the run's sound and interface steps, so a
//! save captures the world on the tick boundary; a request that fails is a diagnostic of the run.
//! No system is added: a run that never saves pays nothing per tick.

use std::any::Any;
use std::sync::Arc;

use atlas_core::{AtlasError, Result};
use atlas_reflect::{Describe, Persistence, Reflect, TypeInfo, TypeRegistry, Value};
use atlas_save::{EntityRef, SaveFile, SaveSlots, SlotInfo, CHOSEN_SECTION};
use atlas_scene::{LocalTransform, Parent};

use crate::chosen_state::{self, Kinds};
use crate::project::{ProjectRun, SceneId};
use crate::replay_slots::{self, SlotCopies, SlotReplay, SlotWatch};
use crate::run_state::{self, RunState};
use crate::scene_change::{self, Wanted};

/// Where a run of a project folder keeps its save slots, under the project folder.
pub const SAVES_FOLDER: &str = crate::content::PROJECT_SAVES; // fixed: next to the run's reports; a pack run writes to the user folder

/// A save request, carried out at the end of the tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveRequest {
    /// Save the whole run to the slot.
    Save(String),
    /// Save to the slot (the first) what a save kind of the project's `saves.atl` (the second)
    /// keeps.
    SaveAs(String, String),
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
    /// Asks to save the whole run to `slot`.
    pub fn save(&mut self, slot: &str) {
        self.0.push(SaveRequest::Save(slot.to_owned()));
    }

    /// Asks to save to `slot` what the save kind `kind` of the project keeps.
    pub fn save_as(&mut self, slot: &str, kind: &str) {
        self.0
            .push(SaveRequest::SaveAs(slot.to_owned(), kind.to_owned()));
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

/// In the resources of a run that, as it stands, began from the load of a save.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RunFromSave;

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
    /// The save kinds of the project; `None` for a run without them, which pays nothing.
    pub(crate) kinds: Option<Arc<Kinds>>,
    /// The start of the run, for a game whose scripts restart it.
    #[cfg(any(feature = "ats", feature = "lua"))]
    pub(crate) start: crate::restart::Start,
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
    // Which spawn the other roots of a prefab came with (L-runtime-80); a world without one keeps its hash too.
    types.register_component::<crate::spawns::SpawnedWith>()?;
    // The texts scripts gave to labels; the same holds.
    #[cfg(feature = "game-ui")]
    types.register_component::<crate::game_ui::ScreenTexts>()?;
    sim.resources.insert(SaveService {
        slots,
        types,
        refs: vec![EntityRef::new::<Parent>("Parent", |p| p.0, Parent)],
        kinds: None,
        #[cfg(any(feature = "ats", feature = "lua"))]
        start: crate::restart::Start::default(),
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
        match carry_out(sim, &request) {
            Ok(Done::Here(_)) => {}
            Ok(Done::Loaded(wanted)) => run.scenes.wanted = wanted,
            Err(error) => report(sim, &error, tick, &request),
        }
    }
    // Last, so every save of the tick holds the game that asked.
    #[cfg(any(feature = "ats", feature = "lua"))]
    if crate::game_state::take_restart(sim) {
        match crate::restart::restart(sim) {
            Ok(()) => run.scenes.wanted = None,
            Err(error) => {
                let diagnostic = error.to_diagnostic().with_context("tick", tick.to_string());
                sim.diagnostics.report(diagnostic.with_subject("restart"));
            }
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

/// Writes the whole run to `slot`, or what the save kind `kind` keeps.
fn save(sim: &atlas_sim::Simulation, slot: &str, kind: Option<&str>) -> Result<()> {
    let service = sim.resources.get::<SaveService>().ok_or_else(no_saves)?;
    let mut file = SaveFile::new(service.slots.game(), slot)
        .with_id(service.slots.id())
        .with_time(now())
        .with_tick(sim.world.tick());
    if let Some(kind) = kind {
        file.add_section(CHOSEN_SECTION, chosen_state::capture(sim, slot, kind)?);
    } else {
        for (name, bytes) in RunState::capture(sim)?.into_sections() {
            file.add_section(name, bytes);
        }
        scene_change::saved::add(sim, &mut file)?;
    }
    service.slots.write(&file)
}

/// Loads `slot` into the run, or gives the change to the scene it was saved in when the run plays
/// another.
fn load(sim: &mut atlas_sim::Simulation, slot: &str) -> Result<Option<Wanted>> {
    let service = sim.resources.get::<SaveService>().ok_or_else(no_saves)?;
    let file = service.slots.read(slot)?.file;
    match scene_change::saved::elsewhere(sim, slot, file)? {
        Err(wanted) => Ok(Some(wanted)),
        Ok(file) => {
            for warning in put(sim, slot, &file)? {
                sim.diagnostics.report(warning);
            }
            Ok(None)
        }
    }
}

/// Puts the save `file` of `slot` in the run, which plays its scene: a save of the whole run or
/// one of a save kind; the warnings name what the save and the run do not share.
pub(crate) fn put(
    sim: &mut atlas_sim::Simulation,
    slot: &str,
    file: &SaveFile,
) -> Result<Vec<atlas_core::Diagnostic>> {
    let warnings = match file.section(CHOSEN_SECTION) {
        Some(chosen) => chosen_state::restart(sim, slot, chosen)?,
        None => run_state::restore(sim, slot, |name| file.section(name), None)?,
    };
    sim.resources.insert(RunFromSave);
    Ok(warnings)
}

/// The saves of the run of `next` go on where those of `before`, whose place it takes, were: its
/// slots, what a recording and a replay follow of them, and what was said.
pub(crate) fn go_on(next: &mut atlas_sim::Simulation, before: &mut atlas_sim::Simulation) {
    let next = next.resources.get_mut::<SaveService>();
    if let (Some(next), Some(before)) = (next, before.resources.remove::<SaveService>()) {
        next.slots = before.slots;
        next.watch = before.watch;
        next.copies = before.copies;
        next.replay = before.replay;
        next.no_id = before.no_id;
    }
}

/// Saves to `slot` and, at the first save of a run whose project has no id, says so.
fn save_and_tell(
    sim: &mut atlas_sim::Simulation,
    watch: &SlotWatch,
    slot: &str,
    kind: Option<&str>,
) -> Result<Done> {
    save(sim, slot, kind)?;
    watch.wrote(slot);
    // A replay repeats what the recorded run said.
    let service = sim.resources.get_mut::<SaveService>();
    let first = service.filter(|s| s.replay.is_none());
    if let Some(warning) = first.and_then(|s| s.no_id.take()) {
        sim.diagnostics.report(warning);
    }
    Ok(Done::Here(true))
}

/// What came of a request.
enum Done {
    /// It is done; whether a delete found a file (`true` for the others).
    Here(bool),
    /// A load: the game is there, or it is in this scene.
    Loaded(Option<Wanted>),
}

/// Carries out `request` now.
fn carry_out(sim: &mut atlas_sim::Simulation, request: &SaveRequest) -> Result<Done> {
    let service = sim.resources.get::<SaveService>().ok_or_else(no_saves)?;
    let watch = service.watch.clone();
    match request {
        SaveRequest::Save(slot) => save_and_tell(sim, &watch, slot, None),
        SaveRequest::SaveAs(slot, kind) => save_and_tell(sim, &watch, slot, Some(kind)),
        SaveRequest::Load(slot) => {
            watch.look(&service.slots, slot);
            load(sim, slot).map(Done::Loaded)
        }
        SaveRequest::Delete(slot) => {
            let removed = service.slots.delete(slot)?;
            watch.wrote(slot);
            Ok(Done::Here(removed))
        }
    }
}

/// The saves of `.as` and Lua scripts in one tick: a request with a good slot name is taken and
/// waits until the script call ends well, then joins the tick's [`SaveRequests`]. A load of a
/// slot with no save and a save with a kind the project does not have are not taken: the call says
/// `false` (the script can test it) and the run logs `ATL-SAVE-0007` or `ATL-SAVE-0015` as a
/// warning of the script's system (repeats merge into its count), so it never pauses or ends the
/// run.
#[cfg(any(feature = "ats", feature = "lua"))]
pub(crate) struct ScriptSaves<'a> {
    slots: SaveSlots,
    kinds: Option<Arc<Kinds>>,
    from_save: bool,
    watch: SlotWatch,
    asked: std::cell::RefCell<Vec<SaveRequest>>,
    diagnostics: &'a atlas_core::Diagnostics,
    system: &'a str,
}

#[cfg(any(feature = "ats", feature = "lua"))]
impl<'a> ScriptSaves<'a> {
    /// The saves of the run for the script system `system`, or `None` when the run has none.
    pub(crate) fn new(
        resources: &atlas_core::Resources,
        diagnostics: &'a atlas_core::Diagnostics,
        system: &'a str,
    ) -> Option<Self> {
        resources.get::<SaveService>().map(|service| Self {
            slots: service.slots.clone(),
            kinds: service.kinds.clone(),
            from_save: resources.get::<RunFromSave>().is_some(),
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

#[cfg(any(feature = "ats", feature = "lua"))]
impl atlas_script::Saves for ScriptSaves<'_> {
    fn takes(&self, call: &atlas_script::SaveCall) -> bool {
        use atlas_script::SaveCall;
        let (SaveCall::Save(slot)
        | SaveCall::SaveAs(slot, _)
        | SaveCall::Load(slot)
        | SaveCall::Delete(slot)) = call;
        if atlas_save::check_slot_name(slot).is_err() {
            return false;
        }
        let refused = match call {
            SaveCall::SaveAs(_, kind) => chosen_state::find(self.kinds.as_ref(), kind, slot).err(),
            SaveCall::Load(_) if !self.exists(slot) => {
                Some(atlas_core::err!(atlas_save::errors::NO_SAVE, slot = slot))
            }
            _ => None,
        };
        if let Some(error) = refused {
            let mut diagnostic = error.to_diagnostic();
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

    fn began_from_save(&self) -> bool {
        self.from_save
    }

    fn send(&self, calls: Vec<atlas_script::SaveCall>) {
        use atlas_script::SaveCall;
        self.asked
            .borrow_mut()
            .extend(calls.into_iter().map(|call| match call {
                SaveCall::Save(slot) => SaveRequest::Save(slot),
                SaveCall::SaveAs(slot, kind) => SaveRequest::SaveAs(slot, kind),
                SaveCall::Load(slot) => SaveRequest::Load(slot),
                SaveCall::Delete(slot) => SaveRequest::Delete(slot),
            }));
    }
}

impl ProjectRun {
    /// Saves the whole run to `slot` now (between ticks).
    ///
    /// # Errors
    /// The errors of `atlas_save::SaveSlots::write` (`ATL-SAVE-0005`, `0006`, `0008`, `0009`).
    pub fn save_slot(&mut self, slot: &str) -> Result<()> {
        self.slot_call(&SaveRequest::Save(slot.to_owned()))
            .map(|_| ())
    }

    /// Saves to `slot` now (between ticks) what the save kind `kind` of the project's `saves.atl`
    /// keeps, and nothing else. [`ProjectRun::load_slot`] loads it: the run starts again with those
    /// things as they are now.
    ///
    /// # Errors
    /// `ATL-SAVE-0015` for a kind the project does not have; `ATL-SAVE-0011` for a native resource
    /// it does not declare; those of [`ProjectRun::save_slot`].
    pub fn save_slot_as(&mut self, slot: &str, kind: &str) -> Result<()> {
        self.slot_call(&SaveRequest::SaveAs(slot.to_owned(), kind.to_owned()))
            .map(|_| ())
    }

    /// Whether the run, as it stands, began from the load of a save, of the whole run or of a save
    /// kind (the `run_from_save` of the scripts).
    #[must_use]
    pub fn run_from_save(&self) -> bool {
        self.host.sim().resources.get::<RunFromSave>().is_some()
    }

    /// Carries out `request` between ticks; a recording in progress keeps one that did its work
    /// as an event of the next tick, and the replay makes it there.
    pub(crate) fn slot_call(&mut self, request: &SaveRequest) -> Result<bool> {
        let tick = self.ticks();
        let done = carry_out(self.host.sim_mut(), request);
        replay_slots::settle(self, tick)?;
        let done = match done? {
            Done::Here(done) => done,
            Done::Loaded(wanted) => {
                self.scenes.wanted = None;
                if let Some(wanted) = wanted {
                    scene_change::go(self, &wanted)?;
                }
                true
            }
        };
        // A loaded world is drawn and lit at once, its made entities too.
        if matches!(request, SaveRequest::Load(_)) {
            self.resolve_looks()?;
        }
        replay_slots::record_call(self, tick, request)?;
        Ok(done)
    }

    /// Loads `slot` now (between ticks), with the derived data rebuilt: the whole run, or with a
    /// save of a save kind the start of the run with what it kept. A save made in another scene
    /// of the project takes the run there, which this call waits for.
    ///
    /// # Errors
    /// `ATL-SAVE-0007` for an empty slot; the errors of reading the newest readable file
    /// (`ATL-SAVE-0001` to `0005`, `0009`) and of restoring its world (`ATL-SAVE-0010`);
    /// `ATL-SAVE-0015` for a save kind the project no longer has or entities of a scene it no
    /// longer has; `ATL-PROJECT-0064` for the save of such a scene, and `ATL-PROJECT-0065` for one
    /// that does not load. The run is as it was.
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
        #[cfg(any(feature = "ats", feature = "lua"))]
        let world = crate::game_state::fold_hash(world, sim.resources.get::<crate::GameState>());
        Ok(world)
    }
}
