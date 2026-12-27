//! What a script needs to run, the same for every language: the frame of the tick, the sinks its
//! requests go to, the failures it gives back, and [`Running`], which answers its calls.
//!
//! What a call asks of the run waits in [`Running`] until the call of the script ends well; a
//! call that fails asks for nothing. The log lines do not wait.

use atlas_core::{AtlasError, Result, Severity};
use atlas_ecs::{Entity, World};
use atlas_lang::Value;

use crate::bodies::Bodies;
use crate::calls::{Answer, Call, Does};
use crate::contacts::Contacts;
use crate::entity_calls::{EntityCall, RunCalls};
use crate::game::{GamePause, GameWishes};
use crate::log::{line_text, script_category, ScriptLog};
use crate::physics_calls::{BodyIs, PhysicsCalls};
use crate::pointer::Pointer;
use crate::random::Draws;
use crate::requests::{AnimCall, AnimParams, SaveCall, Saves, SoundCall, Sounds, UiScreens};
use crate::run_settings::{RunSettings, SettingWrites};
use crate::spawn::{SpawnCalls, Spawner};
use crate::values::{GameValues, ValueWrites};

/// The state of one input action in the tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ActionState {
    /// Value after the dead zone.
    pub value: f64,
    /// Held.
    pub down: bool,
    /// Went down since the previous tick.
    pub pressed: bool,
    /// Went up since the previous tick.
    pub released: bool,
}

/// What a tick of the scripts reads besides the world: its length and its input.
pub struct Frame<'a> {
    /// Seconds of simulated time since the system last ran.
    pub dt: f64,
    /// The state of an action by name (at rest when the tick has none). Several workers may ask
    /// at once: a script of a native module names the action when it calls.
    pub actions: &'a (dyn Fn(&str) -> ActionState + Sync),
    /// The game interface's screens (`ui_show`, `ui_hide`); `None` when the run has none.
    pub screens: Option<&'a dyn UiScreens>,
    /// The sounds played from code (`sound_*`); `None` when the run has no sound.
    pub sounds: Option<&'a dyn Sounds>,
    /// The save slots (`save_slot`, `load_slot` and the others of [`Saves`]); `None` when the
    /// run has no saves.
    pub saves: Option<&'a dyn Saves>,
}

/// Where the requests of a call go that wait until it ends well: those about the entity it runs
/// for (its animation graph, its physics body), the run's mouse pointer and the run's game
/// values. `None` drops them (the call that asked still ends well; a pointer call or a value
/// write then answers `false`, a value read the default).
#[derive(Clone, Copy, Default)]
pub struct EntitySinks<'a> {
    /// The animation parameters (`anim_*`).
    pub anims: Option<&'a dyn AnimParams>,
    /// The physics bodies (`teleport`, `teleport_rotated`, the pushes, the velocities and the
    /// casts).
    pub bodies: Option<&'a dyn Bodies>,
    /// The mouse pointer (`pointer_hold`, `pointer_held`).
    pub pointer: Option<&'a dyn Pointer>,
    /// The game values (`value_set_number`, `value_set_bool`, `value_number`, `value_bool`).
    pub values: Option<&'a dyn GameValues>,
    /// The settings of the person who plays (`setting_set_number`, `setting_set_text`,
    /// `setting_number`, `setting_is`); `None` refuses a change and reads 0 and `false`.
    pub settings: Option<&'a dyn RunSettings>,
    /// The game pause (`pause_game`, `game_paused`, and which entry runs); `None` is a run that
    /// is never paused.
    pub game: Option<&'a dyn GamePause>,
    /// The contacts of the newest physics step (`contact_*`, GS-3b); `None` counts none.
    pub contacts: Option<&'a dyn Contacts>,
    /// The run's spawns (`spawn`, `despawn`, SPN-4); `None` answers `-1` and `false`.
    pub spawns: Option<&'a dyn Spawner>,
    /// The run's log (`log_*`, LOG-6); `None` writes nothing and answers `false`.
    pub log: Option<&'a dyn ScriptLog>,
}

/// A call into the script that failed.
#[derive(Debug)]
pub struct ScriptFailure {
    /// The entity the call ran for (`None` for a tick without components).
    pub entity: Option<Entity>,
    /// The refusal (`ATL-SCR-*`) with the script's name in its context (`script`).
    pub error: AtlasError,
}

/// One engine call a script makes: its row and its arguments.
#[derive(Clone, Copy)]
pub struct Ask<'a> {
    /// The row of the call.
    pub call: &'a Call,
    /// Its names and layers, in order.
    pub names: &'a [String],
    /// Its values, in order.
    pub values: &'a [Value],
    /// The world, when the language can reach it during the call ([`Running::meet`]).
    pub world: Option<&'a World>,
}

