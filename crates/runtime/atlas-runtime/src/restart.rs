//! Starting a game again (`restart_game` of a script, ATS-22): the state the run had before its
//! first tick is put back, as the load of a save kind does (`chosen_state`).
//!
//! - A run keeps the copy of its start only when a script names the call; the others pay nothing.
//!   The copy leaves the scripts out, which start as at the start of a run.
//! - The start is put back after the tick that asked, when its saves were written, so a save of
//!   that tick holds the game as it was. The clock of the game goes back to 0, and with it the
//!   random numbers; the ticks of the process ([`ProjectRun::ticks`](crate::ProjectRun::ticks))
//!   go on, so a recording goes on too. A replay asks again at the same tick, so the recording
//!   says nothing of it.

use std::sync::Arc;

use atlas_core::{Result, Severity};
use atlas_ecs::World;
use atlas_reflect::TypeRegistry;
use atlas_sim::Simulation;

use crate::resource_state::check;
use crate::run_state::{restore, RunState};
use crate::saves::{no_saves, RunFromSave, SaveService};

/// What a script that can ask for a restart has in its text, in every language.
const NAMED: &str = "restart"; // fixed: a part of `restart_game` and of `game.restart`
/// The section of the scripts, which the copy of the start leaves out.
pub(crate) const SCRIPTS: &str = "scripts"; // fixed: the section name of `script_state`
/// How an error names the start of the run.
const START: &str = "(the start of the run)"; // fixed: no slot has this name

/// The start of a run, for a game that asks to begin again.
#[derive(Default)]
pub(crate) struct Start {
    /// Whether a script of the project names the call.
    wanted: bool,
    state: Option<Arc<RunState>>,
}

impl Start {
    /// Whether the run can start again.
    pub(crate) fn is_kept(&self) -> bool {
        self.state.is_some()
    }
}

/// Reads whether the script `text` of the project may ask for a restart.
pub(crate) fn look(sim: &mut Simulation, text: &str) {
    if let Some(service) = sim.resources.get_mut::<SaveService>() {
        service.start.wanted |= text.contains(NAMED);
    }
}

/// Keeps the state of the run of `sim`, which has every part and has not ticked, if a script
/// wants it. A state that no save can hold is a warning, and the call answers `false`.
pub(crate) fn keep_start(sim: &mut Simulation) {
    let Some(service) = sim.resources.get::<SaveService>() else {
        return;
    };
    if !service.start.wanted {
        return;
    }
    let state = match &service.kinds {
        Some(kinds) => Ok(Arc::clone(kinds.start())),
        None => RunState::capture_without(sim, Some(SCRIPTS)).map(Arc::new),
    };
    match state {
        Ok(state) => {
            if let Some(service) = sim.resources.get_mut::<SaveService>() {
                service.start.state = Some(state);
            }
        }
        Err(error) => {
            let mut warning = error.to_diagnostic();
            warning.severity = Severity::Warning;
            sim.diagnostics.report(warning.with_subject("restart"));
        }
    }
}

/// Puts the start of the run back in `sim`.
///
/// # Errors
/// `ATL-SAVE-0011` for a native resource the project does not declare, which would go on as it is;
/// a part that does not read. The run is as it was.
pub(crate) fn restart(sim: &mut Simulation) -> Result<()> {
    let service = sim.resources.get::<SaveService>().ok_or_else(no_saves)?;
    let start = service.start.state.clone().ok_or_else(no_saves)?;
    check(sim)?;
    // With something over the world, a part without bytes is at its start and not a loss.
    let nothing = |_: &mut World, _: &TypeRegistry| Ok(());
    for warning in restore(sim, START, |name| start.section(name), Some(&nothing))? {
        sim.diagnostics.report(warning);
    }
    sim.resources.remove::<RunFromSave>();
    Ok(())
}
