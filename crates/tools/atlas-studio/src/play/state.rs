//! The play state machine: what Play, Pause, Step and Stop do in every state, and what the run
//! process reports back. Pure: a transition is a function of the state and the event, and names
//! the one effect the controller carries out.

/// Where the run is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PlayState {
    /// No run.
    Stopped,
    /// The process was launched; its first line has not arrived.
    Starting,
    /// Ticking.
    Running,
    /// Not ticking; Step runs one tick.
    Paused,
    /// Asked to stop; killed when the grace period ends.
    Stopping,
    /// The last run ended with an error (a non-zero exit, a kill by the system, or no start).
    Crashed,
    /// The runner is missing or older than this Studio: Play is disabled until it answers.
    Unavailable,
}

impl PlayState {
    /// Every state.
    pub const ALL: [Self; 7] = [
        Self::Stopped,
        Self::Starting,
        Self::Running,
        Self::Paused,
        Self::Stopping,
        Self::Crashed,
        Self::Unavailable,
    ];

    /// The value of the context key `play.state`.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Stopping => "stopping",
            Self::Crashed => "crashed",
            Self::Unavailable => "unavailable",
        }
    }

    /// Whether a run process may be alive.
    #[must_use]
    pub fn is_live(self) -> bool {
        matches!(
            self,
            Self::Starting | Self::Running | Self::Paused | Self::Stopping
        )
    }
}

/// How a run process ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// It returned this exit code.
    Code(i32),
    /// It was ended from outside with no code (a kill, a signal).
    Killed,
}

/// What happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayEvent {
    /// The person pressed Play (F5); resumes a paused run.
    Play,
    /// The person pressed Pause.
    Pause,
    /// The person pressed Step.
    Step,
    /// The person pressed Stop (Shift+F5).
    Stop,
    /// The run printed its first line.
    Started,
    /// The run could not be launched.
    LaunchFailed,
    /// The run process ended.
    Exited(Exit),
    /// The grace period after Stop ended.
    GraceOver,
    /// The runner answered that it can run projects for this Studio.
    RunnerOk,
    /// The runner is missing, cannot start or is older than this Studio.
    RunnerRefused,
    /// The run paused at the end of a tick that logged a coded error (*Pause on error*).
    PausedOnError,
}

/// The one thing the controller does for a transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Write the copy of the edit state and launch the run on it.
    Launch,
    /// Send `pause` to the run.
    SendPause,
    /// Send `resume` to the run.
    SendResume,
    /// Send `step` to the run.
    SendStep,
    /// Close the run's input (it stops at the end of its input) and start the grace period.
    RequestStop,
    /// Kill the run process.
    Kill,
    /// Report the error the run ended with, or why it could not start.
    ReportCrash,
}

/// The state after `event` in `state`, and the effect to carry out. An event that means nothing
/// in a state (Pause while stopped, Play while running) leaves it as it is, with no effect.
#[must_use]
pub fn transition(state: PlayState, event: PlayEvent) -> (PlayState, Option<Effect>) {
    use PlayEvent as E;
    use PlayState as S;
    let ended = |exit: Exit| match exit {
        Exit::Code(0) => (S::Stopped, None),
        Exit::Code(_) | Exit::Killed => (S::Crashed, Some(Effect::ReportCrash)),
    };
    match (state, event) {
        (S::Stopped | S::Crashed, E::Play) => (S::Starting, Some(Effect::Launch)),
        (S::Starting, E::Started) => (S::Running, None),
        (S::Starting, E::LaunchFailed) => (S::Crashed, Some(Effect::ReportCrash)),
        (S::Starting | S::Running | S::Paused, E::Stop) => (S::Stopping, Some(Effect::RequestStop)),
        (S::Starting | S::Running | S::Paused, E::Exited(exit)) => ended(exit),
        (S::Running, E::Pause) => (S::Paused, Some(Effect::SendPause)),
        (S::Running, E::PausedOnError) => (S::Paused, None),
        (S::Paused, E::Play) => (S::Running, Some(Effect::SendResume)),
        (S::Paused, E::Step) => (S::Paused, Some(Effect::SendStep)),
        // A runner that answers again brings Play back.
        (S::Stopping, E::Exited(_)) | (S::Unavailable, E::RunnerOk) => (S::Stopped, None),
        (S::Stopping, E::GraceOver) => (S::Stopping, Some(Effect::Kill)),
        (S::Stopped | S::Crashed | S::Starting, E::RunnerRefused) => {
            (S::Unavailable, Some(Effect::ReportCrash))
        }
        (state, _) => (state, None),
    }
}
