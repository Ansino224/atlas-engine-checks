//! The scripts of a run as systems, whatever their language (features `ats`, `scripts` or `lua`): one
//! system `script:<path>` for each file, which calls its script through
//! [`atlas_script::ScriptHost`] once a tick. What is of one language is in `scripts.rs` and
//! `lua.rs`.
//!
//! The entity-scoped sinks of a script system's run: the animation parameters (feature `anim`)
//! and the body requests (feature `physics`, L-runtime-42 and PH-15) its calls set, gathered
//! while the script runs and handed to the run's resources once it ended, the contacts its calls
//! read (feature `physics`, GS-3b), the run's mouse pointer ([`crate::pointer`]), the settings of the person who plays
//! ([`crate::player_settings`]) and its game values and pause
//! ([`crate::game_state`]).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use atlas_core::{Diagnostic, Resources, Result};
use atlas_ecs::{Entity, World};
use atlas_input::TickInput;
use atlas_project::Manifest;
use atlas_reflect::TypeRegistry;
use atlas_scene::LocalTransform;
use atlas_script::{
    register_math, ActionState, Behaviours, Bindings, Budgets, EntityCall, EntitySinks, Frame,
    GamePause, Language, RunCalls, ScriptFailure, ScriptHost,
};
use atlas_sim::{SimContext, Simulation, System};

use crate::content::{read_text, ContentSource};
use crate::project::SceneId;
use crate::script_components::ScriptComponents;
use crate::script_state::{lock, Slot};

/// The prefix of a script system's name, before the script's path: a system is named by its
/// file, whatever its language.
const SYSTEM_PREFIX: &str = "script:"; // fixed: a public name other systems order against

/// The extensions of the scripts of every language, in this build or not: what a project calls its
/// scripts does not change with the build.
const EXTENSIONS: [&str; 3] = ["as", "ats", "lua"]; // fixed: one for each language

/// The sinks of one script system's run, borrowing the run's resources while the script runs.
pub(crate) struct ScriptSinks<'a> {
    #[cfg(feature = "anim")]
    anims: crate::anim::ScriptAnims,
    #[cfg(feature = "physics")]
    bodies: crate::script_bodies::ScriptBodies<'a>,
    /// The contacts of the run's last physics step (GS-3b).
    #[cfg(feature = "physics")]
    contacts: crate::script_contacts::RunContacts<'a>,
    /// The run, for the input of the tick and whether it can restart.
    resources: &'a Resources,
    /// What the random numbers of this script in this step start from.
    random_key: u64,
    /// The run's pointer; `None` in a run built without one.
    pointer: Option<Arc<crate::pointer::PointerShare>>,
    /// The settings of the person who plays.
    settings: Option<&'a crate::PlayerSettings>,
    /// The run's game values, taken out of the resources for the script's run.
    values: &'a crate::game_state::ScriptValues,
    /// The run's spawns, taken out of the resources for the script's run (SPN-4).
    spawns: Option<&'a dyn atlas_script::Spawner>,
    /// The run's log while the script runs (LOG-6).
    log: Option<&'a dyn atlas_script::ScriptLog>,
}

/// What a script system takes out of the run's resources while it runs: the spawns (SPN-4)
/// and the scripts' log (LOG-6).
pub(crate) struct Taken<'a> {
    spawns: Option<crate::script_spawns::ScriptSpawns<'a>>,
    log: Option<crate::script_log::ScriptLines<'a>>,
}

impl<'a> Taken<'a> {
    /// Takes them out of the run of `ctx` for the script system `system`.
    pub(crate) fn take(ctx: &mut SimContext<'a>, system: &str) -> Self {
        Self {
            spawns: crate::script_spawns::ScriptSpawns::take(ctx, system),
            log: crate::script_log::ScriptLines::take(ctx, system),
        }
    }

    /// Puts them back in the run (the log after its cap warning, if any).
    pub(crate) fn put(self, resources: &mut Resources) {
        crate::script_spawns::ScriptSpawns::put(self.spawns, resources);
        crate::script_log::ScriptLines::put(self.log, resources);
    }
}

/// What a run's calls asked for, to hand to the resources with [`SinkCalls::finish`].
pub(crate) struct SinkCalls {
    #[cfg(feature = "anim")]
    anims: crate::anim::ScriptAnims,
    #[cfg(feature = "physics")]
    bodies: Vec<(atlas_ecs::Entity, atlas_script::BodyCall)>,
}

