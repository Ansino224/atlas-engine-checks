//! The state of a run as one ordered list of sections, `STATE_SECTIONS` (save-games design,
//! 19.2; SV-1). A save, a load, the copy in memory for a rollback ([`RunState`]) and the state
//! hash walk this list, so a part of the state cannot be in one of them and missing in another.
//!
//! **To add a part of the engine with state**: a `StateSection` in the module that owns the
//! part, and its line in `STATE_SECTIONS`. `capture` gives its bytes, or nothing when there is
//! nothing to say (an unused part adds no bytes). `read` checks the bytes of a save, or takes
//! their absence, without changing anything, and gives the step that puts the state in place; a
//! load reads every section before the first of those steps runs, so a refused load leaves the
//! run as it was. The steps run in the order of the list: the new world is there from the second
//! on. A load is a fresh start plus the save: without its bytes a part starts as at the start of
//! the run, never as the run in progress had it, and `Read::afresh` says so to the person.
//! A resource of the engine is classified in `engine_resources`, which a test compares with
//! what the samples hold.

use atlas_core::{err, Diagnostic, Result};
use atlas_ecs::World;
use atlas_replay::StateHasher;
use atlas_save::errors::{BAD_WORLD, PARTS_AFRESH, UNSAVED};
use atlas_save::{capture_world, restore_world};
use atlas_scene::propagate;
use atlas_sim::Simulation;

use crate::project::{ProjectRun, SceneId};
use crate::saves::{no_saves, SaveService};
use crate::Drawable;

/// The section that holds the world, which every save has.
const WORLD_SECTION: &str = "world"; // fixed: the section name of the world
/// How an error names a state that comes from memory, not from a slot.
const IN_MEMORY: &str = "(in memory)"; // fixed: no slot has this name

/// The step of a load that puts one part of the state in place.
pub(crate) type Apply = Box<dyn FnOnce(&mut Simulation) -> Result<()>>;

/// The bytes of one section as a load finds them.
pub(crate) struct Saved<'a> {
    /// The slot, for errors.
    pub(crate) file: &'a str,
    /// The bytes; `None` when the save has no such section.
    pub(crate) bytes: Option<&'a [u8]>,
}

/// A section read and checked, and not yet applied.
pub(crate) struct Read {
    /// Puts the state in place.
    pub(crate) apply: Apply,
    /// The save says nothing of this part and the run has it: it starts afresh, and the load
    /// names it (`ATL-SAVE-0012`).
    pub(crate) afresh: bool,
    /// What else the load says to the person.
    pub(crate) warnings: Vec<Diagnostic>,
}

