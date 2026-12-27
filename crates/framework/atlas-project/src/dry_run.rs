//! The dry-run check of the project commands (MF-2, MCP audit 2026-12-04): a dry run of a scene
//! command refuses, with the code of the real call, a project that is not open, a scene that is
//! not open and an entity the scene does not have, so "check everything" holds for what the
//! state can tell without changing anything.

use atlas_command::CommandSpec;
use atlas_core::{err, Result};
use atlas_reflect::Value;

use crate::commands::ProjectHost;
use crate::errors::{NO_SUCH_ENTITY, SCENE_NOT_OPEN};
use crate::scene_commands::{opt_str, scene_path};

/// The scene commands that need no open scene: opening one, and the claim list, release and
/// redo, which read the session's own records.
const NO_SCENE_NEEDED: [&str; 4] = ["scene.open", "scene.claims", "scene.release", "scene.redo"]; // fixed: the scene commands whose handler does not read the open scene

/// The scene commands whose `id` is not an entity of the scene: a new entity's id, a claim's.
const ID_NOT_AN_ENTITY: [&str; 2] = ["scene.entity.create", "scene.release"]; // fixed: the commands whose id names no existing entity

/// The check [`atlas_command::Registry::on_dry_run`] runs for the project commands.
///
/// # Errors
/// `ATL-PROJECT-0006` without an open project, `ATL-PROJECT-0010` when the scene of the call is
/// not open, `ATL-PROJECT-0012` for an `id`, `ids` entry or `parent` the scene does not have.
pub(crate) fn check(host: &ProjectHost, spec: &CommandSpec, args: &Value) -> Result<()> {
    let id = spec.id.as_str();
    if !id.starts_with("scene.") || NO_SCENE_NEEDED.contains(&id) {
        return Ok(());
    }
    let path = scene_path(host, args)?;
    let doc = host
        .session
        .as_ref()
        .and_then(|session| session.scene(&path))
        .ok_or_else(|| err!(SCENE_NOT_OPEN, scene = path))?;
    let mut wanted: Vec<&str> = match args.field("ids") {
        Some(Value::List(items)) => items
            .iter()
            .filter_map(|item| match item {
                Value::Str(s) => Some(s.as_str()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    if !ID_NOT_AN_ENTITY.contains(&id) {
        wanted.extend(opt_str(args, "id"));
    }
    wanted.extend(opt_str(args, "parent"));
    match wanted.into_iter().find(|w| doc.resolve(w).is_none()) {
        Some(missing) => Err(err!(NO_SUCH_ENTITY, id = missing)),
        None => Ok(()),
    }
}