impl<'a> Ask<'a> {
    /// The refusal of arguments that are not those of the row, which no language gives.
    pub(crate) fn wrong(&self) -> AtlasError {
        wrong(self.call.flat)
    }

    /// The name at `at` of the names.
    pub(crate) fn name(&self, at: usize) -> Result<&'a str> {
        let name = self.names.get(at).map(String::as_str);
        name.ok_or_else(|| self.wrong())
    }

    /// The number at `at` of the values.
    pub(crate) fn number(&self, at: usize) -> Result<f64> {
        match self.values.get(at) {
            Some(Value::F64(n)) => Ok(*n),
            _ => Err(self.wrong()),
        }
    }

    /// The three numbers from `at`.
    pub(crate) fn point(&self, at: usize) -> Result<[f64; 3]> {
        Ok([self.number(at)?, self.number(at + 1)?, self.number(at + 2)?])
    }

    /// Every value, all of them numbers.
    pub(crate) fn numbers(&self) -> Result<Vec<f64>> {
        (0..self.values.len()).map(|at| self.number(at)).collect()
    }

    /// The integer at `at` of the values: Lua gives one past the range of its type as it is, so
    /// the refusal names it.
    pub(crate) fn int(&self, at: usize) -> Result<i64> {
        match self.values.get(at) {
            Some(Value::I32(i)) => Ok(i64::from(*i)),
            Some(Value::I64(i)) => Ok(*i),
            _ => Err(self.wrong()),
        }
    }

    /// The handle at `at` of the values.
    pub(crate) fn handle(&self, at: usize) -> Result<u64> {
        match self.values.get(at) {
            Some(Value::U64(h)) => Ok(*h),
            _ => Err(self.wrong()),
        }
    }

    /// The flag at `at` of the values.
    pub(crate) fn flag(&self, at: usize) -> Result<bool> {
        match self.values.get(at) {
            Some(Value::Bool(b)) => Ok(*b),
            _ => Err(self.wrong()),
        }
    }
}

/// The refusal of arguments of the call `flat` that are not those of its row.
#[cold]
pub(crate) fn wrong(flat: &str) -> AtlasError {
    AtlasError::Internal(format!("the call {flat} has the wrong arguments"))
}

/// The calls of a script while it runs: it answers them, and keeps what the call of the script
/// for one entity asks of the run until that call ends well.
pub struct Running<'a> {
    pub(crate) frame: &'a Frame<'a>,
    pub(crate) sinks: EntitySinks<'a>,
    pub(crate) entity: Option<Entity>,
    /// What the body of the entity will be when it has none yet, once somebody looked.
    pub(crate) coming: Option<BodyIs>,
    /// Whether the call reached more than its fields, so the requests may hold something.
    asked: bool,
    /// Screens this call shows or hides, in order.
    pub(crate) screens: Vec<(String, bool)>,
    /// Labels this call gives a text, in order.
    pub(crate) texts: Vec<(String, String)>,
    /// What this call asks of its entity, in order.
    pub(crate) about: Vec<EntityCall>,
    pub(crate) draws: Draws,
    pub(crate) sounds: Vec<SoundCall>,
    pub(crate) saves: Vec<SaveCall>,
    anims: Vec<AnimCall>,
    /// The body requests and the last hit.
    pub(crate) physics: PhysicsCalls,
    /// The last pointer wish.
    pub(crate) wish: Option<bool>,
    pub(crate) values: ValueWrites,
    pub(crate) settings: SettingWrites,
    pub(crate) wishes: GameWishes,
    pub(crate) spawns: SpawnCalls,
}

impl<'a> Running<'a> {
    /// The calls of one run of a script over `frame`, with the requests sent to `sinks`.
    #[must_use]
    pub fn new(frame: &'a Frame<'a>, sinks: EntitySinks<'a>) -> Self {
        Self {
            frame,
            sinks,
            entity: None,
            coming: None,
            asked: false,
            screens: Vec::new(),
            texts: Vec::new(),
            about: Vec::new(),
            draws: Draws::default(),
            sounds: Vec::new(),
            saves: Vec::new(),
            anims: Vec::new(),
            physics: PhysicsCalls::default(),
            wish: None,
            values: ValueWrites::default(),
            settings: SettingWrites::default(),
            wishes: GameWishes::default(),
            spawns: SpawnCalls::default(),
        }
    }