/// One part of the state of a run.
pub(crate) struct StateSection {
    /// The name of the section in a save.
    pub(crate) name: &'static str,
    /// The bytes of the part now, or `None` when it has nothing to say.
    pub(crate) capture: fn(&Simulation) -> Result<Option<Vec<u8>>>,
    /// Reads and checks what a save holds of the part; nothing of the run changes.
    pub(crate) read: fn(&Saved<'_>, &Simulation) -> Result<Read>,
}

/// The state of a run, in the order a save holds it and a load applies it.
#[rustfmt::skip]
pub(crate) const STATE_SECTIONS: &[StateSection] = &[ // fixed: one line per part of the engine with state
    WORLD,
    #[cfg(feature = "audio")]
    SOUNDS,
    #[cfg(feature = "physics")]
    PHYSICS,
    #[cfg(any(feature = "scripts", feature = "lua"))]
    GAME,
    #[cfg(any(feature = "scripts", feature = "lua"))]
    crate::script_state::SCRIPTS,
    crate::clock_state::CLOCK,
    #[cfg(feature = "anim")]
    crate::anim_state::ANIM,
    crate::resource_state::RESOURCES,
    crate::spawn_state::SPAWNS,
];

/// The world: every entity with its exact identifier and the components a save keeps
/// (`atlas_save::capture_world`).
#[rustfmt::skip]
const WORLD: StateSection = StateSection { // fixed: the section of the world
    name: WORLD_SECTION,
    capture: |sim| {
        let service = sim.resources.get::<SaveService>().ok_or_else(no_saves)?;
        capture_world(&sim.world, &service.types, &service.refs).map(Some)
    },
    read: |saved, sim| {
        let service = sim.resources.get::<SaveService>().ok_or_else(no_saves)?;
        let bytes = saved.bytes.ok_or_else(|| {
            let reason = "it has no world section";
            err!(BAD_WORLD, file = saved.file, reason = reason)
        })?;
        let mut restored = restore_world(saved.file, bytes, &service.types, &service.refs)?.world;
        carry_drawables(&sim.world, &mut restored)?;
        // Before the swap: parent links that go round refuse the load.
        propagate(&mut restored)?;
        Ok(Read {
            apply: Box::new(move |sim| {
                let _old = sim.world.replace(restored);
                Ok(())
            }),
            afresh: false,
            warnings: Vec::new(),
        })
    },
};

/// What the sound assets remember (AU-P5a, `sound_state`); without it every asset starts again.
#[cfg(feature = "audio")]
#[rustfmt::skip]
const SOUNDS: StateSection = StateSection { // fixed: the section of the sounds
    name: "sounds",
    capture: |sim| {
        let Some(book) = sim.resources.get::<atlas_audio::SoundBook>() else {
            return Ok(None);
        };
        let state = crate::sound_state::sound_state_text(&book.memory())?;
        Ok(Some(state.into_bytes()))
    },
    read: |saved, sim| {
        let sounds = match saved.bytes {
            Some(bytes) => crate::sound_state::sound_state_of(saved.file, bytes)?,
            None => std::collections::BTreeMap::new(),
        };
        Ok(Read {
            apply: Box::new(move |sim| {
                if let Some(book) = sim.resources.get_mut::<atlas_audio::SoundBook>() {
                    book.restore(sounds);
                }
                Ok(())
            }),
            afresh: saved.bytes.is_none() && sim.resources.get::<atlas_audio::SoundBook>().is_some(),
            warnings: Vec::new(),
        })
    },
};

/// The physics world (L-save-06, SV-4, `physics_state`): the backend's whole state, so a load
/// goes on bit for bit; without it bodies are at rest.
#[cfg(feature = "physics")]
#[rustfmt::skip]
const PHYSICS: StateSection = StateSection { // fixed: the section of the physics world
    name: "physics",
    capture: |sim| {
        let Some(physics) = sim.resources.get::<crate::physics::Physics>() else {
            return Ok(None);
        };
        physics.section().map(Some)
    },
    read: |saved, sim| {
        let physics = sim.resources.get::<crate::physics::Physics>();
        let (motion, exact) = match saved.bytes {
            Some(bytes) => crate::physics_state::physics_state_of(saved.file, bytes)?,
            None => (crate::physics_state::PhysicsMotion::default(), None),
        };
        let (state, warnings) = physics_exact(saved, physics, exact)?;
        Ok(Read {
            apply: Box::new(move |sim| {
                if let Some(physics) = sim.resources.get_mut::<crate::physics::Physics>() {
                    match state {
                        Some(state) => physics.restore_exact(&mut sim.world, &motion, &state)?,
                        None => drop(physics.rebuild(&mut sim.world, &motion)?),
                    }
                }
                Ok(())
            }),
            afresh: saved.bytes.is_none() && physics.is_some(),
            warnings,
        })
    },
};

/// The backend's state a physics section holds, read by the run's backend before anything
/// changes. A section of an older build (version 1), or bytes of another backend or release,
/// gives none: the bodies are rebuilt from their components with the saved motion, and one
/// `ATL-SAVE-0012` says that their contacts and sleep start anew.
///
/// # Errors
/// `ATL-SAVE-0010` for backend bytes that are damaged (cut, changed, or not a state).
#[cfg(feature = "physics")]
fn physics_exact(
    saved: &Saved<'_>,
    physics: Option<&crate::physics::Physics>,
    exact: Option<&[u8]>,
) -> Result<(Option<atlas_physics::PhysicsState>, Vec<Diagnostic>)> {
    let (Some(physics), Some(_)) = (physics, saved.bytes) else {
        return Ok((None, Vec::new()));
    };
    let anew = |why: &str| {
        let parts = format!("the contacts and sleep of `physics` ({why})");
        vec![err!(PARTS_AFRESH, file = saved.file, parts = parts).to_diagnostic()]
    };
    let Some(bytes) = exact else {
        return Ok((None, anew("an older section")));
    };
    match physics.decode(bytes) {
        Ok(state) => Ok((Some(state), Vec::new())),
        Err(error) if error.code() == atlas_physics::errors::FOREIGN_STATE.code => {
            Ok((None, anew(&error.to_string())))
        }
        Err(error) => {
            let reason = format!("its physics state is damaged: {error}");
            Err(err!(BAD_WORLD, file = saved.file, reason = reason))
        }
    }
}

/// The game values of the scripts and the pause (GS-1a, `game_state`). A run that holds none
/// writes no section, so a save without it means none and nothing starts afresh.
#[cfg(any(feature = "scripts", feature = "lua"))]
#[rustfmt::skip]
const GAME: StateSection = StateSection { // fixed: the section of the game values
    name: "game",
    capture: |sim| {
        let state = sim.resources.get::<crate::GameState>().filter(|g| !g.is_empty());
        let text = state.map(crate::game_state::game_state_text).transpose()?;
        Ok(text.map(String::into_bytes))
    },
    read: |saved, _| {
        let game = match saved.bytes {
            Some(bytes) => crate::game_state::game_state_of(saved.file, bytes)?,
            None => crate::GameState::default(),
        };
        Ok(Read {
            apply: Box::new(move |sim| {
                if game.is_empty() {
                    sim.resources.remove::<crate::GameState>();
                } else {
                    sim.resources.insert(game);
                }
                Ok(())
            }),
            afresh: false,
            warnings: Vec::new(),
        })
    },
};

/// Gives each entity of `to` the parts its scene id draws in `from` (they were resolved from the
/// scene document at load and are not saved).
fn carry_drawables(from: &World, to: &mut World) -> Result<()> {
    let mut parts = std::collections::BTreeMap::new();
    for entity in from.iter_entities() {
        if let (Some(id), Some(drawable)) =
            (from.get::<SceneId>(entity), from.get::<Drawable>(entity))
        {
            parts.insert(id.0.clone(), drawable.clone());
        }
    }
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

/// The state of a run in memory, without a file: what a save of the same tick holds
/// ([`ProjectRun::capture_state`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunState {
    sections: Vec<(&'static str, Vec<u8>)>,
}

impl RunState {
    /// The state of the run of `sim`.
    pub(crate) fn capture(sim: &Simulation) -> Result<Self> {
        let mut sections = Vec::with_capacity(STATE_SECTIONS.len());
        for section in STATE_SECTIONS {
            if let Some(bytes) = (section.capture)(sim)? {
                sections.push((section.name, bytes));
            }
        }
        Ok(Self { sections })
    }

    /// The sections, in order.
    pub(crate) fn into_sections(self) -> Vec<(&'static str, Vec<u8>)> {
        self.sections
    }
}

/// Puts the state whose sections `saved` gives by name in place of the run's: every section is
/// read and checked, then applied in order. Gives the warnings of the load: an `ATL-SAVE-0012`
/// when parts of the run start afresh, and what the sections say.
///
/// # Errors
/// The first section that does not read; the run is as it was.
pub(crate) fn restore<'a>(
    sim: &mut Simulation,
    file: &str,
    saved: impl Fn(&str) -> Option<&'a [u8]>,
) -> Result<Vec<Diagnostic>> {
    let mut steps = Vec::with_capacity(STATE_SECTIONS.len());
    let mut afresh = Vec::new();
    let mut warnings = Vec::new();
    for section in STATE_SECTIONS {
        let bytes = saved(section.name);
        let read = (section.read)(&Saved { file, bytes }, sim)?;
        if read.afresh {
            afresh.push(format!("`{}`", section.name));
        }
        warnings.extend(read.warnings);
        steps.push(read.apply);
    }
    for apply in steps {
        apply(sim)?;
    }
    sim.resources.insert(crate::camera::CameraCut);
    if !afresh.is_empty() {
        let warning = err!(PARTS_AFRESH, file = file, parts = afresh.join(", "));
        warnings.insert(0, warning.to_diagnostic());
    }
    Ok(warnings)
}

impl ProjectRun {
    /// The state of the run now, in memory: what a save holds, without a file (a rollback, a
    /// rewind). The same state gives equal copies.
    ///
    /// # Errors
    /// A part that cannot be written (the errors of a save), or those of [`ProjectRun::world_hash`].
    pub fn capture_state(&self) -> Result<RunState> {
        RunState::capture(self.host.sim())
    }