#[cfg_attr(
    not(any(feature = "anim", feature = "physics")),
    expect(
        clippy::unused_self,
        reason = "a run without sinks keeps the same calls"
    )
)]
impl<'a> ScriptSinks<'a> {
    /// The empty sinks of a run over `resources`, with the run's game `values` and the spawns
    /// and log `taken` out of it, and the `random_key` of the script in this step.
    pub(crate) fn new(
        resources: &'a Resources,
        values: &'a crate::game_state::ScriptValues,
        taken: &'a Taken<'_>,
        random_key: u64,
    ) -> Self {
        Self {
            #[cfg(feature = "anim")]
            anims: crate::anim::ScriptAnims::default(),
            #[cfg(feature = "physics")]
            bodies: crate::script_bodies::ScriptBodies::new(
                resources.get::<crate::physics::Physics>(),
            ),
            #[cfg(feature = "physics")]
            contacts: crate::script_contacts::RunContacts(
                resources.get::<crate::physics::Physics>(),
            ),
            resources,
            random_key,
            pointer: resources
                .get::<crate::pointer::PointerShared>()
                .map(|p| Arc::clone(&p.0)),
            settings: resources.get::<crate::PlayerSettings>(),
            values,
            spawns: taken
                .spawns
                .as_ref()
                .map(|s| s as &dyn atlas_script::Spawner),
            log: taken
                .log
                .as_ref()
                .map(|l| l as &dyn atlas_script::ScriptLog),
        }
    }

    /// The sinks to pass to the script's run.
    pub(crate) fn entity(&self) -> EntitySinks<'_> {
        EntitySinks {
            #[cfg(feature = "anim")]
            anims: Some(&self.anims),
            #[cfg(not(feature = "anim"))]
            anims: None,
            #[cfg(feature = "physics")]
            bodies: Some(&self.bodies),
            #[cfg(not(feature = "physics"))]
            bodies: None,
            pointer: self
                .pointer
                .as_deref()
                .map(|p| p as &dyn atlas_script::Pointer),
            values: Some(self.values),
            settings: self.settings.map(|s| s as &dyn atlas_script::RunSettings),
            game: Some(self),
            #[cfg(feature = "physics")]
            contacts: Some(&self.contacts),
            #[cfg(not(feature = "physics"))]
            contacts: None,
            spawns: self.spawns,
            log: self.log,
        }
    }

    /// The calls gathered, releasing the borrow of the resources.
    pub(crate) fn into_calls(self) -> SinkCalls {
        SinkCalls {
            #[cfg(feature = "anim")]
            anims: self.anims,
            #[cfg(feature = "physics")]
            bodies: self.bodies.into_calls(),
        }
    }
}

impl GamePause for ScriptSinks<'_> {
    fn paused(&self) -> bool {
        self.values.paused()
    }

    fn pause(&self, pause: bool) {
        self.values.pause(pause);
    }

    fn quit(&self) {
        self.values.quit();
    }

    fn calls(&self) -> Option<&dyn RunCalls> {
        Some(self)
    }
}

impl RunCalls for ScriptSinks<'_> {
    fn vector(&self, name: &str) -> [f64; 2] {
        let input = self.resources.get::<TickInput>();
        input.map(|input| input.vector(name)).unwrap_or_default()
    }

    fn random_key(&self) -> u64 {
        self.random_key
    }

    fn can_restart(&self) -> bool {
        #[cfg(feature = "saves")]
        return self
            .resources
            .get::<crate::saves::SaveService>()
            .is_some_and(|saves| saves.start.is_kept());
        #[cfg(not(feature = "saves"))]
        false
    }

    fn restart(&self) {
        #[cfg(feature = "saves")]
        self.values.restart();
    }

    fn carry_out(&self, world: &mut World, entity: Entity, call: &EntityCall) -> Result<()> {
        crate::script_entities::carry_out(world, entity, call)
    }
}

impl SinkCalls {
    /// Queues the calls on the run's resources, in arrival order.
    #[cfg_attr(
        not(any(feature = "anim", feature = "physics")),
        expect(unused_variables, clippy::unused_self, reason = "no sink to finish")
    )]
    pub(crate) fn finish(self, resources: &mut Resources) {
        #[cfg(feature = "anim")]
        self.anims.finish(resources);
        #[cfg(feature = "physics")]
        crate::script_bodies::queue(resources, self.bodies);
    }
}

/// The state of the action `name` in the tick's input (at rest without one).
fn action(input: Option<&TickInput>, name: &str) -> ActionState {
    let sample = input.map(|i| i.action(name)).unwrap_or_default();
    ActionState {
        value: sample.value,
        down: sample.down,
        pressed: sample.pressed,
        released: sample.released,
    }
}