    /// Starts the call for `entity` with nothing left of the call before.
    #[inline]
    pub fn begin(&mut self, entity: Option<Entity>) {
        self.entity = entity;
        self.coming = None;
        if std::mem::take(&mut self.asked) {
            self.forget();
        }
    }

    fn forget(&mut self) {
        self.screens.clear();
        self.texts.clear();
        self.about.clear();
        self.draws = Draws::default();
        self.sounds.clear();
        self.saves.clear();
        self.anims.clear();
        self.physics.clear();
        self.wish = None;
        self.values.clear();
        self.settings.clear();
        self.wishes = GameWishes::default();
        self.spawns.clear();
    }

    /// Looks up in `world` now what a call may ask about the entity: for a language whose calls
    /// cannot reach the world ([`Ask::world`] is `None`).
    pub fn meet(&mut self, world: &World) {
        self.coming = Some(self.coming_in(world));
    }

    /// What the body of the entity will be when the next step makes it.
    pub(crate) fn coming_in(&self, world: &World) -> BodyIs {
        match (self.sinks.bodies, self.entity) {
            (Some(bodies), Some(entity)) if !bodies.has(entity) => bodies.coming(world, entity),
            _ => BodyIs::None,
        }
    }

    /// What the run answers and does beyond its pause.
    pub(crate) fn calls(&self) -> Option<&'a dyn RunCalls> {
        self.sinks.game.and_then(GamePause::calls)
    }

    /// The entity the call of the script runs for.
    #[must_use]
    pub fn entity(&self) -> Option<Entity> {
        self.entity
    }

    /// Answers one engine call.
    ///
    /// # Errors
    /// What the call refuses, with its code; `Internal` for arguments that are not those of the
    /// row, which a language never gives.
    pub fn answer(&mut self, ask: &Ask<'_>) -> Answer {
        match ask.call.does {
            Does::Tick(answer) => Ok(Some(answer(self.frame, ask.names))),
            Does::Maths(answer) => answer(ask.values).map(Some),
            Does::Animate(request) => {
                let request = request(ask.names, ask.values)?;
                if self.sinks.anims.is_some() {
                    self.asked = true;
                    self.anims.push(request);
                }
                Ok(None)
            }
            Does::Line(level) => {
                let [Value::Str(text)] = ask.values else {
                    return Err(ask.wrong());
                };
                let named = ask.names.first().map(String::as_str);
                let category = script_category(ask.call.flat, named)?;
                self.line(level, &category, text);
                Ok(None)
            }
            Does::Single(answer) | Does::Machine(answer) => {
                self.asked = true;
                answer(self, ask)
            }
        }
    }

    /// Writes a log line of the entity at once: the log never reaches the simulation. Its text
    /// is cut as [`line_text`] says.
    pub fn line(&self, level: Severity, category: &str, text: &str) {
        if let Some(log) = self.sinks.log {
            log.write(level, category, self.entity, line_text(text));
        }
    }

    /// Sends the requests of a call that ended well; the spawns are made in `world`.
    ///
    /// # Errors
    /// The refusal of a request about the entity, and nothing after it is sent; the refusal of a
    /// spawn, and everything before it is.
    #[inline]
    pub fn end(&mut self, world: &mut World) -> Result<()> {
        if self.asked {
            self.send(world)
        } else {
            Ok(())
        }
    }

    fn send(&mut self, world: &mut World) -> Result<()> {
        if let (Some(calls), Some(entity)) = (self.calls(), self.entity) {
            for call in std::mem::take(&mut self.about) {
                calls.carry_out(world, entity, &call)?;
            }
        }
        if let Some(screens) = self.frame.screens {
            for (label, text) in std::mem::take(&mut self.texts) {
                screens.set_text(&label, &text);
            }
            for (name, visible) in std::mem::take(&mut self.screens) {
                screens.set(&name, visible);
            }
        }
        if let (Some(sounds), false) = (self.frame.sounds, self.sounds.is_empty()) {
            sounds.send(std::mem::take(&mut self.sounds));
        }
        if let (Some(saves), false) = (self.frame.saves, self.saves.is_empty()) {
            saves.send(std::mem::take(&mut self.saves));
        }
        if let (Some(anims), false) = (self.sinks.anims, self.anims.is_empty()) {
            anims.send(self.entity, std::mem::take(&mut self.anims));
        }
        self.physics.send(self.sinks.bodies, self.entity);
        if let (Some(pointer), Some(hold)) = (self.sinks.pointer, self.wish.take()) {
            pointer.send(hold);
        }
        self.values.send(self.sinks.values);
        self.settings.send(self.sinks.settings);
        self.wishes.send(self.sinks.game);
        self.spawns.send(self.sinks.spawns, world)
    }
}