    /// Puts `state` in place of the run's, between ticks, as the load of a slot with the same
    /// state does. A recording in progress does not keep it: a rollback is the caller's.
    ///
    /// # Errors
    /// A part that does not read in this run (another project); the run is as it was.
    pub fn restore_state(&mut self, state: &RunState) -> Result<()> {
        let sim = self.host.sim_mut();
        let section = |name: &str| {
            let found = state.sections.iter().find(|(n, _)| *n == name);
            found.map(|(_, bytes)| bytes.as_slice())
        };
        for warning in restore(sim, IN_MEMORY, section)? {
            sim.diagnostics.report(warning);
        }
        Ok(())
    }

    /// The hash of the whole state a save keeps: [`ProjectRun::world_hash`] with the bytes of
    /// every other section folded in. Two runs that differ only in the speed of a body, or in
    /// what a sound asset remembers, have one world hash and two state hashes. A part that a save
    /// refuses (`ATL-SAVE-0011`) counts by what the refusal says, so the hash of a game that does
    /// not save is there all the same.
    ///
    /// # Errors
    /// A part that cannot be written (the errors of a save), or those of [`ProjectRun::world_hash`].
    pub fn state_hash(&mut self) -> Result<u64> {
        let mut hasher = StateHasher::new();
        hasher.write_u64(self.world_hash()?);
        let sim = self.host.sim();
        for section in STATE_SECTIONS.iter().filter(|s| s.name != WORLD_SECTION) {
            let bytes = match (section.capture)(sim) {
                Err(error) if error.code() == UNSAVED.code => Some(error.to_string().into_bytes()),
                captured => captured?,
            };
            if let Some(bytes) = bytes {
                hasher.write_str(section.name);
                hasher.write_u64(bytes.len() as u64);
                hasher.write(&bytes);
            }
        }
        Ok(hasher.finish())
    }
}

#[cfg(all(
    test,
    feature = "audio",
    feature = "physics",
    feature = "nav",
    feature = "anim",
    feature = "scripts",
    feature = "game-ui"
))]
pub(crate) use classes::{engine_resources, section_names, Kept};

