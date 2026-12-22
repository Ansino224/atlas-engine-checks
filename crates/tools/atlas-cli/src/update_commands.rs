//! `atlas update` and `atlas update --rollback` (INS-9, sections 7.4 and 7.5 of the beta installer
//! design): the command line over `atlas-install`, with the places of `install_commands.rs`.

use std::path::{Path, PathBuf};

use atlas_install::{Fetch, Places, Registry, SignIn, UpdateRequest, STATE_DIR};

use crate::cli::{refused, Outcome};
use crate::engine_identity::COMPANY;
use crate::install_commands::{
    failures, hub_app_id, machine_places, process_install_variables, shown, today, ROOT_NAME,
};

/// `atlas update` on the install of `request`, with the web, the sign-in and the registry given:
/// what the tests call.
pub(crate) fn update_with(
    request: &UpdateRequest,
    web: &mut dyn Fetch,
    sign_in: &mut dyn SignIn,
    registry: &mut dyn Registry,
) -> Outcome {
    let done = match atlas_install::update(request, web, sign_in, registry) {
        Ok(done) => done,
        Err(error) => return refused(&error),
    };
    let mut stderr = Vec::new();
    if let Some(error) = &done.undone {
        stderr.push(format!("error: {error}"));
        stderr.push("atlas update: the update that was interrupted was undone".to_owned());
    }
    let line = match (&done.installed, &done.check) {
        (Some(installed), _) if done.finished => Some(format!(
            "atlas update: finished what was interrupted; {} is in use",
            installed.version
        )),
        (Some(installed), _) => Some(format!(
            "atlas update: {} is installed and in use",
            installed.version
        )),
        (None, Some(check)) if check.offered.is_some() => Some(format!(
            "atlas update: up to date ({})",
            shown(&check.installed)
        )),
        _ => None,
    };
    stderr.extend(done.check.iter().flat_map(failures));
    Outcome {
        code: if line.is_some() { 0 } else { 2 },
        stdout: line.into_iter().collect(),
        stderr,
    }
}

/// `atlas update --rollback` on the install of `request`: what the tests call.
pub(crate) fn rollback_with(request: &UpdateRequest, registry: &mut dyn Registry) -> Outcome {
    match atlas_install::rollback(request, registry) {
        Ok(done) => Outcome {
            code: 0,
            stdout: vec![format!(
                "atlas update --rollback: {} is in use again",
                done.version
            )],
            stderr: Vec::new(),
        },
        Err(error) => refused(&error),
    }
}

/// The update of the install at `places`. An installed Hub or Studio holds its running lock in
/// the person's own state folder, wherever the install is.
pub(crate) fn update_request(places: Places, local: Option<String>, date: String) -> UpdateRequest {
    let person = local.filter(|folder| !folder.is_empty()).map(PathBuf::from);
    let state = person.map(|folder| folder.join(ROOT_NAME).join(STATE_DIR));
    UpdateRequest {
        places,
        app_id: hub_app_id(),
        publisher: COMPANY.to_owned(),
        date,
        states: state.into_iter().collect(),
    }
}

/// `atlas update [--rollback]` on this machine.
pub(crate) fn run_update(cwd: &Path, rollback: bool, root: Option<&PathBuf>) -> Outcome {
    let places = match machine_places(cwd, root) {
        Ok((places, _)) => places,
        Err(error) => return refused(&error),
    };
    let variables = process_install_variables();
    let local = variables.into_iter().find(|(n, _)| *n == "LOCALAPPDATA");
    let request = update_request(places, local.map(|(_, value)| value), today());
    let registry = &mut atlas_install::SystemRegistry;
    if rollback {
        return rollback_with(&request, registry);
    }
    update_with(
        &request,
        &mut atlas_install::WebFetch,
        &mut atlas_install::GhCli::default(),
        registry,
    )
}
