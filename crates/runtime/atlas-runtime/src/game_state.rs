//! The game values of a run (GS-1a, [game script calls](../../../docs/design/foundations/game-script-calls.md)
//! sections 2.2 and 2.4): the resource [`GameState`] of the simulation holds the named numbers
//! and flags the `.as` and Lua scripts set (`value_set_number`, `value_set_bool`) and read
//! (`value_number`, `value_bool`), sorted by name, and the game's pause flag (GS-2a).
//!
//! - A script system takes the state out of the resources for its run ([`ScriptValues`]) and
//!   puts it back after; the writes of a call reach it when the call ends well, so the calls
//!   after it, the later systems and the interface's sync after the tick see them. A run whose
//!   scripts never set a value holds no state and pays nothing.
//! - Hash: `ProjectRun::world_hash` folds in [`GameState::hash`]; an empty, unpaused state adds
//!   nothing ([`fold_hash`]), so a run without values keeps its world hash.
//! - Save: the section `game` of a save (feature `saves`), format `game_state` 1: the values in
//!   name order and the pause flag. A save without the section loads with no values, unpaused.
//! - Pause (GS-2a, section 3): `pause_game(pause)` of a call that ended well leaves a wish the
//!   run takes at the end of the tick ([`end_tick`]); before each tick the run stops the
//!   simulation group [`WORLD_GROUP`](crate::project::WORLD_GROUP) while the game is paused
//!   ([`begin_tick`]), so the pause applies from the next tick and a load gives it back. The
//!   flag does not change inside a tick: the scripts run `tick` or `tick_paused` by it.
//! - Quit (GS-2b, section 3.5): `quit_game()` of a call that ended well (or
//!   [`GameState::quit_game`] from the engine or a project's own system) asks the run to end;
//!   [`end_tick`] takes the wish and the run keeps the tick that asked
//!   (`ProjectRun::quit_at`), so the loop that drives it ends after the tick. Never saved or
//!   hashed.
//!
//! ```text
//! //! atlas game_state 1
//! { values: [ { name: "course.clock", number: 12.5 }, { name: "course.on", flag: true } ],
//!   paused: false }
//! ```

use std::cell::RefCell;
use std::collections::BTreeMap;

use atlas_core::Resources;
use atlas_replay::StateHasher;
use atlas_script::{value_name_ok, GamePause, GameValue, GameValues, MAX_VALUES};

/// The game values of a run and its pause flag, a resource of the simulation
/// (`ctx.resources.get::<GameState>()`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameState {
    values: BTreeMap<String, GameValue>,
    paused: bool,
    /// The pause asked in this tick, taken at its end; never saved or hashed (between ticks
    /// there is none).
    wish: Option<bool>,
    /// A quit asked in this tick, taken at its end; never saved or hashed.
    quit: bool,
    /// A restart asked in this tick, taken at its end; never saved or hashed.
    #[cfg(feature = "saves")]
    restart: bool,
}

impl GameState {
    /// The value called `name`; `None` when it was never set.
    #[must_use]
    pub fn value(&self, name: &str) -> Option<GameValue> {
        self.values.get(name).copied()
    }

    /// Sets the value called `name` (the other kind replaces it); `false`, and nothing written,
    /// for a name outside the rule (`atlas_script::value_name_ok`), a number that is not
    /// finite, or a new name past `MAX_VALUES`.
    pub fn set(&mut self, name: &str, value: GameValue) -> bool {
        if !value_name_ok(name) || !value.is_valid() {
            return false;
        }
        if !self.values.contains_key(name) && self.values.len() >= MAX_VALUES {
            return false;
        }
        self.values.insert(name.to_owned(), value);
        true
    }

