//! The game calls of a script (GS-2a, [game script calls](../../../docs/design/foundations/game-script-calls.md)
//! sections 3.3 and 3.4), the same for the `.as` and Lua scripts.
//!
//! - `pause_game(pause)` asks for the game pause (`true`) or its end (`false`); the last wish of
//!   a call reaches [`GamePause::pause`] only when the call ends well, and the run takes it at
//!   the end of the tick, so it applies from the next tick. It answers whether the run has a
//!   game state to pause (always `true` in a project run).
//! - `game_paused()` answers whether this tick is paused.
//! - `quit_game()` (GS-2b, section 3.5) asks the run to end after this tick; the wish reaches
//!   [`GamePause::quit`] only when the call ends well, and the run ends after the tick, its other
//!   requests (a save, a sound) applied first. It answers whether the run can quit (always
//!   `true` in a project run).
//! - The entry [`PAUSED_ENTRY`] (`tick_paused`), with the parameters of `tick`, runs instead of
//!   `tick` while the game is paused; a script without it does nothing then, and a script may
//!   have only it (a pause menu).

use atlas_core::{AtlasError, Diagnostic, Result};
use atlas_lang::Value;
use atlas_vm::errors::NO_ENTRY;
use atlas_vm::{Entry, Program};

/// The entry a script runs while the game is paused.
pub const PAUSED_ENTRY: &str = "tick_paused"; // fixed: the entry of game-script-calls section 3.3

/// The host calls of the game pause and quit (`pause_game` takes a bool, `game_paused` and
/// `quit_game` nothing).
pub const GAME_CALLS: [&str; 3] = ["pause_game", "game_paused", "quit_game"]; // fixed: the pause and quit calls of both script languages

/// The game pause and quit of a run, as scripts see them.
pub trait GamePause {
    /// Whether this tick is paused (the flag does not change inside a tick).
    fn paused(&self) -> bool;
    /// The last pause wish of a call that ended well; the run takes it at the end of the tick.
    fn pause(&self, pause: bool);
    /// A call that ended well asked the run to end after this tick.
    fn quit(&self);
}

/// The game wishes of one call, sent when it ends well ([`GameWishes::send`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GameWishes {
    /// The last pause wish (`pause_game`).
    pub pause: Option<bool>,
    /// Whether the call asked to quit (`quit_game`).
    pub quit: bool,
}

impl GameWishes {
    /// Sends the wishes to `game`, if any, and forgets them.
    pub fn send(&mut self, game: Option<&dyn GamePause>) {
        let wishes = std::mem::take(self);
        let Some(game) = game else { return };
        if let Some(pause) = wishes.pause {
            game.pause(pause);
        }
        if wishes.quit {
            game.quit();
        }
    }
}

/// Whether a function named `name` is a system entry: `tick` or [`PAUSED_ENTRY`].
pub(crate) fn is_entry(name: &str) -> bool {
    name == crate::bindings::ENTRY || name == PAUSED_ENTRY
}

/// The entries `tick` and `tick_paused` of `program`, each `None` when the script has no such
/// function.
///
/// # Errors
/// `ATL-SCR-0021` when the script has neither, or one takes ordinary parameters or returns a
/// value.
pub(crate) fn entries(program: &Program) -> Result<(Option<Entry>, Option<Entry>)> {
    let refused = |name: &str| {
        AtlasError::coded(Diagnostic::new(
            &NO_ENTRY,
            &[
                ("name", format!("void {name}")),
                ("params", "component references only".to_owned()),
            ],
        ))
    };
    let entry_of = |name: &str| match program.signature(name) {
        None => Ok(None),
        Some((_, None)) => program
            .entry(name, &[])
            .map(Some)
            .ok_or_else(|| refused(name)),
        Some(_) => Err(refused(name)),
    };
    let found = (entry_of(crate::bindings::ENTRY)?, entry_of(PAUSED_ENTRY)?);
    match found {
        (None, None) => Err(refused(crate::bindings::ENTRY)),
        found => Ok(found),
    }
}

/// Which game call an import of an `.as` script is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GameCall {
    Pause,
    Paused,
    Quit,
}

impl GameCall {
    /// The call named `name` (one of [`GAME_CALLS`]).
    pub(crate) fn of(name: &str) -> Option<Self> {
        let [pause, paused, quit] = GAME_CALLS;
        match name {
            n if n == pause => Some(Self::Pause),
            n if n == paused => Some(Self::Paused),
            n if n == quit => Some(Self::Quit),
            _ => None,
        }
    }

    /// The answer of this call with `args`; a pause or quit wish waits in `wishes`.
    ///
    /// # Errors
    /// `Internal` for arguments the compiler would not have given.
    pub(crate) fn answer(
        self,
        game: Option<&dyn GamePause>,
        wishes: &mut GameWishes,
        args: &[Value],
    ) -> Result<Value> {
        Ok(match (self, args) {
            (Self::Paused, []) => Value::Bool(game.is_some_and(GamePause::paused)),
            (Self::Pause, [Value::Bool(pause)]) => {
                wishes.pause = Some(*pause);
                Value::Bool(game.is_some())
            }
            (Self::Quit, []) => {
                wishes.quit = true;
                Value::Bool(game.is_some())
            }
            _ => {
                let what = "a game call has the wrong arguments".to_owned();
                return Err(AtlasError::Internal(what));
            }
        })
    }
}