/// Where each resource of the engine goes: read by the test that classifies them, in a build
/// with every part.
#[cfg(all(
    test,
    feature = "audio",
    feature = "physics",
    feature = "nav",
    feature = "anim",
    feature = "scripts",
    feature = "game-ui"
))]
mod classes {
    use std::any::type_name;

    /// The names of the sections, in order.
    pub(crate) fn section_names() -> impl Iterator<Item = &'static str> {
        super::STATE_SECTIONS.iter().map(|s| s.name)
    }

    /// Gives the name of a type (`std::any::type_name`).
    pub(crate) type TypeName = fn() -> &'static str;

    /// Where the content of a resource of the engine goes when a run is saved.
    pub(crate) enum Kept {
        /// In the section of this name.
        Section(&'static str),
        /// Not saved: the run makes it again, for this reason.
        Derived(&'static str),
    }

    /// Every resource the engine puts in a run, by its type name, with where it goes
    /// (save-games design 19.2, rule 4).
    pub(crate) fn engine_resources() -> &'static [(TypeName, Kept)] {
        use Kept::{Derived, Section};
        &[
            (type_name::<crate::GameState>, Section("game")),
            (type_name::<crate::SoundBook>, Section("sounds")),
            (type_name::<crate::physics::Physics>, Section("physics")),
            (type_name::<crate::Animations>, Section("anim")),
            (
                type_name::<crate::resource_state::Declared>,
                Derived("what the project declares of its resources, made at the start"),
            ),
            (
                type_name::<atlas_input::TickInput>,
                Derived("set anew before each tick"),
            ),
            (type_name::<crate::SoundCommands>, Section("scripts")),
            (
                type_name::<crate::script_state::saved::ScriptStates>,
                Section("scripts"),
            ),
            (
                type_name::<crate::saves::SaveRequests>,
                Derived("the requests of a tick, taken after it"),
            ),
            (
                type_name::<crate::saves::SaveService>,
                Derived("the slots and the types of the run, made at its start"),
            ),
            (
                type_name::<crate::Preloads>,
                Derived("the prefabs a tick asked to preload, taken after it"),
            ),
            (
                type_name::<crate::ActiveCamera>,
                Derived("chosen from the world each tick"),
            ),
            (
                type_name::<atlas_camera::ViewFit>,
                Derived("the settings of the project"),
            ),
            (
                type_name::<crate::PlayerSettings>,
                Derived("the settings of the person, kept in a file of their own"),
            ),
            (
                type_name::<crate::camera::CameraCut>,
                Derived("a load sets it and the next tick takes it"),
            ),
            (
                type_name::<Option<crate::host::ActiveStack>>,
                Derived("chosen from the world each tick"),
            ),
            (
                type_name::<crate::nav::Navigation>,
                Derived("grids baked from the world; a walk is the component PathWalk"),
            ),
            (
                type_name::<crate::physics_bounds::Limits>,
                Derived("the settings of the project"),
            ),
            (
                type_name::<crate::physics_bounds::OutOfBounds>,
                Derived("listed anew each tick"),
            ),
            (
                type_name::<crate::physics::PhysicsThreads>,
                Derived("the run's threads, set when the world is made"),
            ),
            (
                type_name::<crate::pointer::PointerShared>,
                Section("scripts"),
            ),
            (type_name::<crate::spawns::Spawns>, Section("spawns")),
            (
                type_name::<crate::script_log::ScriptLogs>,
                Derived("log lines on their way out, which no tick reads"),
            ),
        ]
    }
}