    /// The values in name order.
    pub fn values(&self) -> impl Iterator<Item = (&str, GameValue)> + '_ {
        self.values
            .iter()
            .map(|(name, value)| (name.as_str(), *value))
    }

    /// How many values the run holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Whether the state holds nothing: no value, and the game is not paused.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty() && !self.paused
    }

    /// Whether the game is paused in this tick.
    #[must_use]
    pub fn paused(&self) -> bool {
        self.paused
    }

    /// Asks for the game pause (`true`) or its end; the run takes the last wish at the end of
    /// the tick, so it applies from the next (a project's own system may ask too).
    pub fn pause_game(&mut self, pause: bool) {
        self.wish = Some(pause);
    }

    /// Asks the run to end after this tick (section 3.5): the tick's other requests are applied
    /// first, then the loop that drives the run ends.
    pub fn quit_game(&mut self) {
        self.quit = true;
    }

    /// The hash of the state: each value's name, kind and number or flag in name order, and the
    /// pause flag; `0` for an empty state.
    #[must_use]
    pub fn hash(&self) -> u64 {
        if self.is_empty() {
            return 0;
        }
        let mut hasher = StateHasher::new();
        hasher.write(b"game_state 1");
        hasher.write_u64(self.values.len() as u64);
        for (name, value) in &self.values {
            hasher.write_str(name);
            match value {
                GameValue::Number(n) => {
                    hasher.write_u64(0);
                    hasher.write_f64(*n);
                }
                GameValue::Bool(b) => {
                    hasher.write_u64(1);
                    hasher.write_u64(u64::from(*b));
                }
            }
        }
        hasher.write_u64(u64::from(self.paused));
        hasher.finish()
    }
}

/// The world hash `world` with the game state of the run folded in; `world` itself when the
/// run holds no state or an empty one.
#[cfg(feature = "saves")]
#[must_use]
pub(crate) fn fold_hash(world: u64, state: Option<&GameState>) -> u64 {
    match state.map_or(0, GameState::hash) {
        0 => world,
        game => {
            let mut hasher = StateHasher::new();
            hasher.write_u64(world);
            hasher.write_u64(game);
            hasher.finish()
        }
    }
}

/// The game state of a run while one script system runs: taken out of the resources, read and
/// written by the calls, and put back after.
pub(crate) struct ScriptValues {
    state: RefCell<GameState>,
    /// Whether the run held a state before (it is put back even when emptied).
    held: bool,
}

/// Before a tick: the group `world` runs unless the game is paused (a load between ticks may
/// have changed the flag).
pub(crate) fn begin_tick(sim: &mut atlas_sim::Simulation) {
    let paused = sim
        .resources
        .get::<GameState>()
        .is_some_and(GameState::paused);
    let _known = sim.set_group_enabled(crate::project::WORLD_GROUP, !paused);
}

/// After a tick: the pause asked in it is taken; whether the tick asked to quit.
pub(crate) fn end_tick(sim: &mut atlas_sim::Simulation) -> bool {
    let Some(state) = sim.resources.get_mut::<GameState>() else {
        return false;
    };
    if let Some(pause) = state.wish.take() {
        state.paused = pause;
    }
    std::mem::take(&mut state.quit)
}

/// Whether the tick that ran asked for a restart.
#[cfg(feature = "saves")]
pub(crate) fn take_restart(sim: &mut atlas_sim::Simulation) -> bool {
    let state = sim.resources.get_mut::<GameState>();
    state.is_some_and(|state| std::mem::take(&mut state.restart))
}

impl ScriptValues {
    /// Asks the run to start the game again after the tick.
    #[cfg(feature = "saves")]
    pub(crate) fn restart(&self) {
        self.state.borrow_mut().restart = true;
    }

    /// The values of `state`, held by the run.
    #[cfg(all(test, feature = "saves"))]
    pub(crate) fn new(state: GameState) -> Self {
        Self {
            state: RefCell::new(state),
            held: true,
        }
    }

    /// Takes the state of the run out of `resources` (an empty one when it holds none).
    pub(crate) fn take(resources: &mut Resources) -> Self {
        let held = resources.remove::<GameState>();
        Self {
            held: held.is_some(),
            state: RefCell::new(held.unwrap_or_default()),
        }
    }

    /// Puts the state back into `resources`; a run that held none gets one only when a call
    /// set a value or asked for the pause, the end or a restart.
    pub(crate) fn put(self, resources: &mut Resources) {
        let state = self.state.into_inner();
        #[cfg(feature = "saves")]
        let asked = state.quit || state.restart;
        #[cfg(not(feature = "saves"))]
        let asked = state.quit;
        if self.held || !state.is_empty() || state.wish == Some(true) || asked {
            resources.insert(state);
        }
    }

    /// The state now.
    #[cfg(all(test, feature = "saves"))]
    pub(crate) fn into_state(self) -> GameState {
        self.state.into_inner()
    }
}

impl GamePause for ScriptValues {
    fn paused(&self) -> bool {
        self.state.borrow().paused
    }

    fn pause(&self, pause: bool) {
        self.state.borrow_mut().pause_game(pause);
    }

    fn quit(&self) {
        self.state.borrow_mut().quit_game();
    }
}

