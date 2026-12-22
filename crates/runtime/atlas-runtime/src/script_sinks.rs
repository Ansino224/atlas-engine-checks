//! The entity-scoped sinks of one `.as` or Lua script system's run (features `scripts` or
//! `lua`): the animation parameters (feature `anim`) and the body requests (feature
//! `physics`, L-runtime-42 and PH-15) its calls set, gathered while the script runs and handed to the
//! run's resources once it ended, the contacts its calls read (feature `physics`, GS-3b), the
//! run's mouse pointer ([`crate::pointer`]), the settings of the person who plays
//! ([`crate::player_settings`]) and its game values and pause
//! ([`crate::game_state`]).

use atlas_core::Resources;
use atlas_script_as::EntitySinks;

/// The sinks of one script system's run, borrowing the run's resources while the script runs.
pub(crate) struct ScriptSinks<'a> {
    #[cfg(feature = "anim")]
    anims: crate::anim::ScriptAnims,
    #[cfg(feature = "physics")]
    bodies: crate::script_bodies::ScriptBodies<'a>,
    /// The contacts of the run's last physics step (GS-3b).
    #[cfg(feature = "physics")]
    contacts: crate::script_contacts::RunContacts<'a>,
    #[cfg(not(feature = "physics"))]
    run: std::marker::PhantomData<&'a Resources>,
    /// The run's pointer; `None` in a run built without one.
    pointer: Option<std::sync::Arc<crate::pointer::PointerShare>>,
    /// The settings of the person who plays.
    settings: Option<&'a crate::PlayerSettings>,
    /// The run's game values, taken out of the resources for the script's run.
    values: &'a crate::game_state::ScriptValues,
    /// The run's spawns, taken out of the resources for the script's run (SPN-4).
    spawns: Option<&'a dyn atlas_script_as::Spawner>,
    /// The run's log while the script runs (LOG-6).
    log: Option<&'a dyn atlas_script_as::ScriptLog>,
}

/// What a script system takes out of the run's resources while it runs: the spawns (SPN-4)
/// and the scripts' log (LOG-6).
pub(crate) struct Taken<'a> {
    spawns: Option<crate::script_spawns::ScriptSpawns<'a>>,
    log: Option<crate::script_log::ScriptLines<'a>>,
}

impl<'a> Taken<'a> {
    /// Takes them out of the run of `ctx` for the script system `system`.
    pub(crate) fn take(ctx: &mut atlas_sim::SimContext<'a>, system: &str) -> Self {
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
    bodies: Vec<(atlas_ecs::Entity, atlas_script_as::BodyCall)>,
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
    /// and log `taken` out of it.
    pub(crate) fn new(
        resources: &'a Resources,
        values: &'a crate::game_state::ScriptValues,
        taken: &'a Taken<'_>,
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
            #[cfg(not(feature = "physics"))]
            run: std::marker::PhantomData,
            pointer: resources
                .get::<crate::pointer::PointerShared>()
                .map(|p| std::sync::Arc::clone(&p.0)),
            settings: resources.get::<crate::PlayerSettings>(),
            values,
            spawns: taken
                .spawns
                .as_ref()
                .map(|s| s as &dyn atlas_script_as::Spawner),
            log: taken
                .log
                .as_ref()
                .map(|l| l as &dyn atlas_script_as::ScriptLog),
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
                .map(|p| p as &dyn atlas_script_as::Pointer),
            values: Some(self.values),
            settings: self
                .settings
                .map(|s| s as &dyn atlas_script_as::RunSettings),
            game: Some(self.values),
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
