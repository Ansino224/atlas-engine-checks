//! The play state machine: every transition, and that an event with no meaning changes nothing.

use super::state::{transition, Effect, Exit, PlayEvent, PlayState};

use Effect as F;
use PlayEvent as E;
use PlayState as S;

const EVENTS: [PlayEvent; 13] = [
    E::PausedOnError,
    E::RunnerOk,
    E::RunnerRefused,
    E::Play,
    E::Pause,
    E::Step,
    E::Stop,
    E::Started,
    E::LaunchFailed,
    E::Exited(Exit::Code(0)),
    E::Exited(Exit::Code(3)),
    E::Exited(Exit::Killed),
    E::GraceOver,
];

/// The whole table: state, event, next state, effect. Anything not listed keeps the state and
/// has no effect.
const TABLE: &[(PlayState, PlayEvent, PlayState, Option<Effect>)] = &[
    (S::Stopped, E::Play, S::Starting, Some(F::Launch)),
    (S::Crashed, E::Play, S::Starting, Some(F::Launch)),
    (S::Starting, E::Started, S::Running, None),
    (
        S::Starting,
        E::LaunchFailed,
        S::Crashed,
        Some(F::ReportCrash),
    ),
    (S::Starting, E::Stop, S::Stopping, Some(F::RequestStop)),
    (S::Starting, E::Exited(Exit::Code(0)), S::Stopped, None),
    (
        S::Starting,
        E::Exited(Exit::Code(3)),
        S::Crashed,
        Some(F::ReportCrash),
    ),
    (
        S::Starting,
        E::Exited(Exit::Killed),
        S::Crashed,
        Some(F::ReportCrash),
    ),
    (S::Running, E::Pause, S::Paused, Some(F::SendPause)),
    // The run paused itself on an error: nothing to send.
    (S::Running, E::PausedOnError, S::Paused, None),
    (S::Running, E::Stop, S::Stopping, Some(F::RequestStop)),
    (S::Running, E::Exited(Exit::Code(0)), S::Stopped, None),
    (
        S::Running,
        E::Exited(Exit::Code(3)),
        S::Crashed,
        Some(F::ReportCrash),
    ),
    (
        S::Running,
        E::Exited(Exit::Killed),
        S::Crashed,
        Some(F::ReportCrash),
    ),
    (S::Paused, E::Play, S::Running, Some(F::SendResume)),
    (S::Paused, E::Step, S::Paused, Some(F::SendStep)),
    (S::Paused, E::Stop, S::Stopping, Some(F::RequestStop)),
    (S::Paused, E::Exited(Exit::Code(0)), S::Stopped, None),
    (
        S::Paused,
        E::Exited(Exit::Code(3)),
        S::Crashed,
        Some(F::ReportCrash),
    ),
    (
        S::Paused,
        E::Exited(Exit::Killed),
        S::Crashed,
        Some(F::ReportCrash),
    ),
    (S::Stopping, E::Exited(Exit::Code(0)), S::Stopped, None),
    (S::Stopping, E::Exited(Exit::Code(3)), S::Stopped, None),
    (S::Stopping, E::Exited(Exit::Killed), S::Stopped, None),
    (S::Stopping, E::GraceOver, S::Stopping, Some(F::Kill)),
    // The runner check: before a launch and while Play is disabled.
    (
        S::Stopped,
        E::RunnerRefused,
        S::Unavailable,
        Some(F::ReportCrash),
    ),
    (
        S::Crashed,
        E::RunnerRefused,
        S::Unavailable,
        Some(F::ReportCrash),
    ),
    (
        S::Starting,
        E::RunnerRefused,
        S::Unavailable,
        Some(F::ReportCrash),
    ),
    (S::Unavailable, E::RunnerOk, S::Stopped, None),
];

#[test]
fn every_state_and_event_follows_the_table() {
    for state in PlayState::ALL {
        for event in EVENTS {
            let want = TABLE
                .iter()
                .find(|(s, e, _, _)| *s == state && *e == event)
                .map_or((state, None), |(_, _, next, effect)| (*next, *effect));
            assert_eq!(transition(state, event), want, "{state:?} + {event:?}");
        }
    }
}

#[test]
fn the_context_key_names_every_state_and_live_states_are_the_ones_with_a_process() {
    let keys: Vec<&str> = PlayState::ALL.iter().map(|s| s.key()).collect();
    assert_eq!(
        keys,
        [
            "stopped",
            "starting",
            "running",
            "paused",
            "stopping",
            "crashed",
            "unavailable"
        ]
    );
    let live: Vec<PlayState> = PlayState::ALL.into_iter().filter(|s| s.is_live()).collect();
    assert_eq!(live, [S::Starting, S::Running, S::Paused, S::Stopping]);
}