impl GameValues for ScriptValues {
    fn value(&self, name: &str) -> Option<GameValue> {
        self.state.borrow().value(name)
    }

    fn count(&self) -> usize {
        self.state.borrow().len()
    }

    fn send(&self, writes: Vec<(String, GameValue)>) {
        let mut state = self.state.borrow_mut();
        for (name, value) in writes {
            let _taken = state.set(&name, value);
        }
    }
}

#[cfg(feature = "saves")]
pub(crate) use text::{game_state_of, game_state_text};

/// The `game_state` document of the section `game` of a save.
#[cfg(feature = "saves")]
mod text {
    use atlas_core::{err, AtlasError, Result};
    use atlas_format::{Document, Header};
    use atlas_reflect::Value;
    use atlas_replay::{own_text, read_own_text};
    use atlas_save::errors::BAD_WORLD;
    use atlas_script::GameValue;

    use super::GameState;

    /// The document type in the header.
    const GAME_STATE_TYPE: &str = "game_state"; // fixed: the format name of formats.toml
    /// The version this build writes and reads.
    pub(crate) const GAME_STATE_VERSION: u32 = 1; // fixed: the schema version of the section

    /// The text of `state`.
    ///
    /// # Errors
    /// The errors of writing a document (none for these names).
    pub(crate) fn game_state_text(state: &GameState) -> Result<String> {
        let values = state
            .values()
            .map(|(name, value)| {
                let (key, data) = match value {
                    GameValue::Number(n) => ("number", Value::Float(n)),
                    GameValue::Bool(b) => ("flag", Value::Bool(b)),
                };
                Value::Struct(vec![
                    ("name".to_owned(), Value::Str(name.to_owned())),
                    (key.to_owned(), data),
                ])
            })
            .collect();
        own_text(&Document {
            header: Header {
                doc_type: GAME_STATE_TYPE.to_owned(),
                version: GAME_STATE_VERSION,
                schema: None,
            },
            value: Value::Struct(vec![
                ("values".to_owned(), Value::List(values)),
                ("paused".to_owned(), Value::Bool(state.paused)),
            ]),
        })
    }

    /// One value of the list: a name and either a number or a flag.
    fn value_of(item: &Value) -> Option<(&str, GameValue)> {
        let Some(Value::Str(name)) = item.field("name") else {
            return None;
        };
        let value = match (item.field("number"), item.field("flag")) {
            (Some(Value::Float(f)), None) => GameValue::Number(*f),
            (Some(Value::Int(i)), None) => GameValue::Number(*i as f64),
            (Some(Value::UInt(u)), None) => GameValue::Number(*u as f64),
            (None, Some(Value::Bool(b))) => GameValue::Bool(*b),
            _ => return None,
        };
        Some((name.as_str(), value))
    }

    /// Reads the section of the save `file`.
    ///
    /// # Errors
    /// `ATL-SAVE-0010` for a section that is not this document (a value outside the rules, a
    /// name twice, more than `MAX_VALUES`); the errors of the format.
    pub(crate) fn game_state_of(file: &str, bytes: &[u8]) -> Result<GameState> {
        let bad = || -> AtlasError {
            let reason = "its game section is not a game state";
            err!(BAD_WORLD, file = file, reason = reason)
        };
        let text = std::str::from_utf8(bytes).map_err(|_| bad())?;
        let document = read_own_text(file, text)?;
        if document.header.doc_type != GAME_STATE_TYPE {
            return Err(bad());
        }
        document.expect_version(file, GAME_STATE_VERSION)?;
        let (Some(Value::List(items)), Some(Value::Bool(paused))) = (
            document.value.field("values"),
            document.value.field("paused"),
        ) else {
            return Err(bad());
        };
        // More than `MAX_VALUES` names: `set` refuses the first one past the cap.
        let mut state = GameState {
            paused: *paused,
            ..GameState::default()
        };
        for item in items {
            let (name, value) = value_of(item).ok_or_else(bad)?;
            if state.value(name).is_some() || !state.set(name, value) {
                return Err(bad());
            }
        }
        Ok(state)
    }
}

impl crate::ProjectRun {
    /// The game values of the run and its pause flag; `None` while no script has set a value.
    #[must_use]
    pub fn game_state(&self) -> Option<&GameState> {
        self.host.sim().resources.get::<GameState>()
    }
}

#[cfg(all(test, feature = "saves"))]
#[path = "game_state_tests.rs"]
mod tests;
