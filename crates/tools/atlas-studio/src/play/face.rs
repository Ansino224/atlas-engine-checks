//! What the interface shows of a run, to tell the frames that change it from the many that do not.

use super::{Play, PlayMode, PlayState};

/// What the interface shows of a [`Play`].
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    state: PlayState,
    refused: Option<String>,
    mode: PlayMode,
    shown: Option<PlayMode>,
    copying: Option<u8>,
    seconds: u64,
    maximise: bool,
    scale: u16,
    pause_on_error: bool,
    game: (bool, Option<u32>, Option<u64>),
}

impl Play {
    /// What the interface shows of the run. The play controller is taken apart with no `..`: a
    /// new field is given here or named as not shown.
    #[must_use]
    pub fn face(&self) -> Face {
        let Self {
            state,
            refused,
            mode,
            shown,
            game,
            run_time,
            maximise,
            scale,
            pause_on_error,
            launching: _,
            // How a run is launched, followed and ended, and what it said (a console line).
            launcher: _,
            child: _,
            grace: _,
            waited: _,
            wait_starts: _,
            answered: _,
            last_line: _,
            exit: _,
            launch_error: _,
            since_check: _,
            pending: _,
            next: _,
            last: _,
            restart: _,
            asking: _,
            background: _,
            wake: _,
            launched: _,
            #[cfg(test)]
                hold: _,
        } = self;
        // The tick of a run that goes on is a live number: it comes with the reading of the rate.
        let tick = game.frame().map(|f| f.tick);
        let tick = tick.filter(|_| *state != PlayState::Running);
        Face {
            state: *state,
            refused: refused.clone(),
            mode: *mode,
            shown: *shown,
            copying: self.copying(),
            seconds: run_time.as_secs(),
            maximise: *maximise,
            scale: *scale,
            pause_on_error: *pause_on_error,
            game: (game.frame().is_some(), game.fps(), tick),
        }
    }
}