/// A failed call as a diagnostic: its own code, with the system, the tick and the entity (by
/// scene id) in its context, and the subject `system:<name>/<entity>`.
fn diagnostic(
    failure: &ScriptFailure,
    system: &str,
    tick: u64,
    world: &atlas_ecs::World,
) -> Diagnostic {
    let mut subject = format!("system:{system}");
    let mut diagnostic = failure
        .error
        .to_diagnostic()
        .with_context("system", system.to_owned())
        .with_context("tick", tick.to_string());
    if let Some(entity) = failure.entity {
        let id = world.get::<SceneId>(entity).map_or_else(
            || format!("{}v{}", entity.index(), entity.generation()),
            |id| id.0.clone(),
        );
        subject = format!("{subject}/{id}");
        diagnostic = diagnostic.with_context("entity", id);
    }
    // The hub counts a repeat of the same code and subject as one entry: one line per script
    // and entity until the lines are read.
    diagnostic.with_subject(subject)
}

/// The game interface's screens by name (document name to project path), for `ui_show` and
/// `ui_hide`; `None` when the run has no interface.
#[cfg(feature = "game-ui")]
pub(crate) type Screens = Option<Arc<crate::game_ui::ScreenNames>>;
/// No interface: the scripts have no screens.
#[cfg(not(feature = "game-ui"))]
pub(crate) type Screens = Option<Arc<std::convert::Infallible>>;

/// The reflected types of a run: the project's components with the maths types and
/// `LocalTransform` added, shared by the scripts and the game interface.
///
/// # Errors
/// A name registered twice by different types.
pub(crate) fn run_types(mut types: TypeRegistry) -> Result<Arc<TypeRegistry>> {
    register_math(&mut types)?;
    types.register_component::<LocalTransform>()?;
    Ok(Arc::new(types))
}

/// The system of a script with its access to the world declared, when the script writes only its
/// own entity: its components, the values of a behaviour, and `LocalTransform`, which [`crate::rotations`] repairs after it.
/// A script that reaches further declares nothing, which the schedule takes for everything. The
/// place of a script among the systems is that of its file, on purpose.
pub(crate) fn declared(
    script: &dyn ScriptHost,
    types: &TypeRegistry,
) -> impl FnOnce(System) -> System {
    let named = |names: Vec<&str>| {
        let found = names.into_iter().filter_map(|name| types.get(name));
        found.map(|t| (t.type_id, t.info.name)).collect::<Vec<_>>()
    };
    let own = script.writes_only_its_entity();
    let behaviour = script.behaviour().is_some();
    let (reads, writes) = (named(script.reads()), named(script.writes()));
    move |system| {
        if !own {
            return system;
        }
        let mut system = system.keeps_its_place().writes::<LocalTransform>();
        if behaviour {
            system = system.writes::<Behaviours>();
        }
        let system = reads
            .into_iter()
            .fold(system, |s, (id, n)| s.reads_id(id, n));
        writes
            .into_iter()
            .fold(system, |s, (id, n)| s.writes_id(id, n))
    }
}

