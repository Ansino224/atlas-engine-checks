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

use crate::entity_calls::RunCalls;

/// The entry a script runs while the game is paused.
pub const PAUSED_ENTRY: &str = "tick_paused"; // fixed: the entry of game-script-calls section 3.3

/// The game pause and quit of a run, as scripts see them, and its other calls.
pub trait GamePause {
    /// Whether this tick is paused (the flag does not change inside a tick).
    fn paused(&self) -> bool;
    /// The last pause wish of a call that ended well; the run takes it at the end of the tick.
    fn pause(&self, pause: bool);
    /// A call that ended well asked the run to end after this tick.
    fn quit(&self);
    /// What the run answers and does beyond that; `None` for a run that does nothing more.
    fn calls(&self) -> Option<&dyn RunCalls> {
        None
    }
}

/// The game wishes of one call, sent when it ends well ([`GameWishes::send`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GameWishes {
    /// The last pause wish (`pause_game`).
    pub pause: Option<bool>,
    /// Whether the call asked to quit (`quit_game`).
    pub quit: bool,
    /// Whether the call asked to start the game again (`restart_game`).
    pub restart: bool,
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
        if let (true, Some(calls)) = (wishes.restart, game.calls()) {
            calls.restart();
        }
    }
}

/// Whether a function named `name` is a system entry: `tick` or [`PAUSED_ENTRY`].
#[must_use]
pub fn is_entry(name: &str) -> bool {
    name == crate::bindings::ENTRY || name == PAUSED_ENTRY
}