/// Loads the scripts of `languages` in the project in `source`, in the order of the project
/// whatever the language of each, and adds one system for each to `sim`, bound to the components of `types` (see [`run_types`]; not asked for by a project
/// without such scripts), with the interface's `screens`. Returns how many.
///
/// # Errors
/// The errors of `atlas_project::script_files`; `ATL-PROJECT-0005` when a script cannot be read;
/// what its language refuses at load, naming the script; `ATL-PROJECT-0057` to `0059` for the name of
/// a behaviour.
pub(crate) fn add_languages(
    source: &dyn ContentSource,
    manifest: &Manifest,
    languages: &[&'static Language],
    types: impl FnOnce() -> Result<Arc<TypeRegistry>>,
    screens: &Screens,
    sim: &mut Simulation,
) -> Result<usize> {
    let extensions: Vec<&str> = languages.iter().map(|l| l.extension).collect();
    let files = crate::content::script_files(source, manifest, &extensions)?;
    if files.is_empty() {
        return Ok(0);
    }
    let types = types()?;
    let bindings = Arc::new(Bindings::from_registry(&types));
    let mut slots = BTreeMap::new();
    for file in &files {
        let language = languages.iter().find(|l| {
            let ending = file.rsplit_once('.').map(|(_, ending)| ending);
            ending == Some(l.extension)
        });
        let Some(&language) = language else {
            continue;
        };
        let text = read_text(source, file)?;
        let script = (language.load)(file, &text, &bindings, &Budgets::default())?;
        #[cfg(feature = "saves")]
        crate::restart::look(sim, &text);
        #[cfg(feature = "saves")]
        for warning in script.unsaved_places() {
            sim.diagnostics.report(warning);
        }
        let access = declared(&*script, &types);
        let slot: Slot = Arc::new(Mutex::new(script));
        #[cfg(feature = "live-reload")]
        crate::live::hold(&mut sim.resources, file, language, &bindings, &slot);
        slots.insert(file.clone(), Arc::clone(&slot));
        let (types, screens) = (Arc::clone(&types), screens.clone());
        let name = format!("{SYSTEM_PREFIX}{file}");
        sim.add(access(System::new(name.clone(), move |ctx| {
            run_script(ctx, &slot, &name, &types, &screens)
        })));
    }
    {
        let scripts = crate::content::script_files(source, manifest, &EXTENSIONS)?;
        let loaded: Vec<_> = slots.values().map(lock).collect();
        let loaded = loaded.iter().map(|script| &***script);
        ScriptComponents::hold(sim, loaded, &scripts, &types)?;
    }
    #[cfg(feature = "saves")]
    crate::script_state::hold(&mut sim.resources, slots);
    Ok(files.len())
}

/// One tick of the script in `slot`, the system `name`.
fn run_script(
    ctx: &mut SimContext<'_>,
    slot: &Slot,
    name: &str,
    types: &TypeRegistry,
    screens: &Screens,
) -> Result<()> {
    #[cfg(not(feature = "game-ui"))]
    let _ = screens;
    // Taken out first: the sounds and saves below borrow the resources.
    let values = crate::game_state::ScriptValues::take(ctx.resources);
    let taken = Taken::take(ctx, name);
    #[cfg(feature = "audio")]
    let mut commands = ctx.resources.remove::<atlas_audio::SoundCommands>();
    #[cfg(feature = "audio")]
    let book = ctx.resources.get::<atlas_audio::SoundBook>();
    #[cfg(feature = "audio")]
    let sounds = commands
        .as_mut()
        .map(|c| crate::script_sounds::ScriptSounds::new(c, book, ctx.diagnostics, name));
    #[cfg(feature = "saves")]
    let saves = crate::saves::ScriptSaves::new(ctx.resources, ctx.diagnostics, name);
    let input = ctx.resources.get::<TickInput>();
    let actions = |name: &str| action(input, name);
    #[cfg(feature = "game-ui")]
    let requests = screens
        .as_deref()
        .map(|names| crate::game_ui::ScreenRequests::new(names, ctx.world));
    let frame = Frame {
        dt: ctx.dt,
        actions: &actions,
        #[cfg(feature = "game-ui")]
        screens: requests.as_ref().map(|r| r as &dyn atlas_script::UiScreens),
        #[cfg(not(feature = "game-ui"))]
        screens: None,
        #[cfg(feature = "audio")]
        sounds: sounds.as_ref().map(|s| s as &dyn atlas_script::Sounds),
        #[cfg(not(feature = "audio"))]
        sounds: None,
        #[cfg(feature = "saves")]
        saves: saves.as_ref().map(|s| s as &dyn atlas_script::Saves),
        #[cfg(not(feature = "saves"))]
        saves: None,
    };
    let mut script = lock(slot);
    let sinks = ScriptSinks::new(ctx.resources, &values, &taken, ctx.rng.next_u64());
    let failures = script.run_tick(ctx.jobs, ctx.world, types, &frame, sinks.entity());
    #[cfg(all(test, feature = "lua"))]
    crate::lua::collect(&**script)?;
    let calls = sinks.into_calls();
    taken.put(ctx.resources);
    for failure in failures {
        let diagnostic = diagnostic(&failure, name, ctx.tick, ctx.world);
        ctx.diagnostics.report(diagnostic);
    }
    crate::rotations::renormalize_written(ctx.world)?;
    calls.finish(ctx.resources);
    values.put(ctx.resources);
    #[cfg(feature = "game-ui")]
    if let Some(requests) = requests {
        requests.apply(ctx.world);
    }
    #[cfg(feature = "audio")]
    if let Some(commands) = commands {
        ctx.resources.insert(commands);
    }
    #[cfg(feature = "saves")]
    if let Some(saves) = saves {
        saves.finish(ctx.resources);
    }
    Ok(())
}
